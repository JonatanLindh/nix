//! Screenshots and screen recordings (Screenshot.qml): the capture overlays' shared state,
//! saving a shot cut from an overlay's frozen frame or recording with wf-recorder, and the
//! notification afterwards (click opens it in Gradia; Copy text runs the shelf's OCR; Add to
//! shelf puts it on the shelf). The overlay itself, one per monitor, is in [`overlay`].
//!
//! Opened by `shell msg screenshot` (or `screenshot-window`, `screenshot-screen`); while a
//! recording runs, those stop it instead, as does the bar's recording indicator.

pub mod geometry;
pub(crate) mod overlay;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rune::OverlayHandle;

use crate::bar::Bar;
use crate::runtime;
use crate::services::screenshot::{self as capture, Snapshot};
use geometry::Rect;
use overlay::Overlay;

/// What the capture takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Selection,
    Screen,
    Window,
}

/// The toolbar's choices, the same on every monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub mode: Mode,
    pub video: bool,
    pub pointer: bool,
}

/// What a recording records.
enum Target {
    Output(String),
    /// A global logical rectangle.
    Area(Rect),
}

/// How long the overlay gets to leave the screen before a recording starts, so it isn't in it.
const SETTLE: Duration = Duration::from_millis(180);

struct Model {
    /// The overlays are up, or about to be (their stills are being taken).
    active: bool,
    /// Counts openings, so a slow snapshot doesn't show after the overlays closed or reopened,
    /// and so each has its own stills.
    opening: u64,
    settings: Settings,
    /// The monitor whose overlay last saw the pointer move; only it highlights a window, as
    /// leaving one overlay for another doesn't reliably tell the first.
    pointer_monitor: Option<String>,
    /// The last selection per monitor, in its logical coordinates, so the next capture starts
    /// from it (like GNOME's).
    selections: BTreeMap<String, Rect>,
    overlays: Vec<OverlayHandle<Overlay>>,
    /// wf-recorder's pid while a recording runs.
    recording: Option<u32>,
}

static MODEL: Mutex<Model> = Mutex::new(Model {
    active: false,
    opening: 0,
    settings: Settings { mode: Mode::Selection, video: false, pointer: false },
    pointer_monitor: None,
    selections: BTreeMap::new(),
    overlays: Vec::new(),
    recording: None,
});

fn model() -> std::sync::MutexGuard<'static, Model> {
    MODEL.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The overlay as a window on a made-up 1280×720 monitor (a gradient for the screen, two
/// windows), for `SHELL_PREVIEW=1 … --window screenshot --snap/--script/--tree`. Capturing in it
/// would cut from stills that aren't there: scripts shouldn't press the shutter.
pub fn preview() -> rune::WindowSpec<Overlay> {
    use crate::services::screenshot::{Monitor, Still};
    let init = || {
        let (w, h) = (1280u32, 720u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(40 + x * 120 / w) as u8, (60 + y * 100 / h) as u8, 110, 255]);
            }
        }
        let pixels = rune::Pixels::new();
        pixels.set(w, h, rgba);
        let still = Still { plain: pixels.clone(), pointer: pixels, plain_path: PathBuf::new(), pointer_path: PathBuf::new(), width: w };
        let monitor = Monitor { name: "preview".into(), x: 0.0, y: 0.0, w: w as f32, h: h as f32, focused: true };
        let windows = vec![Rect::new(80.0, 60.0, 520.0, 380.0), Rect::new(660.0, 120.0, 540.0, 460.0)];
        let mode = match std::env::var("SHELL_PREVIEW_MODE").as_deref() {
            Ok("screen") => Mode::Screen,
            Ok("window") => Mode::Window,
            _ => Mode::Selection,
        };
        Overlay::new(monitor, still, windows, Settings { mode, video: false, pointer: false }, None)
    };
    let mut spec = rune::AppSpec::new("screenshot", (1280.0, 720.0), init, overlay::view);
    spec.on_key = Some(overlay::on_key);
    rune::WindowSpec::new("screenshot", spec)
}

/// From a keybind: opens the overlays in `mode`, or stops the recording if one runs.
pub fn open(mode: Mode) {
    let opening = {
        let mut m = model();
        if m.recording.is_some() {
            drop(m);
            stop();
            return;
        }
        m.settings.mode = mode;
        if m.active {
            drop(m);
            settings_changed();
            return;
        }
        m.active = true;
        m.opening += 1;
        m.opening
    };
    runtime::detach(async move {
        let snapshot = capture::snapshot(capture::stills_dir(opening)).await;
        let current = {
            let m = model();
            m.active && m.opening == opening
        };
        if current {
            show(snapshot);
        } else {
            capture::forget_stills(opening).await;
        }
    });
}

/// An overlay on every monitor grim took.
fn show(mut snapshot: Snapshot) {
    if snapshot.stills.is_empty() {
        model().active = false;
        runtime::detach(capture::note("Screenshot failed".into(), "Couldn't capture the screen".into()));
        return;
    }
    let Some(app) = crate::screens::app() else { return };
    let (settings, selections) = {
        let m = model();
        (m.settings, m.selections.clone())
    };
    let mut overlays = Vec::new();
    for monitor in snapshot.monitors {
        let Some(still) = snapshot.stills.remove(&monitor.name) else { continue };
        let Some(screen) = crate::screens::on(Some(&monitor.name)).filter(|s| s.name().as_deref() == Some(monitor.name.as_str())) else {
            continue;
        };
        let state = Overlay::new(monitor.clone(), still, snapshot.windows.clone(), settings, selections.get(&monitor.name).copied());
        let target = screen.target;
        let focused = monitor.focused;
        let handle = app.overlay(move || (overlay::spec(target, focused), state));
        let me = handle.clone();
        handle.update(move |o, _| o.me = Some(me));
        handle.show();
        if focused {
            handle.request_keys();
        }
        overlays.push(handle);
    }
    let mut m = model();
    // Closed again while they opened.
    if !m.active {
        overlays.iter().for_each(OverlayHandle::close);
        return;
    }
    m.overlays = overlays;
}

/// Closes the overlays without capturing.
pub fn close() {
    let opening = {
        let m = model();
        m.active.then_some(m.opening)
    };
    if let Some(opening) = opening {
        runtime::detach(capture::forget_stills(opening));
    }
    hide();
}

/// Takes the overlays off the screen, leaving their stills.
fn hide() {
    let overlays = {
        let mut m = model();
        m.active = false;
        m.pointer_monitor = None;
        std::mem::take(&mut m.overlays)
    };
    for overlay in overlays {
        overlay.close();
    }
}

/// Changes the toolbar's choices on every monitor.
fn set(f: impl FnOnce(&mut Settings)) {
    f(&mut model().settings);
    settings_changed();
}

fn settings_changed() {
    let (settings, overlays) = {
        let m = model();
        (m.settings, m.overlays.clone())
    };
    for overlay in overlays {
        overlay.update_if(move |o, _| {
            let changed = o.settings != settings;
            o.settings = settings;
            changed
        });
    }
}

/// The pointer moved on `monitor`'s overlay.
fn pointer_on(monitor: &str) {
    let overlays = {
        let mut m = model();
        if m.pointer_monitor.as_deref() == Some(monitor) {
            return;
        }
        m.pointer_monitor = Some(monitor.to_string());
        m.overlays.clone()
    };
    for overlay in overlays {
        let monitor = monitor.to_string();
        overlay.update(move |o, _| o.here = o.monitor.name == monitor);
    }
}

fn remember(monitor: &str, sel: Option<Rect>) {
    let mut m = model();
    match sel {
        Some(sel) => m.selections.insert(monitor.to_string(), sel),
        None => m.selections.remove(monitor),
    };
}

/// Saves the part `crop` (physical pixels) of the still at `still`, copies it to the
/// clipboard, then announces it.
fn save_frozen(still: PathBuf, crop: (u32, u32, u32, u32)) {
    let opening = model().opening;
    hide();
    let file = capture::pictures_dir().join(format!("Screenshot from {}.png", geometry::stamp(chrono::Local::now())));
    runtime::detach(async move {
        let result = capture::save(still, crop, file.clone()).await;
        capture::forget_stills(opening).await;
        match result {
            Ok(()) => announce(file, false).await,
            Err(e) => capture::note("Screenshot failed".into(), format!("Saving the capture failed: {e}")).await,
        }
    });
}

/// Records `target` once the overlays are off the screen.
fn record(target: Target) {
    close();
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        start_recording(target);
    });
}

fn start_recording(target: Target) {
    let file = capture::videos_dir().join(format!("Screencast from {}.mp4", geometry::stamp(chrono::Local::now())));
    let target = match target {
        Target::Output(name) => vec!["-o".to_string(), name],
        Target::Area(rect) => vec!["-g".to_string(), geometry::geometry(rect)],
    };
    let child = std::fs::create_dir_all(capture::videos_dir()).and_then(|()| {
        std::process::Command::new("wf-recorder")
            .arg("-f")
            .arg(&file)
            .args(&target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    });
    let mut child = match child {
        Ok(child) => child,
        Err(e) => {
            runtime::detach(capture::note("Recording failed".into(), format!("wf-recorder: {e}")));
            return;
        }
    };
    model().recording = Some(child.id());
    let since = Instant::now();
    tell_bars(Some(0));
    // The bar's indicator counts up each second until wf-recorder exits.
    std::thread::spawn(move || {
        let mut shown = 0;
        while let Ok(None) = child.try_wait() {
            std::thread::sleep(Duration::from_millis(250));
            let seconds = since.elapsed().as_secs();
            if seconds != shown && model().recording.is_some() {
                shown = seconds;
                tell_bars(Some(seconds));
            }
        }
        model().recording = None;
        tell_bars(None);
        // wf-recorder finishes the file on SIGINT; it exits 0, 130 or 255 then.
        if file.exists() {
            runtime::detach(announce(file, true));
        } else {
            runtime::detach(capture::note("Recording failed".into(), "wf-recorder didn't write a file".into()));
        }
    });
}

/// The bars' recording indicator: seconds so far, or `None` when nothing records.
fn tell_bars(seconds: Option<u64>) {
    crate::screens::set("recording", |s| &s.bar, move |b: &mut Bar| b.recording = seconds);
}

/// Stops the recording; wf-recorder finishes the file on SIGINT.
pub fn stop() {
    if let Some(pid) = model().recording {
        let pid = pid.to_string();
        runtime::detach(async move { crate::services::spawn("kill", &["-INT", &pid]).await });
    }
}

/// The notification about `file`, and whichever of its actions is picked.
async fn announce(file: PathBuf, video: bool) {
    if let Some(action) = capture::notify(file.clone(), video).await {
        act(&action, &file, video);
    }
}

fn act(action: &str, file: &Path, video: bool) {
    let path = file.to_string_lossy().into_owned();
    if action == "shelf" {
        runtime::detach(crate::services::shelf::add(vec![path]));
    } else if action == "ocr" {
        // The shelf's OCR tool: the text goes on the clipboard, and a notification says so.
        runtime::detach(async move {
            let outcome = crate::services::shelf::run_action("ocr".into(), String::new(), vec![path]).await;
            match outcome.copy {
                Some(text) => {
                    crate::services::picker::copy(text);
                    capture::note(outcome.message, String::new()).await;
                }
                None => capture::note("Copy text failed".into(), outcome.message).await,
            }
        });
    } else if let Some(command) = capture::action_command(action, file, video) {
        runtime::detach(async move {
            let args: Vec<&str> = command[1..].iter().map(String::as_str).collect();
            crate::services::spawn(&command[0], &args).await;
        });
    }
}
