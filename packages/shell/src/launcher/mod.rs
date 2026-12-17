//! The launcher (Launcher.qml, with Clip.qml and Passwords.qml): apps, and through a prefix the
//! other modes, shown as a chip in front of the search field (backspace on an empty field drops
//! it again):
//!
//! - `>cmd` runs a shell command, `=1+2` calculates with qalc (enter copies, shift+enter opens
//!   Qalculate)
//! - `~` files in home, `d~` files in ~/Downloads (newest first), `/` files anywhere
//! - `"` clipboard history (also `shell msg clip`), `*` 1Password (also `shell msg op`)
//! - `@` a background task for Claude Code in one of the repos, run in herdr (also
//!   `shell msg task`; see `services::agents`): pick the repo, enter starts it
//!
//! One overlay on the `Overlay` layer, moved to the focused monitor as it opens. While open it
//! holds the keyboard and rune's outside-press catcher closes it on a press anywhere else. Apps
//! start through uwsm, each in its own scope. Files open, show in Files or copy their path (the
//! same modifiers on enter and click), and can be dragged out into other apps.
//!
//! The searching is in `services::launcher`: `find` ranks apps and 1Password items, searches
//! files and runs the calculator; `clip` reads clipboard history; `passwords` reads 1Password.
//! The state outlives the surface, so the lists are there at once on the next open; `view`
//! draws it. Typing reaches the state through the field's `TextEdit`, and `poll` (which rune runs
//! after every handler) notices the text changed and searches.

mod apps;
mod formula;
pub mod view;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures::StreamExt;
use rune::{
    Align, ExclusiveZone, KeyPolicy, OutsideArea, OutsideHoleFrame, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec,
    PointerButton, ScreenEdge, TextEdit, Tx, WaylandLayer,
};

use crate::runtime;
use crate::services::icons::{self, Art};
use crate::services::launcher::clip::{self, Entry, Listed};
use crate::services::launcher::find::calc::{self, Answer as Calc};
use crate::services::launcher::find::files::{self, File};
use crate::services::launcher::find::rank::{self, List};
use crate::services::launcher::passwords::{self, Field, Item};
use crate::services::spawn;
use apps::App as DesktopApp;

/// The card's width and the surface's height: fixed, since resizing a layer surface on every
/// keystroke makes Hyprland animate it. The card sizes itself inside, and only the card takes
/// input.
pub const WIDTH: f32 = 720.;
const HEIGHT: f32 = 620.;
/// From the top of the screen to the card.
const TOP: f32 = 110.;
/// Transparent room around the card for its shadow.
pub const MARGIN: f32 = 24.;
/// File searches wait for a pause in typing.
const DEBOUNCE: Duration = Duration::from_millis(140);
/// Loading for this long means 1Password is showing its authorization dialog.
const SLOW_LOAD: Duration = Duration::from_millis(1500);
/// The selected item's fields are fetched once the selection settles.
const DETAIL_DELAY: Duration = Duration::from_millis(250);
/// 1Password items ranked at most.
const PASS_LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apps,
    Run,
    Calc,
    Files,
    Clip,
    Pass,
    /// A prompt for a background Claude Code task; the rows are the repos.
    Task,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Home,
    Downloads,
    Root,
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Scope::Home => "home",
            Scope::Downloads => "downloads",
            Scope::Root => "root",
        }
    }
}

/// The mode a prefix typed at the start of the apps search switches to.
fn prefix(c: char) -> Option<(Mode, Scope)> {
    Some(match c {
        '>' => (Mode::Run, Scope::Home),
        '=' => (Mode::Calc, Scope::Home),
        '"' => (Mode::Clip, Scope::Home),
        '*' => (Mode::Pass, Scope::Home),
        '@' => (Mode::Task, Scope::Home),
        '~' => (Mode::Files, Scope::Home),
        '/' => (Mode::Files, Scope::Root),
        _ => return None,
    })
}

/// The mode and the rest of the text, when `text` starts with a prefix. Downloads is "d~";
/// after the prefix everything typed is search text.
fn split_prefix(text: &str) -> Option<(Mode, Scope, &str)> {
    if let Some(rest) = text.strip_prefix("d~") {
        return Some((Mode::Files, Scope::Downloads, rest));
    }
    let c = text.chars().next()?;
    prefix(c).map(|(mode, scope)| (mode, scope, &text[c.len_utf8()..]))
}

/// Enter's or a click's modifiers, as the actions read them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl From<rune::Mods> for Mods {
    fn from(m: rune::Mods) -> Self {
        Self { shift: m.shift, ctrl: m.ctrl, alt: m.alt }
    }
}

/// Clipboard history (Clip.qml).
#[derive(Default)]
struct ClipState {
    entries: Vec<Entry>,
    /// Indices of the entries matching the search.
    shown: Vec<usize>,
    /// From the full entry, decoded on demand for the preview pane: the text (at most 8000
    /// bytes; "" for images and failures) and the meta.
    texts: HashMap<String, String>,
    metas: HashMap<String, String>,
    /// Image entries' thumbnails, decoded.
    thumbs: HashMap<String, Art>,
    wanted: Option<String>,
    previewing: bool,
    /// The listing whose answers are taken; older ones are ignored.
    listing: u64,
}

/// 1Password (Passwords.qml). Item metadata stays in memory between opens, so the list shows at
/// once, and is refreshed in the background on every open.
#[derive(Default)]
struct PassState {
    items: Vec<Item>,
    /// The items in the search's order, as indices.
    ranked: Vec<usize>,
    /// Waiting for the first list (nothing to show yet).
    loading: bool,
    listing: bool,
    /// Loading for a while means 1Password shows its authorization dialog: the launcher lets
    /// go of the keyboard so it can be typed into.
    authorizing: bool,
    error: Option<String>,
    /// The item whose fields are shown (the field view).
    item: Option<Item>,
    /// Indices of its fields matching the search.
    shown_fields: Vec<usize>,
    /// Field metadata per item id, for the detail pane and the field view; cleared on every
    /// open, like the list.
    fields: HashMap<String, Vec<Field>>,
    want: Option<Item>,
    fetching: bool,
    /// The item list's search and selection, put back when leaving an item's fields.
    list_query: String,
    list_sel: usize,
    /// Timers by generation: a newer one (or none wanted any more) makes an older one a no-op.
    slow_load: u64,
    detail_delay: u64,
}

impl PassState {
    fn fields_of(&self, item: &Item) -> Option<&Vec<Field>> {
        self.fields.get(&item.id)
    }

    /// Whether it has a one-time code; `None` while its fields aren't known.
    fn has_otp(&self, item: &Item) -> Option<bool> {
        self.fields_of(item).map(|f| f.iter().any(Field::is_otp))
    }
}

/// A row of the current mode's list.
pub enum Row<'a> {
    App(&'a DesktopApp),
    File(&'a File),
    Clip(&'a Entry),
    Pass(&'a Item),
    Field(&'a Field),
}

pub struct Launcher {
    me: Option<OverlayHandle<Launcher>>,
    /// Logically open (the surface may still be closing).
    open: bool,
    /// The card is in the view. It outlives `open` until the surface is gone, so the last frame
    /// (the one the compositor fades out) is the whole card.
    card: bool,
    /// The card's rect in the surface, the hole in the outside-press catcher.
    card_rect: Option<[f32; 4]>,
    /// What it was opened as: the launcher, `clip` or `op`.
    opened_as: Mode,
    mode: Mode,
    scope: Scope,
    /// The search field, and its text as last searched for.
    field: TextEdit,
    query: String,
    /// Selected row of the current mode's list.
    sel: usize,
    /// A file is being dragged out: the card fades and lets the pointer through.
    dragging: bool,
    /// Holding the keyboard, and closing on a press outside, as last set.
    keyboard: bool,
    grab: bool,

    apps: Vec<DesktopApp>,
    app_index: HashMap<String, usize>,
    /// App icons by icon name; `None` for those the theme hasn't got (a letter tile instead).
    icons: HashMap<String, Option<Art>>,
    shown_apps: Vec<usize>,
    /// The most used apps, shown above the list while the search is empty.
    recent: Vec<usize>,

    /// The apps and 1Password items to rank, with their launch counts.
    apps_list: List,
    pass_list: List,
    /// Calculations and file searches carry a sequence number and only the answer to the latest
    /// of each kind is used.
    seq: u64,
    calc_seq: u64,
    files_seq: u64,
    files_done: u64,
    /// The running calculation, stopped when a newer one starts.
    calc_task: Option<tokio::task::AbortHandle>,
    /// The latest file search's number, which older ones watch to stop.
    files_latest: Arc<AtomicU64>,
    calc: Option<Calc>,
    math: Option<formula::Node>,
    files: Vec<File>,
    files_total: usize,
    files_capped: bool,
    /// The pending file search's generation, while typing hasn't paused yet.
    debounce: Option<u64>,

    clip: ClipState,
    pw: PassState,
    /// What the selection was on, to notice it moving.
    last_current: Option<String>,
    /// The headless preview window (see `then`).
    preview: bool,
}

static HANDLE: OnceLock<OverlayHandle<Launcher>> = OnceLock::new();

/// The overlay. Its display is set as it opens.
pub fn spec() -> OverlaySpec<Launcher> {
    OverlaySpec::new("shell:launcher", (WIDTH + 2. * MARGIN, HEIGHT + 2. * MARGIN), view::view)
        .options(OverlayOptions {
            keys: KeyPolicy::Exclusive,
            // Only the card takes clicks; the rest lets them through.
            input: OverlayInput::Regions,
            ..Default::default()
        })
        .edge(ScreenEdge::Top)
        .align(Align::Center)
        .margin(TOP - MARGIN)
        .wayland_layer(WaylandLayer::Overlay)
        // Placed from the screen's top, whatever the bar reserves.
        .exclusive_zone(ExclusiveZone::Ignore)
        .outside("shell:launcher", pressed_outside)
        .outside_all_outputs(true)
        .outside_hole_frame(OutsideHoleFrame::Overlay)
        // No entrance: it's there the moment it's asked for.
        .poll(poll)
}

/// Ties the launcher to itself and starts reading the apps.
pub fn install(handle: OverlayHandle<Launcher>) {
    let me = handle.clone();
    handle.update(move |l, _| {
        l.me = Some(me);
        l.scan_apps();
    });
    let _ = HANDLE.set(handle);
}

/// `shell msg launcher | clip | op`: opens on `monitor` in that mode, closes if it's open in
/// it, or switches to it.
pub fn toggle(command: &str, monitor: Option<String>) {
    let mode = match command {
        "clip" => Mode::Clip,
        "op" => Mode::Pass,
        "task" => Mode::Task,
        _ => Mode::Apps,
    };
    if let Some(handle) = HANDLE.get() {
        handle.update(move |l, tx| l.toggle(mode, monitor, tx));
    }
}

/// `$XDG_STATE_HOME/shell/<name>`, started from Quickshell's copy if there's one, so launch
/// counts carry over.
fn state_file(name: &str) -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let path = state.join("shell").join(name);
    if !path.exists() {
        let old = std::fs::read_dir(state.join("quickshell/by-shell")).into_iter().flatten().flatten().map(|d| d.path().join(name)).find(|p| p.exists());
        if let Some(old) = old {
            let _ = std::fs::create_dir_all(state.join("shell"));
            let _ = std::fs::copy(old, &path);
        }
    }
    path
}

/// An app icon from the theme, small enough to keep many of in memory.
fn load_icon(name: &str) -> Option<Art> {
    let path = icons::path_for(name, None)?;
    if path.extension().is_some_and(|e| e == "svg") {
        return icons::svg(&path, 96);
    }
    let mut image = ::image::open(&path).ok()?;
    if image.width() > 96 || image.height() > 96 {
        image = image.thumbnail(96, 96);
    }
    let rgba = image.to_rgba8();
    let (w, h) = rgba.dimensions();
    icons::raster(w, h, rgba.into_raw())
}

impl Launcher {
    pub fn new() -> Self {
        // `SHELL_STATE_DIR` keeps test runs off the real launch counts.
        let state = |name: &str| match std::env::var_os("SHELL_STATE_DIR") {
            Some(dir) => PathBuf::from(dir).join(name),
            None => state_file(name),
        };
        Self {
            me: None,
            open: false,
            card: false,
            card_rect: None,
            opened_as: Mode::Apps,
            mode: Mode::Apps,
            scope: Scope::Home,
            field: TextEdit::new(""),
            query: String::new(),
            sel: 0,
            dragging: false,
            keyboard: false,
            grab: false,
            apps: Vec::new(),
            app_index: HashMap::new(),
            icons: HashMap::new(),
            shown_apps: Vec::new(),
            recent: Vec::new(),
            apps_list: List::new(Some(state("launcher.json"))),
            pass_list: List::new(Some(state("passwords.json"))),
            seq: 0,
            calc_seq: 0,
            files_seq: 0,
            files_done: 0,
            calc_task: None,
            files_latest: Arc::default(),
            calc: None,
            math: None,
            files: Vec::new(),
            files_total: 0,
            files_capped: false,
            debounce: None,
            clip: ClipState::default(),
            pw: PassState::default(),
            last_current: None,
            preview: false,
        }
    }

    /// Open on the apps, read at once, for the headless preview window (no overlay, so nothing
    /// arrives through a handle). Launch counts go to the scratch state if `SHELL_STATE_DIR`
    /// says so; set it, or a scripted Enter counts as a real launch.
    pub fn for_preview() -> Self {
        let mut l = Self::new();
        l.preview = true;
        l.open = true;
        l.card = true;
        l.apps = apps::scan();
        l.app_index = (l.apps.iter().enumerate()).map(|(i, a)| (a.id.clone(), i)).collect();
        let names: HashSet<String> = l.apps.iter().filter_map(|a| a.icon.clone()).collect();
        l.icons = names.into_iter().map(|n| (load_icon(&n), n)).map(|(icon, n)| (n, icon)).collect();
        l.set_lists();
        l.ask();
        l.changed();
        l
    }

    /// Runs `future` on the services runtime, then `apply` with its output back on the launcher.
    /// Answers land without animating: they're data arriving, not the user's doing. The preview
    /// window has no handle to come back through, so there it waits for the answer instead.
    fn then<R: Send + 'static>(&mut self, future: impl Future<Output = R> + Send + 'static, apply: impl FnOnce(&mut Launcher, R) + Send + 'static) {
        let Some(me) = self.me.clone() else {
            if self.preview {
                let out = runtime::block_on(future);
                apply(self, out);
            }
            return;
        };
        runtime::detach(async move {
            let out = future.await;
            me.update(move |l, tx| {
                apply(l, out);
                tx.instant();
            });
        });
    }

    /// `apply` after `delay`.
    fn after(&mut self, delay: Duration, apply: impl FnOnce(&mut Launcher) + Send + 'static) {
        // Made on the runtime: a tokio timer can't be created on the UI thread.
        self.then(async move { tokio::time::sleep(delay).await }, move |l, ()| apply(l));
    }

    // ---- Opening and closing

    fn toggle(&mut self, mode: Mode, monitor: Option<String>, tx: &mut Tx) {
        if self.open {
            if self.opened_as == mode {
                self.close();
                return;
            }
            // Switching between launcher, clip and op while open starts fresh.
            self.opened_as = mode;
            self.start();
            return;
        }
        let Some(me) = self.me.clone() else { return };
        if let Some(screen) = crate::screens::on(monitor.as_deref()) {
            me.set_display(screen.target);
        }
        self.open = true;
        self.card = true;
        self.opened_as = mode;
        self.keyboard = true;
        self.grab = true;
        me.show();
        me.request_keys();
        me.set_outside(Some(outside(self.card_rect)));
        tx.focus_when_shown("search", false);
        self.start();
        self.scan_apps();
    }

    /// Fresh state for `opened_as`.
    fn start(&mut self) {
        self.dragging = false;
        self.set_text(String::new());
        self.pw.item = None;
        self.set_mode(self.opened_as, Scope::Home);
        self.changed();
    }

    /// Closes: the card drops its blur, then fades out, then the surface goes (`leave`).
    pub fn close(&mut self) {
        let Some(me) = self.me.clone() else { return };
        if !self.open {
            return;
        }
        self.open = false;
        self.debounce = None;
        me.set_outside(None);
        me.release_keys();
        crate::leave::leave(me, |l| !l.open, |l| l.card = false, |l| l.dragging = false);
    }

    /// Lets go of the keyboard while 1Password authorizes (its dialog needs it) and takes it
    /// back after; closes on a press outside except while 1Password loads (its dialog may need
    /// the click) or a file is dragged out.
    fn sync_window(&mut self) {
        let Some(me) = &self.me else { return };
        if !self.open {
            return;
        }
        let pass = self.mode == Mode::Pass;
        let keyboard = !(pass && self.pw.authorizing);
        if keyboard != self.keyboard {
            self.keyboard = keyboard;
            if keyboard { me.request_keys() } else { me.release_keys() }
        }
        let grab = !(pass && self.pw.loading) && !self.dragging;
        if grab != self.grab {
            self.grab = grab;
            me.set_outside(grab.then(|| outside(self.card_rect)));
        }
    }

    /// The card was laid out: the catcher's hole follows it.
    fn card_laid_out(&mut self, rect: [f32; 4]) {
        self.card_rect = Some(rect);
        if let (true, true, Some(me)) = (self.open, self.grab, &self.me) {
            me.set_outside(Some(outside(Some(rect))));
        }
    }

    // ---- Changes

    /// After every change: the filtered lists, what the selection is on, the window.
    fn changed(&mut self) {
        self.refilter();
        let current = self.current_key();
        if current != self.last_current {
            self.last_current = current;
            self.current_changed();
        }
        self.sync_window();
    }

    fn refilter(&mut self) {
        let q = self.query.trim().to_lowercase();
        self.clip.shown = (self.clip.entries.iter().enumerate()).filter(|(_, e)| q.is_empty() || e.text.to_lowercase().contains(&q)).map(|(i, _)| i).collect();
        self.pw.shown_fields = match self.pw.item.as_ref().and_then(|i| self.pw.fields_of(i)) {
            Some(fields) => (fields.iter().enumerate()).filter(|(_, f)| q.is_empty() || f.label.to_lowercase().contains(&q)).map(|(i, _)| i).collect(),
            None => Vec::new(),
        };
    }

    /// The selected row's key, which is also its element key in the view.
    pub fn current_key(&self) -> Option<String> {
        Some(self.row_key(self.current_index()?))
    }

    pub fn row_key(&self, i: usize) -> String {
        let id = match self.row(i) {
            Some(Row::App(a)) => &a.id,
            Some(Row::File(f)) => &f.path,
            Some(Row::Clip(e)) => &e.id,
            Some(Row::Pass(i)) => &i.id,
            Some(Row::Field(f)) => &f.id,
            None => "",
        };
        format!("{:?}:{id}", self.mode)
    }

    fn current_changed(&mut self) {
        match (self.mode, self.current()) {
            (Mode::Clip, Some(Row::Clip(entry))) => {
                let id = entry.id.clone();
                self.preview(id);
            }
            (Mode::Pass, Some(Row::Pass(item))) => {
                let item = item.clone();
                self.pw.detail_delay += 1;
                let generation = self.pw.detail_delay;
                self.after(DETAIL_DELAY, move |l| {
                    if l.pw.detail_delay == generation && l.mode == Mode::Pass && l.pw.item.is_none() {
                        l.prefetch(item);
                    }
                });
            }
            _ => {}
        }
    }

    /// Sets the search text from here: cleared, a prefix taken off, a list's search put back.
    fn set_text(&mut self, text: String) {
        self.field.replace_text(text.clone());
        let end = self.field.text.len();
        self.field.set_caret(end);
        self.query = text;
    }

    /// The search text was edited: a prefix at the start of the apps search becomes the mode.
    fn text_edited(&mut self, text: String) {
        let mut text = text;
        if self.mode == Mode::Apps
            && let Some((mode, scope, rest)) = split_prefix(&text)
        {
            let rest = rest.to_string();
            self.set_text(rest.clone());
            text = rest;
            self.set_mode(mode, scope);
        }
        self.query = text;
        self.sel = 0;
        if self.mode == Mode::Files {
            self.search_soon();
        }
        self.ask();
        self.changed();
    }

    fn set_mode(&mut self, mode: Mode, scope: Scope) {
        self.mode = mode;
        self.scope = scope;
        self.sel = 0;
        match mode {
            Mode::Clip => self.clip_load(),
            Mode::Pass => self.pw_refresh(),
            Mode::Files => self.search_soon(),
            _ => {}
        }
        self.ask();
    }

    // ---- Search

    fn set_lists(&mut self) {
        let apps = self.apps.iter().map(|a| rank::Item { id: a.id.clone(), name: a.name.clone(), hay: a.hay.clone() }).collect();
        self.apps_list.set(apps);
        let pass = self.pw.items.iter().map(|i| rank::Item { id: i.id.clone(), name: i.title.clone(), hay: format!("{} {}", i.user, i.urls) }).collect();
        self.pass_list.set(pass);
    }

    /// Finds what the current mode and query show: ranking at once, a calculation in the
    /// background (files go through the debounce instead).
    fn ask(&mut self) {
        if !self.open {
            return;
        }
        match self.mode {
            Mode::Apps => {
                let (ids, recent) = self.apps_list.rank(&self.query, 0);
                let index = |ids: Vec<String>| -> Vec<usize> { ids.iter().filter_map(|id| self.app_index.get(id).copied()).collect() };
                self.shown_apps = index(ids);
                self.recent = index(recent);
            }
            Mode::Pass if self.pw.item.is_none() => {
                let (ids, _) = self.pass_list.rank(&self.query, PASS_LIMIT);
                let by_id: HashMap<&str, usize> = (self.pw.items.iter().enumerate()).map(|(i, item)| (item.id.as_str(), i)).collect();
                self.pw.ranked = ids.iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect();
            }
            Mode::Calc => self.calculate(),
            _ => {}
        }
    }

    /// qalc on the services runtime; a newer expression stops the one still running.
    fn calculate(&mut self) {
        self.seq += 1;
        self.calc_seq = self.seq;
        let seq = self.seq;
        if let Some(running) = self.calc_task.take() {
            running.abort();
        }
        let q = self.query.clone();
        let task = runtime::spawn(async move { calc::eval(&q).await });
        self.calc_task = Some(task.abort_handle());
        // An aborted one has no answer; one that finished just before still checks `seq`.
        self.then(async move { task.await.ok() }, move |l, calc| {
            let Some(calc) = calc else { return };
            if seq != l.calc_seq {
                return;
            }
            l.calc_task = None;
            l.math = calc.math.as_ref().map(formula::Node::parse);
            l.calc = Some(calc);
            l.changed();
        });
    }

    /// Reads the desktop entries again (they change as packages do), and their icons.
    fn scan_apps(&mut self) {
        self.then(async { tokio::task::spawn_blocking(apps::scan).await.unwrap_or_default() }, |l, apps| {
            if apps == l.apps {
                return;
            }
            l.app_index = (apps.iter().enumerate()).map(|(i, a)| (a.id.clone(), i)).collect();
            l.apps = apps;
            l.shown_apps.clear();
            l.recent.clear();
            l.set_lists();
            l.ask();
            l.load_icons();
            l.changed();
        });
    }

    fn load_icons(&mut self) {
        let names: Vec<String> = (self.apps.iter()).filter_map(|a| a.icon.clone()).filter(|n| !self.icons.contains_key(n)).collect::<HashSet<_>>().into_iter().collect();
        if names.is_empty() {
            return;
        }
        let load = async move {
            tokio::task::spawn_blocking(move || names.into_iter().map(|n| (load_icon(&n), n)).map(|(icon, n)| (n, icon)).collect::<Vec<_>>()).await.unwrap_or_default()
        };
        self.then(load, |l, loaded| l.icons.extend(loaded));
    }

    // ---- Files

    fn search_soon(&mut self) {
        self.seq += 1;
        let generation = self.seq;
        self.debounce = Some(generation);
        self.after(DEBOUNCE, move |l| {
            if l.debounce == Some(generation) {
                l.debounce = None;
                l.run_search();
                l.changed();
            }
        });
    }

    /// Searches in the background; a newer search stops this one. 50 rows at most; the total
    /// counts up to 400 matches.
    fn run_search(&mut self) {
        if !self.open || self.mode != Mode::Files {
            return;
        }
        self.seq += 1;
        self.files_seq = self.seq;
        let seq = self.seq;
        let latest = self.files_latest.clone();
        latest.store(seq, Ordering::SeqCst);
        let scope = self.scope.name();
        let q = self.query.trim().to_string();
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()));
        let search = async move {
            tokio::task::spawn_blocking(move || {
                let stale = || latest.load(Ordering::SeqCst) != seq;
                let found = files::search(scope, &q, &home, &stale);
                (!stale()).then_some(found)
            })
            .await
            .ok()
            .flatten()
        };
        self.then(search, move |l, found| {
            let Some(found) = found.filter(|_| seq == l.files_seq) else { return };
            l.files = found.files;
            l.files_total = found.total;
            l.files_capped = found.capped;
            l.files_done = seq;
            l.sel = 0;
            l.changed();
        });
    }

    pub fn files_busy(&self) -> bool {
        self.mode == Mode::Files && (self.files_seq != self.files_done || self.debounce.is_some())
    }

    /// No modifier opens, shift shows it in Files, ctrl copies the path, alt adds it to the
    /// shelf. The same with enter and with a click.
    fn act_file(&mut self, file: File, mods: Mods) {
        self.close();
        if mods.alt {
            runtime::detach(crate::services::shelf::add(vec![file.path]));
        } else if mods.ctrl {
            copy(file.path);
        } else if mods.shift {
            // The file manager selects it in its folder; just the folder if none answers.
            let dir = match file.path.rfind('/') {
                Some(0) | None => "/".to_string(),
                Some(i) => file.path[..i].to_string(),
            };
            let script = r#"dbus-send --session --print-reply --dest=org.freedesktop.FileManager1 --type=method_call /org/freedesktop/FileManager1 org.freedesktop.FileManager1.ShowItems "array:string:$1" string: >/dev/null 2>&1 || exec uwsm-app -- xdg-open "$2""#;
            let url = file_url(&file.path);
            runtime::detach(async move { spawn("sh", &["-c", script, "sh", &url, &dir]).await });
        } else {
            runtime::detach(async move { spawn("uwsm-app", &["--", "xdg-open", &file.path]).await });
        }
    }

    /// A file is being dragged out of the card: it fades and lets the pointer through, so the
    /// drop targets underneath see the drag.
    fn drag_started(&mut self) {
        self.dragging = true;
        if let Some(me) = &self.me {
            me.set_input(OverlayInput::None);
        }
        self.sync_window();
    }

    /// The drag ended, wherever: the launcher is done.
    fn drag_ended(&mut self) {
        if let Some(me) = &self.me {
            me.set_input(OverlayInput::Regions);
        }
        self.close();
    }

    // ---- Clipboard history

    fn clip_load(&mut self) {
        // Not in the preview: it would show the real clipboard history.
        let Some(me) = self.me.clone() else { return };
        self.clip.listing += 1;
        let generation = self.clip.listing;
        let mut listed = clip::list(clip::thumb_dir());
        runtime::detach(async move {
            while let Some(item) = listed.next().await {
                // Thumbnails are decoded here, off the UI thread.
                let item = match item {
                    Listed::Thumb(id) => {
                        let path = clip::thumb(&clip::thumb_dir(), &id);
                        match tokio::task::spawn_blocking(move || icons::load(&path)).await.ok().flatten() {
                            Some(icons::Image::Raster(art)) => Thumb::Decoded(id, art),
                            None => continue,
                        }
                    }
                    Listed::Entries(entries) => Thumb::Entries(entries),
                };
                me.update(move |l, tx| {
                    if l.clip.listing != generation {
                        return;
                    }
                    match item {
                        Thumb::Entries(entries) => l.clip.entries = entries,
                        Thumb::Decoded(id, art) => {
                            l.clip.thumbs.insert(id, art);
                        }
                    }
                    l.changed();
                    tx.instant();
                });
            }
        });
    }

    /// Makes sure the preview pane has what it needs for entry `id`.
    fn preview(&mut self, id: String) {
        if self.clip.texts.contains_key(&id) {
            return;
        }
        self.clip.wanted = Some(id);
        self.next_preview();
    }

    fn next_preview(&mut self) {
        let Some(id) = self.clip.wanted.clone() else { return };
        if self.clip.previewing || self.clip.texts.contains_key(&id) {
            return;
        }
        self.clip.previewing = true;
        let fetch = id.clone();
        let preview = async move {
            let preview = clip::preview(fetch.clone(), clip::thumb_dir()).await;
            let thumb = if preview.thumb {
                let path = clip::thumb(&clip::thumb_dir(), &fetch);
                tokio::task::spawn_blocking(move || icons::load(&path)).await.ok().flatten().map(|icons::Image::Raster(art)| art)
            } else {
                None
            };
            (preview, thumb)
        };
        self.then(preview, move |l, (preview, thumb)| {
            l.clip.previewing = false;
            l.clip.texts.insert(id.clone(), preview.text.unwrap_or_default());
            if let Some(meta) = preview.meta {
                l.clip.metas.insert(id.clone(), meta);
            }
            if let Some(art) = thumb {
                l.clip.thumbs.insert(id, art);
            }
            l.next_preview();
        });
    }

    /// "Text · 27 characters", "Code · 5 lines", "PNG · 1920 × 1080 · 2 MiB".
    pub fn clip_meta<'a>(&'a self, entry: &'a Entry) -> &'a str {
        self.clip.metas.get(&entry.id).unwrap_or(&entry.meta)
    }

    pub fn clip_remove(&mut self, entry: Entry) {
        self.then(clip::delete(entry.line), |l, ()| {
            if l.mode == Mode::Clip {
                l.clip_load();
            }
        });
    }

    pub fn clip_wipe(&mut self) {
        self.then(clip::wipe(), |l, ()| {
            if l.mode == Mode::Clip {
                l.clip_load();
            }
        });
    }

    // ---- 1Password

    fn pw_refresh(&mut self) {
        // Not in the preview: tests don't talk to 1Password.
        if self.preview {
            return;
        }
        let pw = &mut self.pw;
        pw.item = None;
        pw.error = None;
        pw.fields.clear();
        pw.want = None;
        pw.loading = pw.items.is_empty();
        pw.authorizing = false;
        pw.slow_load += 1;
        if pw.loading {
            let generation = pw.slow_load;
            self.after(SLOW_LOAD, move |l| {
                if l.pw.slow_load == generation {
                    l.pw.authorizing = l.pw.loading;
                    l.changed();
                }
            });
        }
        if self.pw.listing {
            return;
        }
        self.pw.listing = true;
        self.then(passwords::list(), |l, (items, error)| {
            let pw = &mut l.pw;
            pw.listing = false;
            pw.loading = false;
            pw.authorizing = false;
            pw.slow_load += 1;
            pw.items = items;
            pw.ranked.clear();
            if error.is_some() {
                pw.error = error;
            }
            l.set_lists();
            l.ask();
            l.next_fields();
            l.changed();
        });
    }

    /// Fetches an item's field metadata in the background (once per open).
    fn prefetch(&mut self, item: Item) {
        if self.pw.fields.contains_key(&item.id) {
            return;
        }
        self.pw.want = Some(item);
        self.next_fields();
    }

    fn next_fields(&mut self) {
        let pw = &mut self.pw;
        let Some(item) = pw.want.clone() else { return };
        if pw.fetching || pw.loading || pw.fields.contains_key(&item.id) {
            return;
        }
        pw.fetching = true;
        self.then(passwords::fields(item.vault.clone(), item.id.clone()), move |l, (fields, error)| {
            l.pw.fetching = false;
            l.pw.fields.insert(item.id, fields);
            if error.is_some() {
                l.pw.error = error;
            }
            l.next_fields();
            l.changed();
        });
    }

    pub fn show_fields(&mut self, item: Item) {
        self.pw.list_query = self.query.clone();
        self.pw.list_sel = self.sel;
        self.pw.item = Some(item.clone());
        self.prefetch(item);
        self.set_text(String::new());
        self.sel = 0;
        self.changed();
    }

    fn back(&mut self) {
        self.pw.item = None;
        self.set_text(self.pw.list_query.clone());
        self.sel = self.pw.list_sel;
        self.ask();
        self.changed();
    }

    /// `what`: a field id, "otp", or "password" / "username".
    fn take_pass(&mut self, item: Item, what: &str, paste: bool) {
        self.close();
        self.pass_list.used(&item.id);
        runtime::detach(passwords::take(item.vault, item.id, what.to_string(), paste));
    }

    pub fn take_field(&mut self, field: Field, paste: bool) {
        let Some(item) = self.pw.item.clone() else { return };
        let what = if field.is_otp() { "otp".to_string() } else { field.id };
        self.take_pass(item, &what, paste);
    }

    /// Opens an item's website.
    pub fn open_url(&mut self, url: String) {
        self.close();
        let url = if url.contains("://") { url } else { format!("https://{url}") };
        runtime::detach(async move { spawn("uwsm-app", &["--", "xdg-open", &url]).await });
    }

    // ---- Keys and clicks

    pub fn rows_len(&self) -> usize {
        match self.mode {
            Mode::Apps => self.shown_apps.len(),
            Mode::Files => self.files.len(),
            Mode::Clip => self.clip.shown.len(),
            Mode::Pass if self.pw.item.is_some() => self.pw.shown_fields.len(),
            Mode::Pass => self.pw.ranked.len(),
            Mode::Task => crate::services::agents::repos().len(),
            Mode::Run | Mode::Calc => 0,
        }
    }

    pub fn row(&self, i: usize) -> Option<Row<'_>> {
        Some(match self.mode {
            Mode::Apps => Row::App(&self.apps[*self.shown_apps.get(i)?]),
            Mode::Files => Row::File(self.files.get(i)?),
            Mode::Clip => Row::Clip(&self.clip.entries[*self.clip.shown.get(i)?]),
            Mode::Pass => match &self.pw.item {
                Some(item) => {
                    let fields = self.pw.fields_of(item)?;
                    Row::Field(&fields[*self.pw.shown_fields.get(i)?])
                }
                None => Row::Pass(&self.pw.items[*self.pw.ranked.get(i)?]),
            },
            Mode::Run | Mode::Calc | Mode::Task => return None,
        })
    }

    pub fn current_index(&self) -> Option<usize> {
        let n = self.rows_len();
        (n > 0).then(|| self.sel.min(n - 1))
    }

    pub fn current(&self) -> Option<Row<'_>> {
        self.row(self.current_index()?)
    }

    pub fn move_by(&mut self, by: isize) {
        let n = self.rows_len();
        if n > 0 {
            let at = self.sel.min(n - 1) as isize + by;
            self.sel = at.clamp(0, n as isize - 1) as usize;
            self.changed();
        }
    }

    pub fn hover(&mut self, i: usize) {
        if self.sel != i && !self.dragging {
            self.sel = i;
            self.changed();
        }
    }

    /// Escape: out of an item's fields, or close.
    pub fn escape(&mut self) {
        if self.mode == Mode::Pass && self.pw.item.is_some() {
            self.back();
        } else {
            self.close();
        }
    }

    /// Backspace on an empty field: out of an item's fields, or drops the mode chip. False
    /// when there's nothing to drop (the field handles it).
    pub fn backspace_empty(&mut self) -> bool {
        if !self.field.text.is_empty() || self.mode == Mode::Apps {
            return false;
        }
        if self.mode == Mode::Pass && self.pw.item.is_some() {
            self.back();
        } else {
            self.set_mode(Mode::Apps, Scope::Home);
            self.changed();
        }
        true
    }

    /// Tab (or → at the end of the text) opens the selected item's fields; shift+tab (or ← at
    /// the start) goes back. False when it doesn't apply.
    pub fn fields_key(&mut self, into: bool) -> bool {
        if self.mode != Mode::Pass {
            return false;
        }
        match (into, self.pw.item.is_some()) {
            (true, false) => {
                if let Some(Row::Pass(item)) = self.current() {
                    let item = item.clone();
                    self.show_fields(item);
                }
                true
            }
            (false, true) => {
                self.back();
                true
            }
            _ => false,
        }
    }

    /// Delete in the clipboard history removes the selected entry.
    pub fn delete_key(&mut self) -> bool {
        if self.mode != Mode::Clip {
            return false;
        }
        if let Some(Row::Clip(entry)) = self.current() {
            let entry = entry.clone();
            self.clip_remove(entry);
        }
        true
    }

    /// Enter on the selection (or row `index`, clicked), with `mods`.
    pub fn activate(&mut self, index: Option<usize>, mods: Mods) {
        let index = index.or(self.current_index());
        match self.mode {
            Mode::Apps => {
                if let Some(Row::App(app)) = index.and_then(|i| self.row(i)) {
                    let id = app.id.clone();
                    self.launch_app(id);
                }
            }
            Mode::Task => {
                let prompt = self.query.trim().to_string();
                let repos = crate::services::agents::repos();
                let Some(repo) = index.and_then(|i| repos.get(i)) else { return };
                if prompt.is_empty() {
                    return;
                }
                let repo = repo.name.clone();
                self.close();
                runtime::detach(crate::services::agents::start_task(repo, prompt));
            }
            Mode::Run => {
                let cmd = self.query.trim().to_string();
                if cmd.is_empty() {
                    return;
                }
                self.close();
                runtime::detach(async move { spawn("uwsm-app", &["--", "sh", "-c", &cmd]).await });
            }
            Mode::Calc => {
                // Shift opens it in Qalculate (history, plots, a window that stays), even
                // unfinished.
                let expr = self.query.trim().to_string();
                if mods.shift {
                    self.close();
                    runtime::detach(async move {
                        let mut args = vec!["--", "qalculate-qt"];
                        if !expr.is_empty() {
                            args.extend(["--", expr.as_str()]);
                        }
                        spawn("uwsm-app", &args).await;
                    });
                    return;
                }
                let Some(calc) = self.calc.as_ref().filter(|c| c.ok) else { return };
                // The decimal value; ctrl for the exact form (2π, √(2), 1/3), alt as LaTeX.
                let text = if mods.alt {
                    calc.tex.clone()
                } else if mods.ctrl {
                    calc.exact.clone()
                } else {
                    calc.value.clone()
                };
                self.close();
                copy(text);
            }
            Mode::Files => {
                if let Some(Row::File(file)) = index.and_then(|i| self.row(i)) {
                    let file = file.clone();
                    self.act_file(file, mods);
                }
            }
            Mode::Clip => {
                if let Some(Row::Clip(entry)) = index.and_then(|i| self.row(i)) {
                    let id = entry.id.clone();
                    self.close();
                    runtime::detach(clip::pick(id, !mods.shift));
                }
            }
            Mode::Pass => match index.and_then(|i| self.row(i)) {
                Some(Row::Field(field)) => {
                    let field = field.clone();
                    self.take_field(field, !mods.shift);
                }
                Some(Row::Pass(item)) => {
                    let item = item.clone();
                    let what = if mods.ctrl {
                        "username"
                    } else if mods.alt {
                        "otp"
                    } else {
                        "password"
                    };
                    self.take_pass(item, what, !mods.shift);
                }
                _ => {}
            },
        }
    }

    pub fn launch_app(&mut self, id: String) {
        self.close();
        self.apps_list.used(&id);
        let file = if id.ends_with(".desktop") { id } else { format!("{id}.desktop") };
        runtime::detach(async move { spawn("uwsm-app", &["--", &file]).await });
    }

    // ---- For the view

    pub fn show_recent(&self) -> bool {
        self.mode == Mode::Apps && self.query.trim().is_empty() && !self.recent.is_empty()
    }

    pub fn mode_label(&self) -> String {
        match self.mode {
            Mode::Files => format!(
                "Files · {}",
                match self.scope {
                    Scope::Home => "Home",
                    Scope::Downloads => "Downloads",
                    Scope::Root => "/",
                }
            ),
            Mode::Pass if self.pw.item.is_some() => "Passwords · Fields".into(),
            Mode::Run => "Run".into(),
            Mode::Task => "Claude".into(),
            Mode::Calc => "Calculate".into(),
            Mode::Clip => "Clipboard".into(),
            Mode::Pass => "Passwords".into(),
            Mode::Apps => String::new(),
        }
    }

    pub fn placeholder(&self) -> &'static str {
        match self.mode {
            Mode::Apps => "Search apps",
            Mode::Run => "Command",
            Mode::Task => "What should Claude do?",
            Mode::Calc => "Expression",
            Mode::Files => match self.scope {
                Scope::Root => "Search the whole system",
                Scope::Downloads => "Search Downloads",
                Scope::Home => "Search files",
            },
            Mode::Clip => "Search clipboard",
            Mode::Pass if self.pw.item.is_some() => "Filter fields",
            Mode::Pass => "Search 1Password",
        }
    }

    pub fn files_heading(&self) -> &'static str {
        let q = !self.query.trim().is_empty();
        match (self.scope, q) {
            (Scope::Downloads, true) => "In Downloads",
            (Scope::Downloads, false) => "Downloads · newest first",
            (Scope::Root, true) => "Everywhere",
            (Scope::Root, false) => "Type to search the whole system",
            (Scope::Home, true) => "In Home",
            (Scope::Home, false) => "Recent files",
        }
    }

    pub fn hints(&self) -> Vec<(&'static [&'static str], &'static str)> {
        match self.mode {
            Mode::Files => vec![(&["↵"], "Open"), (&["⇧", "↵"], "Show in Files"), (&["ctrl", "↵"], "Copy path"), (&["alt", "↵"], "Shelf")],
            Mode::Clip => vec![(&["↵"], "Paste"), (&["⇧", "↵"], "Copy"), (&["del"], "Remove")],
            Mode::Pass if self.pw.item.is_some() => vec![(&["↵"], "Paste"), (&["⇧", "↵"], "Copy"), (&["esc"], "Back")],
            Mode::Pass => vec![(&["↵"], "Password"), (&["ctrl", "↵"], "Username"), (&["alt", "↵"], "Code"), (&["⇥"], "Fields")],
            Mode::Run => vec![(&["↵"], "Run"), (&["esc"], "Close")],
            Mode::Task => vec![(&["↑", "↓"], "Repo"), (&["↵"], "Start in the background"), (&["esc"], "Close")],
            Mode::Calc => vec![(&["↵"], "Copy value"), (&["ctrl", "↵"], "Exact"), (&["alt", "↵"], "LaTeX"), (&["⇧", "↵"], "Qalculate")],
            Mode::Apps => vec![(&["↑", "↓"], "Navigate"), (&["~"], "Files"), (&["\""], "Clipboard"), (&["*"], "Passwords"), (&[">"], "Run"), (&["="], "Calc"), (&["@"], "Claude")],
        }
    }

    /// The footer's count or state.
    pub fn status(&self) -> String {
        let n = self.rows_len();
        let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
        match self.mode {
            Mode::Apps => plural(n, "app", "apps"),
            Mode::Run => "Shell command".into(),
            Mode::Task => "Runs in herdr, in a jj workspace".into(),
            Mode::Calc => "Calculator".into(),
            Mode::Files => {
                if self.files_busy() && n == 0 {
                    return "Searching…".into();
                }
                let count = if self.files_total > n {
                    format!("{n} of {}{} files", self.files_total, if self.files_capped { "+" } else { "" })
                } else {
                    plural(n, "file", "files")
                };
                if self.scope == Scope::Root { format!("{count} · skips /nix/store") } else { count }
            }
            Mode::Clip => format!("{n} of {} entries", self.clip.entries.len()),
            Mode::Pass => {
                if self.pw.authorizing {
                    "Authorize in 1Password…".into()
                } else if self.pw.loading {
                    "Loading…".into()
                } else if let Some(error) = &self.pw.error {
                    error.clone()
                } else if let Some(item) = &self.pw.item {
                    format!("{n} fields · {}", item.title)
                } else {
                    format!("{} · 1Password", plural(n, "item", "items"))
                }
            }
        }
    }

    /// The footer's status reads as a warning.
    pub fn status_is_error(&self) -> bool {
        self.mode == Mode::Pass && self.pw.error.is_some() && !self.pw.loading
    }

    /// The empty list's text, if it shows one.
    pub fn empty_text(&self) -> Option<&'static str> {
        if self.rows_len() > 0 {
            return None;
        }
        let q = !self.query.trim().is_empty();
        match self.mode {
            Mode::Apps => Some("No matches"),
            Mode::Files if !self.files_busy() && (q || self.scope != Scope::Root) => Some(match (q, self.scope) {
                (false, Scope::Home) => "No recent files",
                (false, _) => "Nothing here",
                (true, _) => "No matches",
            }),
            Mode::Clip if self.clip.entries.is_empty() => Some("Clipboard history is empty"),
            Mode::Clip => Some("No matches"),
            Mode::Pass if self.pw.loading => None,
            Mode::Pass if self.pw.item.is_some() => Some("No fields"),
            Mode::Pass if self.pw.items.is_empty() => Some("No items"),
            Mode::Pass => Some("No matches"),
            _ => None,
        }
    }
}

/// What a clipboard listing hands the launcher, thumbnails decoded.
enum Thumb {
    Entries(Vec<Entry>),
    Decoded(String, Art),
}

/// rune runs this after every handler: typing changed the field's text, so search again.
pub fn poll(l: &mut Launcher, _: f64, tx: &mut Tx) -> bool {
    if l.field.text == l.query {
        return false;
    }
    let text = l.field.text.clone();
    l.text_edited(text);
    // The lists follow the typing at once rather than springing to each keystroke's answer.
    tx.instant();
    true
}

/// A press outside the card.
fn pressed_outside(l: &mut Launcher, _: PointerButton, _: &mut Tx) {
    l.close();
}

/// The catcher everywhere but the card.
fn outside(card: Option<[f32; 4]>) -> OutsideArea {
    OutsideArea { holes: card.into_iter().collect(), ..Default::default() }
}

/// Puts `text` on the clipboard.
fn copy(text: String) {
    runtime::detach(async move { spawn("wl-copy", &["--", &text]).await });
}

/// `path` as a file:// URL, each part percent-encoded as JavaScript's encodeURIComponent does.
fn file_url(path: &str) -> String {
    let encode = |part: &str| {
        let mut out = String::new();
        for b in part.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    };
    format!("file://{}", path.split('/').map(encode).collect::<Vec<_>>().join("/"))
}

/// How long ago `mtime` (seconds) was, shortly: "now", "5 min", "3 h", "2 d", "1 w", "4 mo".
pub fn age(mtime: i64, now: i64) -> String {
    let s = now - mtime;
    match s {
        s if s < 60 => "now".into(),
        s if s < 3600 => format!("{} min", s / 60),
        s if s < 86_400 => format!("{} h", s / 3600),
        s if s < 86_400 * 7 => format!("{} d", s / 86_400),
        s if s < 86_400 * 30 => format!("{} w", s / 86_400 / 7),
        s if s < 86_400 * 365 => format!("{} mo", s / 86_400 / 30),
        s => format!("{} y", s / 86_400 / 365),
    }
}

/// A stable colour per name for letter tiles, as the QML's string hash picked it.
pub fn tint(name: &str) -> u32 {
    const PALETTE: [u32; 15] = [
        0x3b6fd6, 0xd9822b, 0x2f9e8f, 0x4a86c8, 0x7a6a55, 0x3d4b8f, 0x3f8f5a, 0x7b3f8c, 0x8a3f78, 0x2c9b55, 0x2b4a6e, 0x5865c9, 0x3a6ea8, 0x6d4aff, 0xb0533f,
    ];
    let mut h: i32 = 0;
    for c in name.chars() {
        // charCodeAt(0) of each code point: its first UTF-16 unit.
        let mut units = [0u16; 2];
        let unit = c.encode_utf16(&mut units)[0];
        h = h.wrapping_mul(31).wrapping_add(i32::from(unit));
    }
    PALETTE[((h as i64).unsigned_abs() % PALETTE.len() as u64) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes() {
        assert!(matches!(split_prefix("=1+2"), Some((Mode::Calc, Scope::Home, "1+2"))));
        assert!(matches!(split_prefix("d~report"), Some((Mode::Files, Scope::Downloads, "report"))));
        assert!(matches!(split_prefix("/etc"), Some((Mode::Files, Scope::Root, "etc"))));
        assert!(matches!(split_prefix("\"x"), Some((Mode::Clip, _, "x"))));
        assert!(matches!(split_prefix("*"), Some((Mode::Pass, _, ""))));
        assert!(matches!(split_prefix(">ls"), Some((Mode::Run, _, "ls"))));
        assert!(split_prefix("firefox").is_none());
        assert!(split_prefix("").is_none());
        assert!(split_prefix("d").is_none());
    }

    #[test]
    fn ages() {
        assert_eq!(age(100, 130), "now");
        assert_eq!(age(0, 300), "5 min");
        assert_eq!(age(0, 3 * 3600), "3 h");
        assert_eq!(age(0, 2 * 86_400), "2 d");
        assert_eq!(age(0, 14 * 86_400), "2 w");
        assert_eq!(age(0, 90 * 86_400), "3 mo");
        assert_eq!(age(0, 800 * 86_400), "2 y");
    }

    #[test]
    fn urls() {
        assert_eq!(file_url("/home/u/a b/ö.txt"), "file:///home/u/a%20b/%C3%B6.txt");
        assert_eq!(file_url("/x/(1)!.md"), "file:///x/(1)!.md");
    }

    #[test]
    fn tints() {
        // As JavaScript computes it: h = (h * 31 + c) | 0, then |h| % 15.
        let js = |s: &str| {
            let mut h: i64 = 0;
            for u in s.encode_utf16() {
                h = ((h * 31 + i64::from(u)) as i32) as i64;
            }
            (h.abs() % 15) as usize
        };
        for name in ["Firefox", "", "a", "Zed Editor with a very long name indeed", "Ålänning"] {
            let palette_index = [
                0x3b6fd6, 0xd9822b, 0x2f9e8f, 0x4a86c8, 0x7a6a55, 0x3d4b8f, 0x3f8f5a, 0x7b3f8c, 0x8a3f78, 0x2c9b55, 0x2b4a6e, 0x5865c9, 0x3a6ea8, 0x6d4aff, 0xb0533f,
            ]
            .iter()
            .position(|&c| c == tint(name))
            .unwrap();
            assert_eq!(palette_index, js(name), "{name}");
        }
    }
}
