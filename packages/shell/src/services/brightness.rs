//! Screen brightness (Brightness.qml): the first backlight in sysfs, and setting it through
//! brightnessctl (which goes through logind, so needs no root). The desktop has no backlight,
//! which shows as `None`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::SinkExt;
use futures::channel::mpsc::Sender;

const BACKLIGHTS: &str = "/sys/class/backlight";
/// sysfs doesn't reliably tell when brightness changes (the brightness keys run brightnessctl,
/// the firmware may change it too), so it's read this often; the OSD wants it soon.
const POLL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// The backlight's name in sysfs ("intel_backlight").
    pub device: String,
    pub max: u32,
    pub current: u32,
}

impl State {
    pub fn fraction(&self) -> f32 {
        self.current as f32 / self.max.max(1) as f32
    }

    pub fn percent(&self) -> u32 {
        (self.fraction() * 100.).round() as u32
    }
}

fn read_number(path: &Path) -> Option<u32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The first backlight there is, by name.
fn find() -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(BACKLIGHTS)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    found.sort();
    found.into_iter().next()
}

fn read(dir: &Path) -> Option<State> {
    Some(State {
        device: dir.file_name()?.to_string_lossy().into_owned(),
        max: read_number(&dir.join("max_brightness"))?,
        current: read_number(&dir.join("brightness"))?,
    })
}

/// `None` without a backlight.
pub fn watch() -> futures::channel::mpsc::Receiver<Option<State>> {
    crate::runtime::stream(4, run)
}

async fn run(mut out: Sender<Option<State>>) {
    let mut last = None;
    let mut dir = None;
    loop {
        if dir.is_none() {
            dir = find();
        }
        let state = dir.as_deref().and_then(read);
        if state.is_none() {
            // Gone, or never there; look again, but rarely.
            dir = None;
        }
        if state != last {
            last = state.clone();
            if out.send(state).await.is_err() {
                return;
            }
        }
        tokio::time::sleep(if dir.is_some() {
            POLL
        } else {
            Duration::from_secs(30)
        })
        .await;
    }
}

/// The step brightnessctl is sent for `fraction` of the slider: whole percent, never fully dark.
pub fn percent_for(fraction: f32) -> u32 {
    ((fraction * 100.).round() as u32).clamp(1, 100)
}

/// How long a value set here wins over what's read.
const HOLD: Duration = Duration::from_millis(600);

/// Brightness as shown: as last read, or as just set here while the backlight catches up.
struct Shown {
    state: Option<State>,
    /// When it was last set here: reads from before that mustn't move the slider back.
    held: Option<Instant>,
    /// The latest read while held, applied once the hold is over.
    stashed: Option<Option<State>>,
}

static SHOWN: std::sync::Mutex<Shown> = std::sync::Mutex::new(Shown { state: None, held: None, stashed: None });
static SINK: std::sync::OnceLock<Box<dyn Fn(Option<State>) + Send + Sync>> = std::sync::OnceLock::new();

fn publish(state: Option<State>) {
    if let Some(sink) = SINK.get() {
        sink(state);
    }
}

/// Calls `sink` with the brightness to show (`None` without a backlight) on every change.
pub fn watch_shown(sink: impl Fn(Option<State>) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(sink));
    crate::runtime::forward(watch(), reported);
}

fn reported(state: Option<State>) {
    let mut shown = SHOWN.lock().unwrap();
    if shown.held.is_some_and(|at| at.elapsed() < HOLD) && state.is_some() {
        shown.stashed = Some(state);
        return;
    }
    shown.stashed = None;
    if shown.state != state {
        shown.state = state.clone();
        drop(shown);
        publish(state);
    }
}

/// Shows `fraction` (0–1) right away and sets it.
pub fn set(fraction: f32) {
    let percent = percent_for(fraction);
    let at = Instant::now();
    let state = {
        let mut shown = SHOWN.lock().unwrap();
        let Some(state) = &mut shown.state else { return };
        state.current = (percent as f32 / 100. * state.max as f32).round() as u32;
        let state = state.clone();
        shown.held = Some(at);
        state
    };
    publish(Some(state));
    crate::runtime::detach(async move {
        let arg = format!("{percent}%");
        if let Err(e) = tokio::process::Command::new("brightnessctl").args(["set", &arg]).status().await {
            eprintln!("brightnessctl: {e}");
        }
        // Whatever was read meanwhile, once the hold is over.
        tokio::time::sleep(HOLD).await;
        let stashed = {
            let mut shown = SHOWN.lock().unwrap();
            if shown.held == Some(at) { shown.stashed.take() } else { None }
        };
        if let Some(state) = stashed {
            reported(state);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        assert_eq!(percent_for(0.), 1);
        assert_eq!(percent_for(0.424), 42);
        assert_eq!(percent_for(1.2), 100);
        let state = State {
            device: "x".into(),
            max: 400,
            current: 100,
        };
        assert_eq!(state.percent(), 25);
    }
}
