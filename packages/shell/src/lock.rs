//! The lock screen: `shell msg lock` (hypridle's lock command, so `loginctl lock-session`, the
//! session menu's Lock and idle all come here) locks the session with Wayland's
//! `ext_session_lock_v1` (rune's `AppHandle::lock_session`) and covers every display with a
//! lock surface: the display's wallpaper, blurred, the time, and a password field checked with
//! PAM (`services::auth`). Below it, what's safe to show: the battery, what's playing (with
//! play/pause), how many notifications came in, and whether a Claude task waits.
//!
//! The protocol fails closed: if the shell dies while locked, the session stays locked. The
//! shell keeps a marker in `$XDG_RUNTIME_DIR` while locked, and a shell that starts and finds it
//! locks again (Hyprland's `misc.allow_session_lock_restore` lets it take over), so systemd's
//! restart brings the lock screen back. If the compositor refuses the lock, hyprlock locks
//! instead.

use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use chrono::Local;
use rune::{
    Beat, Color, Cursor, Display, DisplayTarget, El, KeyEvent, LiveText, LoopSpec, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec,
    Sequence, SessionLockEvent, SessionLockHandle, SurfaceFit, TextEdit, TextStyle, Transition, Tx, WaylandSurface, col, el, row, text, text_input,
};
use serde::Deserialize;
use zeroize::Zeroizing;

use crate::icons::icon;
use crate::services::icons::{self as images, Art};
use crate::services::media::Track;
use crate::theme::{self, P};
use crate::ui;

const CLOCK: TextStyle = TextStyle::new(112.0, 600.0).family(theme::GEIST).features("'tnum' 1");
const DATE: TextStyle = TextStyle::new(20.0, 500.0).family(theme::GEIST);
const FIELD: TextStyle = TextStyle::new(16.0, 500.0).family(theme::GEIST);
const FIELD_W: f32 = 340.0;
const FIELD_H: f32 = 48.0;

/// Shakes the field after a wrong password.
const SHAKE: &[Beat] = &[
    Beat::new(0.0),
    Beat::new(0.06).translate(-10.0, 0.0),
    Beat::new(0.14).translate(9.0, 0.0),
    Beat::new(0.22).translate(-6.0, 0.0),
    Beat::new(0.3).translate(3.0, 0.0),
    Beat::new(0.38),
];

/// What the lock screen shows besides the time: only what's fine for anyone to see.
#[derive(Clone, Default, PartialEq)]
pub struct Info {
    /// Percent and charging, on a machine with a battery.
    pub battery: Option<(u32, bool)>,
    pub track: Option<Track>,
    /// Notifications held back while away.
    pub unread: usize,
    /// Claude sessions or tasks waiting for you.
    pub agents: usize,
}

pub struct LockScreen {
    me: Option<OverlayHandle<LockScreen>>,
    time: LiveText,
    date: String,
    password: TextEdit,
    /// A check is running.
    checking: bool,
    error: Option<String>,
    /// Wrong passwords so far (each one shakes the field anew).
    failures: u32,
    wallpaper: Option<Art>,
    info: Info,
    user: String,
}

impl LockScreen {
    fn new(time: LiveText, wallpaper: Option<Art>, info: Info) -> Self {
        Self {
            me: None,
            time,
            date: Local::now().format("%A %-d %B").to_string(),
            password: TextEdit::new("").secure(),
            checking: false,
            error: None,
            failures: 0,
            wallpaper,
            info,
            user: crate::services::auth::user(),
        }
    }

    fn submit(&mut self) {
        if self.checking || self.password.text.is_empty() {
            return;
        }
        let password = Zeroizing::new(std::mem::take(&mut self.password.text));
        self.password = TextEdit::new("").secure();
        self.checking = true;
        self.error = None;
        let Some(me) = self.me.clone() else { return };
        std::thread::spawn(move || {
            let result = crate::services::auth::check(password);
            me.update(move |s, _| {
                s.checking = false;
                match result {
                    Ok(()) => unlock(),
                    Err(e) => {
                        s.failures += 1;
                        s.error = Some(if e.contains("Authentication failure") { "Wrong password".into() } else { e });
                    }
                }
            });
        });
    }
}

// ---- Locking

struct Locked {
    handle: SessionLockHandle,
    /// Each display's lock surface, by the display's native id.
    screens: Vec<(Option<rune::NativeDisplayId>, OverlayHandle<LockScreen>)>,
    /// The compositor confirmed it.
    confirmed: bool,
}

static LOCKED: Mutex<Option<Locked>> = Mutex::new(None);
static INFO: LazyLock<Mutex<Info>> = LazyLock::new(Default::default);
static CLOCKS: Mutex<Vec<LiveText>> = Mutex::new(Vec::new());

fn marker() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_else(|| "/tmp".into());
    let name = if std::env::var_os("SHELL_SOCKET").is_some() { "shell-locked-test" } else { "shell-locked" };
    PathBuf::from(runtime).join(name)
}

/// Locks the session, unless it's locked already.
pub fn lock() {
    let Some(app) = crate::screens::app() else { return };
    let mut locked = LOCKED.lock().unwrap();
    if locked.is_some() {
        return;
    }
    let _ = std::fs::write(marker(), b"");
    let handle = app.lock_session(on_event);
    // The surfaces go up right away, so the compositor has a frame to show the moment it locks.
    let screens = crate::screens::with(|screens| screens.iter().map(|s| (s.display.native_id(), open(&s.display, s.target.clone()))).collect());
    *locked = Some(Locked { handle, screens, confirmed: false });
    drop(locked);
    eprintln!("lock: locking");
    test_unlock();
}

/// A display plugged in while locked gets a lock surface too.
pub fn display_added(display: &Display, target: DisplayTarget) {
    let mut locked = LOCKED.lock().unwrap();
    let Some(l) = locked.as_mut() else { return };
    if l.screens.iter().any(|(id, _)| id.is_some() && *id == display.native_id()) {
        return;
    }
    l.screens.push((display.native_id(), open(display, target)));
}

pub fn display_removed(display: &Display) {
    let mut locked = LOCKED.lock().unwrap();
    let Some(l) = locked.as_mut() else { return };
    l.screens.retain(|(id, overlay)| {
        let gone = id.is_some() && *id == display.native_id();
        if gone {
            overlay.close();
        }
        !gone
    });
}

fn open(display: &Display, target: DisplayTarget) -> OverlayHandle<LockScreen> {
    let app = crate::screens::app().expect("the app is up");
    let size = ((display.size.0 as f64 / display.scale) as f32, (display.size.1 as f64 / display.scale) as f32);
    let wallpaper = wallpaper_for(display.name.as_deref());
    let info = INFO.lock().unwrap().clone();
    let time = LiveText::new(Local::now().format("%H:%M").to_string());
    CLOCKS.lock().unwrap().push(time.clone());
    let handle = app.overlay(move || {
        let spec = OverlaySpec::new("shell:lock", size, view)
            .options(OverlayOptions { display: target, input: OverlayInput::All, ..Default::default() })
            .wayland(WaylandSurface::SessionLock)
            .on_key(on_key);
        (spec, LockScreen::new(time, wallpaper, info))
    });
    let me = handle.clone();
    handle.update(move |s, tx| {
        s.me = Some(me);
        tx.focus_when_shown("password", false);
    });
    handle.show();
    handle
}

fn on_event(event: SessionLockEvent) {
    match event {
        SessionLockEvent::Locked => {
            eprintln!("lock: locked");
            if let Some(l) = LOCKED.lock().unwrap().as_mut() {
                l.confirmed = true;
            }
        }
        SessionLockEvent::Unlocked => {
            eprintln!("lock: unlocked");
            close_all();
        }
        SessionLockEvent::Finished => {
            let confirmed = LOCKED.lock().unwrap().as_ref().is_some_and(|l| l.confirmed);
            close_all();
            if !confirmed {
                // Refused (another lock screen holds it?): don't leave the session unlocked.
                eprintln!("lock: the compositor refused the lock; hyprlock locks instead");
                fallback();
            }
        }
        other => {
            eprintln!("lock: {other:?}; hyprlock locks instead");
            close_all();
            fallback();
        }
    }
}

fn fallback() {
    if cfg!(debug_assertions) && std::env::var_os("SHELL_SOCKET").is_some() {
        return eprintln!("lock: (a test copy doesn't start hyprlock)");
    }
    crate::ui::launch(&["sh", "-c", "pidof hyprlock || exec uwsm-app -- hyprlock"]);
}

fn close_all() {
    let Some(l) = LOCKED.lock().unwrap().take() else { return };
    for (_, overlay) in &l.screens {
        overlay.close();
    }
    CLOCKS.lock().unwrap().clear();
    let _ = std::fs::remove_file(marker());
    drop(l.handle);
}

/// The password was right.
fn unlock() {
    let locked = LOCKED.lock().unwrap();
    if let Some(l) = locked.as_ref() {
        l.handle.unlock();
    }
}

/// A debug build run as a test copy unlocks by itself after `SHELL_LOCK_TEST_UNLOCK` seconds, so
/// the lock can be tried without a password. Never in a release build.
fn test_unlock() {
    if !cfg!(debug_assertions) || std::env::var_os("SHELL_SOCKET").is_none() {
        return;
    }
    let Some(secs) = std::env::var("SHELL_LOCK_TEST_UNLOCK").ok().and_then(|s| s.parse::<u64>().ok()) else { return };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(secs.min(60)));
        eprintln!("lock: test unlock");
        unlock();
    });
}

/// At start: a marker left by a shell that died while locked means the session still is.
pub fn install() {
    preload();
    if marker().exists() {
        eprintln!("lock: the session was left locked; locking again");
        // Once the screens are up.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            lock();
        });
    }
}

/// Each second, from the clock service.
pub fn tick(time: &str) {
    for clock in CLOCKS.lock().unwrap().iter() {
        clock.set(time);
    }
}

/// What the services said last, for lock screens made later and those up now.
pub fn info(f: impl FnOnce(&mut Info)) {
    let info = {
        let mut info = INFO.lock().unwrap();
        let before = info.clone();
        f(&mut info);
        if *info == before {
            return;
        }
        info.clone()
    };
    if let Some(l) = LOCKED.lock().unwrap().as_ref() {
        for (_, overlay) in &l.screens {
            let info = info.clone();
            overlay.update(move |s, tx| {
                s.info = info;
                tx.instant();
            });
        }
    }
}

// ---- Wallpapers

#[derive(Deserialize)]
struct Wallpaper {
    /// "desc:<monitor description>", an output name, or "" for any.
    monitor: String,
    path: String,
}

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    wallpapers: Vec<Wallpaper>,
}

/// Blurred, small copies of the wallpapers (`$XDG_CONFIG_HOME/shell/lock.json`), by monitor.
static WALLPAPERS: Mutex<Vec<(String, Art)>> = Mutex::new(Vec::new());

/// Reads and blurs the wallpapers in the background, so locking doesn't wait for a decode.
fn preload() {
    std::thread::spawn(|| {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
        let Ok(json) = std::fs::read_to_string(config.join("shell/lock.json")) else { return };
        let Ok(config) = serde_json::from_str::<Config>(&json) else { return eprintln!("lock: lock.json isn't readable") };
        for w in config.wallpapers {
            if let Some(art) = blurred(&w.path) {
                WALLPAPERS.lock().unwrap().push((w.monitor, art));
            }
        }
    });
}

/// The image at `path`, shrunk and blurred hard: stretched over a screen it's only the
/// wallpaper's colours in broad washes. (A lighter blur kept shapes you could almost make out,
/// which was uncomfortable to look at.)
fn blurred(path: &str) -> Option<Art> {
    let image = ::image::open(path).ok()?;
    let small = image.resize(192, 192, ::image::imageops::FilterType::Triangle);
    let soft = ::image::imageops::blur(&small.to_rgba8(), 14.0);
    let (w, h) = soft.dimensions();
    images::raster(w, h, soft.into_raw())
}

fn wallpaper_for(name: Option<&str>) -> Option<Art> {
    let description = name.and_then(monitor_description);
    let wallpapers = WALLPAPERS.lock().unwrap();
    let pick = |want: &dyn Fn(&str) -> bool| wallpapers.iter().find(|(m, _)| want(m)).map(|(_, art)| art.clone());
    pick(&|m| description.as_deref().is_some_and(|d| m.strip_prefix("desc:") == Some(d)))
        .or_else(|| pick(&|m| name.is_some_and(|n| m == n)))
        .or_else(|| pick(&|m| m.is_empty()))
}

/// Hyprland's description of output `name` ("Technical Concepts Ltd 27R83U X2414000812").
fn monitor_description(name: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Monitor {
        name: String,
        description: String,
    }
    let out = std::process::Command::new("hyprctl").args(["monitors", "-j"]).output().ok()?;
    let monitors: Vec<Monitor> = serde_json::from_slice(&out.stdout).ok()?;
    monitors.into_iter().find(|m| m.name == name).map(|m| m.description)
}

// ---- View

fn on_key(s: &mut LockScreen, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.key == rune::Key::Escape {
        s.password = TextEdit::new("").secure();
        s.error = None;
        return true;
    }
    false
}

pub fn view(s: &LockScreen, _: &mut rune::Cx<LockScreen>) -> El {
    let background = match &s.wallpaper {
        Some(art) => el().absolute(0.0, 0.0).w_full().h_full().pixels_fit(&art.pixels, SurfaceFit::Fill),
        None => el().absolute(0.0, 0.0).w_full().h_full().fill(theme::srgb(0x0b1418, 1.0)),
    };
    let scrim = el().absolute(0.0, 0.0).w_full().h_full().fill(theme::srgb(0x000000, 0.45));

    let clock = col()
        .key("clock")
        .items_center()
        .gap(4.0)
        .child(text("00:00").live_text(&s.time).font(CLOCK).color(P.white))
        .child(text(s.date.clone()).font(DATE).color(P.white.alpha(0.8)));

    let center = col()
        .w_full()
        .grow(1.0)
        .items_center()
        .justify_center()
        .gap(36.0)
        .child(clock)
        .child(col().items_center().gap(12.0).child(field(s)).child(under_field(s)));

    col()
        .w_full()
        .h_full()
        .child(background)
        .child(scrim)
        .child(center)
        .child(row().w_full().justify_center().pb(36.0).child(status(&s.info)))
}

fn field(s: &LockScreen) -> El {
    let input = text_input(&s.password, FIELD)
        .key("password")
        .label("Password")
        .single_line()
        .secure()
        .grow(1.0)
        .shrink()
        .h(FIELD_H)
        .py(((FIELD_H - FIELD.line_px()) / 2.0).max(0.0))
        .color(P.white)
        .placeholder(if s.checking { "Checking…" } else { "Password" }, P.white.alpha(0.5))
        .on_edit(|s: &mut LockScreen| &mut s.password)
        .on_submit(|s: &mut LockScreen, _: &mut Tx| s.submit());
    let end = if s.checking {
        icon("refresh", 16.0).color(P.white.alpha(0.8)).key("checking").looping(LoopSpec::rotation(1.0).essential(true))
    } else {
        icon("arrow-right", 16.0).color(P.white.alpha(0.8)).key("go")
    };
    let go = row()
        .key("submit")
        .hit()
        .size(36.0, 36.0)
        .radius(18.0)
        .center()
        .hover_fill(P.white.alpha(0.12))
        .cursor(Cursor::Pointer)
        .child(end)
        .on_press(|s: &mut LockScreen| s.submit());
    let mut pill = row()
        .key("field")
        .w(FIELD_W)
        .h(FIELD_H)
        .pl(20.0)
        .pr(6.0)
        .center_y()
        .gap(8.0)
        .radius(FIELD_H / 2.0)
        .fill(P.white.alpha(0.14))
        .border(1.0, if s.error.is_some() { P.warn.alpha(0.8) } else { P.white.alpha(0.22) })
        .motion(theme::QUICK)
        .child(icon("lock", 16.0).color(P.white.alpha(0.7)))
        .child(input)
        .child(go);
    if s.failures > 0 {
        // A spec that differs from the last one plays again: the delay alternates.
        let delay = if s.failures.is_multiple_of(2) { 0.0 } else { 0.001 };
        pill = pill.looping(LoopSpec::sequence(Sequence::new(SHAKE).delay(delay).release()));
    }
    pill
}

fn under_field(s: &LockScreen) -> El {
    match &s.error {
        Some(error) => row()
            .key(format!("error-{}", s.failures))
            .transition(Transition::offset(0.0, -4.0).combined(Transition::opacity()))
            .child(text(error.clone()).font(theme::BODY).color(P.warn_text)),
        None => row().key("user").child(text(s.user.clone()).font(theme::BODY).color(P.white.alpha(0.6))),
    }
}

fn status(info: &Info) -> El {
    let chip = |key: &str, child: El| {
        row().key(key.to_string()).h(34.0).px(14.0).center_y().gap(8.0).radius(17.0).fill(P.white.alpha(0.1)).child(child)
    };
    let mut bar = row().center_y().gap(10.0);
    if let Some((percent, charging)) = info.battery {
        let color = if percent <= 20 && !charging { P.warn_text } else { P.white };
        bar = bar.child(chip(
            "battery",
            row().center_y().gap(6.0).children(charging.then(|| icon("bolt", 14.0).color(P.online))).child(text(format!("{percent}%")).font(theme::BODY).color(color)),
        ));
    }
    if let Some(track) = &info.track {
        let player = track.player.clone();
        let words = if track.artist.is_empty() { track.title.clone() } else { format!("{} · {}", track.title, track.artist) };
        let toggle = ui::button("play-pause", Color::TRANSPARENT)
            .size(26.0, 26.0)
            .px(0.0)
            .radius(13.0)
            .center()
            .child(icon(if track.playing { "pause" } else { "play" }, 13.0).color(P.white))
            .on_press(move |_: &mut LockScreen| crate::runtime::detach(crate::services::media::play_pause(player.clone())));
        bar = bar.child(
            row()
                .key("track")
                .h(34.0)
                .pl(14.0)
                .pr(4.0)
                .center_y()
                .gap(8.0)
                .radius(17.0)
                .fill(P.white.alpha(0.1))
                .child(icon("music", 14.0).color(P.white.alpha(0.8)))
                .child(row().max_w(320.0).shrink().child(text(words).font(theme::BODY).color(P.white).truncate()))
                .child(toggle),
        );
    }
    if info.unread > 0 {
        let words = if info.unread == 1 { "1 notification".to_string() } else { format!("{} notifications", info.unread) };
        bar = bar.child(chip("unread", row().center_y().gap(6.0).child(icon("bell", 14.0).color(P.white.alpha(0.8))).child(text(words).font(theme::BODY).color(P.white))));
    }
    if info.agents > 0 {
        let words = if info.agents == 1 { "Claude needs you".to_string() } else { format!("Claude needs you ({})", info.agents) };
        bar = bar.child(chip("agents", row().center_y().gap(6.0).child(icon("spark", 13.0).color(P.warn_text)).child(text(words).font(theme::BODY).color(P.white))));
    }
    bar
}

/// The lock screen with made-up state, for `--window lock` (no lock is taken).
pub fn preview() -> rune::WindowSpec<LockScreen> {
    let init = || {
        let wallpaper = std::env::var("SHELL_PREVIEW_WALLPAPER").ok().and_then(|p| blurred(&p));
        let mut s = LockScreen::new(LiveText::new("14:21"), wallpaper, Info { battery: Some((64, false)), track: None, unread: 3, agents: 1 });
        if std::env::var_os("SHELL_PREVIEW_WRONG").is_some() {
            s.error = Some("Wrong password".into());
            s.failures = 1;
        }
        s
    };
    let mut spec = rune::AppSpec::new("lock", (1280.0, 800.0), init, view);
    spec.on_key = Some(on_key);
    rune::WindowSpec::new("lock", spec)
}
