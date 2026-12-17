//! The drag shelf: files parked for dragging into other apps, plus tools that work on them. The
//! backend owns the items and runs the tools (`services::shelf`); this keeps the UI state
//! (selection, which tools apply, the status line) in one overlay, shown on one monitor at a
//! time, at the top left under its bar.
//!
//! Files come in by dropping them on the card or on the bar's shelf button (a drag resting on
//! the button opens the shelf, so the drop can land on the card instead), from `shell msg
//! shelf-add`/`shelf-move`/`paste`, from ~/AddToShelf and from Taildrop. They go out by dragging
//! a row (a link item drags out as its address too), or all of them at once.

mod view;

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rune::{Align, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec, ScreenEdge, Tx, WaylandLayer};

use crate::bar::Bar;
use crate::runtime;
use crate::services::shelf::{self as backend, Action, Event, Item, Job, LinkQr, Outcome, Peer};

pub use view::view;

/// The card's width.
pub const WIDTH: f32 = 300.0;
/// Room around the card for its shadow.
pub const MARGIN: f32 = 24.0;
/// Fixed: resizing a layer surface as the card grows makes Hyprland animate it. The card sizes
/// itself inside, and only it takes input.
const HEIGHT: f32 = 900.0;
/// Holding a drag over the bar button this long opens the shelf (spring-loading).
const SPRING: Duration = Duration::from_millis(400);

static HANDLE: OnceLock<OverlayHandle<Shelf>> = OnceLock::new();
/// The paths on the shelf, for the launcher's "On shelf" badge.
static HELD: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The monitor Hyprland has focused, where the shelf shows when something arrives.
static FOCUSED: Mutex<Option<String>> = Mutex::new(None);

pub struct Shelf {
    me: Option<OverlayHandle<Shelf>>,
    pub items: Vec<Item>,
    /// Paths of the selected items; tools work on these, or on everything when none are.
    selected: Vec<String>,
    /// Tools for the targets.
    actions: Vec<Action>,
    /// The inline section open under the tools: an action with options, "taildrop", "qr" or
    /// "more".
    open: Option<String>,
    /// Taildrop targets, loaded as the "taildrop" section opens.
    peers: Vec<Peer>,
    peers_loading: bool,
    /// The QR the "QR code" tool made, shown while `open` is "qr".
    link_qr: Option<LinkQr>,
    shares: Shares,
    status: Option<Status>,
    /// Actions running now.
    busy: Vec<String>,
    /// The monitor it's shown on.
    shown: Option<String>,
    /// The card is in the view: it outlives `shown` until the surface is gone (see `hide`).
    card: bool,
    /// Files are being dragged over the card.
    drop_hover: bool,
    /// The monitor whose bar button a drag is resting on.
    spring: Option<String>,
    /// The headless preview window (see `then`).
    preview: bool,
}

#[derive(Debug, Clone)]
struct Status {
    text: String,
    error: bool,
}

/// Top left, under the bar (`ExclusiveZone::Auto`), never taking the keyboard. Its display is
/// set as it shows.
pub fn spec() -> OverlaySpec<Shelf> {
    OverlaySpec::new("shell:shelf", (WIDTH + crate::theme::BAR_PADDING + MARGIN, HEIGHT), view)
        .options(OverlayOptions {
            keys: KeyPolicy::None,
            // Only the card takes clicks and drops.
            input: OverlayInput::Regions,
            ..Default::default()
        })
        .edge(ScreenEdge::Top)
        .align(Align::Start)
        .wayland_layer(WaylandLayer::Top)
        .animate_reveal()
}

/// Ties the shelf to itself and follows the backend.
pub fn install(handle: OverlayHandle<Shelf>) {
    let me = handle.clone();
    handle.update(move |s, _| s.me = Some(me));
    let to = handle.clone();
    runtime::forward(backend::watch(), move |event| to.update(move |s, tx| s.event(event, tx)));
    let _ = HANDLE.set(handle);
    backend::start();
}

fn with(f: impl FnOnce(&mut Shelf, &mut Tx) + Send + 'static) {
    if let Some(handle) = HANDLE.get() {
        handle.update(f);
    }
}

/// Focus moved to `monitor`.
pub fn focused(monitor: Option<String>) {
    *FOCUSED.lock().unwrap() = monitor;
}

/// Whether `path` is on the shelf.
pub fn holds(path: &str) -> bool {
    HELD.lock().unwrap().iter().any(|p| p == path)
}

fn focused_monitor() -> Option<String> {
    FOCUSED.lock().unwrap().clone()
}

/// `shell msg shelf`, or the bar button: shows the shelf on `monitor`, or hides it if it's
/// showing there.
pub fn toggle(monitor: Option<String>) {
    with(move |s, _| s.toggle(monitor));
}

/// Files dropped on the bar button on `monitor`.
pub fn dropped_on_button(monitor: Option<String>, paths: Vec<String>) {
    with(move |s, _| s.dropped(monitor, paths));
}

/// A drag is over the bar button on `monitor` (or has left it, `None`).
pub fn drag_over_button(monitor: Option<String>) {
    with(move |s, _| s.drag_over_button(monitor));
}

/// `shell msg paste`: the clipboard onto the shelf.
pub fn paste(monitor: Option<String>) {
    with(move |s, _| s.paste(monitor));
}

impl Shelf {
    pub fn new() -> Self {
        Self {
            me: None,
            items: Vec::new(),
            selected: Vec::new(),
            actions: Vec::new(),
            open: None,
            peers: Vec::new(),
            peers_loading: false,
            link_qr: None,
            shares: Shares::default(),
            status: None,
            busy: Vec::new(),
            shown: None,
            card: false,
            drop_hover: false,
            spring: None,
            preview: false,
        }
    }

    /// For the headless preview window: shown, with `items`.
    pub fn for_preview(items: Vec<Item>) -> Self {
        let mut s = Self::new();
        s.preview = true;
        s.shown = Some("preview".into());
        s.card = true;
        s.items = items;
        s.refresh_actions();
        // `SHELL_PREVIEW_QR=text`: the "QR code" tool's card, for checking it scans.
        if let Some(text) = std::env::var("SHELL_PREVIEW_QR").ok().filter(|t| !t.is_empty())
            && let Ok(qr) = backend::encode_qr(&text)
        {
            s.link_qr = Some(LinkQr { text, qr });
            s.open = Some("qr".into());
        }
        s
    }

    /// Runs `future` on the services runtime, then `apply` with its output back on the shelf,
    /// without animating. The preview window has no handle to come back through, so there it
    /// waits for the answer instead.
    fn then<R: Send + 'static>(&mut self, future: impl Future<Output = R> + Send + 'static, apply: impl FnOnce(&mut Shelf, R) + Send + 'static) {
        let Some(me) = self.me.clone() else {
            if self.preview {
                let out = runtime::block_on(future);
                apply(self, out);
            }
            return;
        };
        runtime::detach(async move {
            let out = future.await;
            me.update(move |s, tx| {
                apply(s, out);
                tx.instant();
            });
        });
    }

    fn event(&mut self, event: Event, tx: &mut Tx) {
        match event {
            Event::Items { items, reason } => {
                self.selected.retain(|p| items.iter().any(|i| &i.path == p));
                let loading = reason == "load";
                *HELD.lock().unwrap() = items.iter().map(|i| i.path.clone()).collect();
                self.items = items;
                self.refresh_actions();
                self.tell_bars();
                // Added from outside the bar (a Taildrop arriving, a file saved to ~/AddToShelf,
                // Dolphin's menu): show it, as a drop would.
                if matches!(reason.as_str(), "add" | "taildrop" | "moved") && self.shown.is_none() {
                    self.show(focused_monitor());
                }
                if loading {
                    tx.instant();
                }
            }
            Event::Job { job, state, message } => {
                if self.shares.changed(&job, &state) {
                    self.say(message, state == "failed");
                }
            }
        }
    }

    // ---- Showing and hiding

    fn toggle(&mut self, monitor: Option<String>) {
        if self.shown.is_some() && (monitor.is_none() || self.shown == monitor) {
            self.hide();
        } else {
            self.show(monitor);
        }
    }

    /// Shows the shelf on `monitor` (the first one if `None` or unknown), moving it there if it's
    /// showing elsewhere.
    fn show(&mut self, monitor: Option<String>) {
        let Some(me) = self.me.clone() else { return };
        let Some(screen) = crate::screens::on(monitor.as_deref()) else { return };
        let name = screen.name().unwrap_or_default();
        if self.shown.as_deref() == Some(name.as_str()) {
            return;
        }
        if self.shown.is_some() {
            // Moving: the surface goes and comes back on the other output.
            me.hide();
        }
        me.set_display(screen.target.clone());
        self.shown = Some(name);
        self.card = true;
        me.show();
        self.tell_bars();
    }

    /// Hides as a panel closes: the card drops its blur, then leaves (its entrance played
    /// backwards), then the surface goes (`leave`).
    pub fn hide(&mut self) {
        if self.shown.take().is_none() {
            return;
        }
        self.spring = None;
        self.drop_hover = false;
        self.tell_bars();
        let Some(me) = self.me.clone() else { return };
        crate::leave::leave(me, |s| s.shown.is_none(), |s| s.card = false, |_| {});
    }

    /// The bars' shelf buttons: the count, and which one is lit.
    fn tell_bars(&self) {
        let (count, shown) = (self.items.len(), self.shown.clone());
        crate::screens::set("shelf", |s| &s.bar, move |b: &mut Bar| {
            b.shelf_count = count;
            b.shelf_here = shown.is_some() && b.monitor == shown;
        });
    }

    // ---- Coming in

    /// Files dropped on the bar button on `monitor`, or on the card (`None`).
    fn dropped(&mut self, monitor: Option<String>, paths: Vec<String>) {
        self.spring = None;
        self.drop_hover = false;
        let n = paths.len();
        self.say(if n == 1 { "Added 1 item".into() } else { format!("Added {n} items") }, false);
        if monitor.is_some() && self.shown != monitor {
            self.show(monitor);
        }
        runtime::detach(backend::add(paths));
    }

    /// A drag rests on the bar button on `monitor` (or has left it): after a moment the shelf
    /// opens there, so the drop can land on the card instead.
    fn drag_over_button(&mut self, monitor: Option<String>) {
        if self.spring == monitor {
            return;
        }
        self.spring = monitor.clone();
        let Some(monitor) = monitor else { return };
        self.then(tokio_sleep(SPRING), move |s, ()| {
            if s.spring.as_deref() == Some(monitor.as_str()) && s.shown.as_deref() != Some(monitor.as_str()) {
                s.show(Some(monitor));
            }
        });
    }

    /// Puts the clipboard on the shelf and shows it, on `monitor` if it isn't showing yet. The
    /// new item comes back on top, selected.
    fn paste(&mut self, monitor: Option<String>) {
        if self.shown.is_none() {
            self.show(monitor.or_else(focused_monitor));
        }
        self.say("Pasting…".into(), false);
        self.busy.push("paste".into());
        self.then(backend::paste(), |s, outcome| s.finished("paste", outcome));
    }

    // ---- The items

    fn select(&mut self, path: String) {
        if let Some(i) = self.selected.iter().position(|p| *p == path) {
            self.selected.remove(i);
        } else {
            self.selected.push(path);
        }
        self.open = None;
        self.refresh_actions();
    }

    fn remove(&mut self, path: String) {
        runtime::detach(backend::remove(path));
    }

    fn clear(&mut self) {
        self.open = None;
        self.status = None;
        runtime::detach(backend::clear());
    }

    fn say(&mut self, text: String, error: bool) {
        self.status = (!text.is_empty()).then_some(Status { text, error });
    }

    /// The items tools work on: the selection, or everything.
    fn targets(&self) -> Vec<&Item> {
        if self.selected.is_empty() {
            self.items.iter().collect()
        } else {
            self.items.iter().filter(|i| self.selected.contains(&i.path)).collect()
        }
    }

    fn target_paths(&self) -> Vec<String> {
        self.targets().iter().map(|i| i.path.clone()).collect()
    }

    fn refresh_actions(&mut self) {
        // Folders get a trailing slash, so the tools can tell them apart without a stat.
        let paths: Vec<String> = self.targets().iter().map(|i| if i.kind == "folder" { format!("{}/", i.path) } else { i.path.clone() }).collect();
        if paths.is_empty() {
            self.actions.clear();
            return;
        }
        self.then(backend::actions(paths), |s, actions| s.actions = actions);
    }

    // ---- The tools

    /// Whether `id`'s tile is lit: its section is open, or its share's card is showing.
    fn is_on(&self, id: &str) -> bool {
        self.open.as_deref() == Some(id)
            || match id {
                "funnel" => self.shares.funnel.is_some() && self.shares.funnel_card,
                "wormhole" => self.shares.wormhole.is_some() && self.shares.wormhole_card,
                _ => false,
            }
    }

    fn activate(&mut self, action: Action) {
        // The QR is a card under the tools: its tile folds it away again.
        if action.id == "qr" && self.open.as_deref() == Some("qr") {
            self.open = None;
            return;
        }
        if action.id == "more" || action.id == "taildrop" || action.options.is_some() {
            self.open = (self.open.as_deref() != Some(action.id)).then(|| action.id.to_string());
            if self.open.as_deref() == Some("taildrop") {
                self.load_peers();
            }
            return;
        }
        self.open = None;
        if action.id == "copy-paths" {
            let paths = self.target_paths();
            let n = paths.len();
            self.say(if n == 1 { "Copied path".into() } else { format!("Copied {n} paths") }, false);
            copy(paths.join("\n"));
            return;
        }
        // A share that's running: the tile shows or hides its card instead of starting another.
        match action.id {
            "funnel" if self.shares.funnel.is_some() => self.shares.funnel_card = !self.shares.funnel_card,
            "wormhole" if self.shares.wormhole.is_some() => self.shares.wormhole_card = !self.shares.wormhole_card,
            _ => self.run(action.id.into(), String::new()),
        }
    }

    fn load_peers(&mut self) {
        self.peers_loading = true;
        self.then(backend::peers(), |s, peers| {
            s.peers_loading = false;
            match peers {
                Ok(peers) => s.peers = peers,
                Err(message) => {
                    s.peers.clear();
                    s.say(message, true);
                }
            }
        });
    }

    /// Sends the targets to `peer` with Taildrop.
    fn taildrop(&mut self, peer: String) {
        self.run("taildrop".into(), peer.clone());
        self.say(format!("Sending to {peer}…"), false);
    }

    fn cancel(&mut self, job: String) {
        runtime::detach(backend::cancel(job));
    }

    fn copy_wormhole(&mut self) {
        if let Some(code) = self.shares.wormhole.as_ref().and_then(|j| j.code.as_ref()) {
            copy(format!("wormhole receive {code}"));
            self.shares.wormhole_copied = true;
        }
    }

    fn copy_funnel(&mut self) {
        if let Some(url) = self.shares.funnel.as_ref().and_then(|j| j.url.clone()) {
            copy(url);
            self.say("Link copied".into(), false);
        }
    }

    fn run(&mut self, id: String, option: String) {
        self.open = None;
        let working = match id.as_str() {
            "funnel" => "Starting a funnel link…",
            "wormhole" => "Getting a wormhole code…",
            "shrink" => "Re-encoding, this can take a while…",
            "gif" => "Making a GIF…",
            "ocr" => "Reading text…",
            "hand" => "Handing to the shelf…",
            _ => "Working…",
        };
        self.say(working.into(), false);
        self.busy.push(id.clone());
        let files = self.target_paths();
        self.then(backend::run_action(id.clone(), option, files), move |s, outcome| s.finished(&id, outcome));
    }

    fn finished(&mut self, id: &str, outcome: Outcome) {
        self.busy.retain(|b| b != id);
        // A share's card says what's going on; the status line stays quiet.
        let message = if outcome.job.is_some() { String::new() } else { outcome.message };
        self.say(message, !outcome.ok);
        if let Some(qr) = outcome.qr {
            self.link_qr = Some(qr);
            self.open = Some("qr".into());
        }
        if let Some(job) = outcome.job {
            self.shares.start(job);
        }
        // The backend has put the results on the shelf; select them, so the next tool works on
        // them.
        let pick = if outcome.outputs.is_empty() { outcome.select } else { outcome.outputs };
        if !pick.is_empty() {
            self.selected = pick;
        }
        self.refresh_actions();
        if let Some(text) = outcome.copy {
            copy(text);
        }
    }
}

/// The running shares, each with a card that can be folded away while the share goes on.
#[derive(Debug, Default)]
struct Shares {
    funnel: Option<Job>,
    funnel_card: bool,
    wormhole: Option<Job>,
    wormhole_card: bool,
    /// The other side has the code and the files are on their way.
    wormhole_sending: bool,
    /// The receive command has been copied (for this code).
    wormhole_copied: bool,
}

impl Shares {
    /// A share just started (or was already running): show its card.
    fn start(&mut self, job: Job) {
        match job.kind {
            "funnel" => {
                self.funnel = Some(job);
                self.funnel_card = true;
            }
            "wormhole" => {
                self.wormhole = Some(job);
                self.wormhole_card = true;
                self.wormhole_sending = false;
                self.wormhole_copied = false;
            }
            _ => {}
        }
    }

    /// Share `job` changed to `state`. Whether that's news for the status line: a share that's
    /// ended says how, while one that's now sending says so on its card.
    fn changed(&mut self, job: &str, state: &str) -> bool {
        let is = |share: &Option<Job>| share.as_ref().is_some_and(|s| s.id == job);
        if is(&self.wormhole) {
            if state == "sending" {
                self.wormhole_sending = true;
                return false;
            }
            self.wormhole = None;
        } else if is(&self.funnel) {
            self.funnel = None;
        } else {
            return false;
        }
        true
    }
}

/// A tokio timer, made on the runtime (one can't be created on the UI thread).
async fn tokio_sleep(delay: Duration) {
    tokio::time::sleep(delay).await;
}

fn copy(text: String) {
    runtime::detach(async move { crate::services::spawn("wl-copy", &["--", &text]).await });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::shelf::Qr;

    fn job(id: &str, kind: &'static str) -> Job {
        Job { id: id.into(), kind, url: None, code: Some("7-crossover-clockwork".into()), qr: Qr::default(), files: Vec::new() }
    }

    #[test]
    fn wormhole_lifecycle() {
        let mut shares = Shares::default();
        shares.start(job("w", "wormhole"));
        shares.wormhole_card = false;
        shares.wormhole_copied = true;
        // Someone else's share: nothing to say.
        assert!(!shares.changed("other", "done"));
        // Sending shows on the card, not the status line.
        assert!(!shares.changed("w", "sending"));
        assert!(shares.wormhole_sending);
        assert!(shares.wormhole.is_some());
        assert!(shares.changed("w", "done"));
        assert!(shares.wormhole.is_none());
        // A new one starts fresh, card shown.
        shares.start(job("w2", "wormhole"));
        assert!(shares.wormhole_card && !shares.wormhole_sending && !shares.wormhole_copied);
    }
}
