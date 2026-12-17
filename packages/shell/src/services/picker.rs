//! The colour picker's state (ColorPicker.qml): hyprpicker picks (and copies the hex), this keeps
//! the history and whether the bar shows the slot. The slot appears the first time the picker is
//! used and stays until removed from its panel. Saved in the state dir.

use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Stdio;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use crate::runtime;

/// How many colours the history keeps.
const HISTORY: usize = 16;
/// Shown before anything has been picked.
const FALLBACK: &str = "#6fd3c9";

/// The picker's state, as the views show it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub slot_shown: bool,
    /// Newest first, "#rrggbb".
    pub history: Vec<String>,
    pub current: usize,
    /// `current` was picked this session (not chosen from history, nor picked before).
    pub fresh: bool,
    pub error: Option<String>,
}

impl State {
    /// The current colour, "#rrggbb".
    pub fn hex(&self) -> &str {
        self.history.get(self.current).map_or(FALLBACK, String::as_str)
    }
}

/// What's kept across restarts.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    slot_shown: bool,
    history: Vec<String>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// hyprpicker is running.
static PICKING: AtomicBool = AtomicBool::new(false);
static SINK: OnceLock<Box<dyn Fn(State) + Send + Sync>> = OnceLock::new();

/// Loads what was saved, and tells `sink` the state now and on every change.
pub fn watch(sink: impl Fn(State) + Send + Sync + 'static) {
    let saved = load();
    *STATE.lock().unwrap() = Some(State {
        slot_shown: saved.slot_shown,
        history: saved.history.into_iter().filter(|c| is_hex(c)).collect(),
        ..State::default()
    });
    let _ = SINK.set(Box::new(sink));
    change(|_| {});
}

fn change(f: impl FnOnce(&mut State)) {
    let state = {
        let mut guard = STATE.lock().unwrap();
        let Some(state) = guard.as_mut() else { return };
        f(state);
        state.clone()
    };
    if let Some(sink) = SINK.get() {
        sink(state);
    }
}

/// Runs hyprpicker, which copies the hex itself (`-a`) and prints it, or nothing when cancelled
/// with Escape.
pub fn pick() {
    change(|s| s.error = None);
    if PICKING.swap(true, Ordering::SeqCst) {
        return;
    }
    runtime::detach(async {
        let run = async {
            // With -a, hyprpicker leaves a wl-copy serving the clipboard, which inherits its
            // stderr; reading stderr would then not reach EOF until something else took the
            // clipboard. So only stdout is read.
            let mut child = tokio::process::Command::new("hyprpicker")
                .args(["-a", "-f", "hex"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let mut out = String::new();
            if let Some(mut stdout) = child.stdout.take() {
                stdout.read_to_string(&mut out).await?;
            }
            child.wait().await?;
            std::io::Result::Ok(out)
        };
        let output = run.await;
        PICKING.store(false, Ordering::SeqCst);
        change(|s| match output {
            Ok(out) => {
                if let Some(hex) = find_hex(&out) {
                    record(s, hex);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => s.error = Some("hyprpicker isn't installed".into()),
            Err(e) => s.error = Some(format!("hyprpicker: {e}")),
        });
    });
}

fn record(s: &mut State, hex: String) {
    s.history.retain(|c| *c != hex);
    s.history.insert(0, hex);
    s.history.truncate(HISTORY);
    s.current = 0;
    s.fresh = true;
    s.slot_shown = true;
    save(s);
}

pub fn select(index: usize) {
    change(|s| {
        s.current = index;
        s.fresh = false;
    });
}

/// Empties the history but for the current colour.
pub fn clear() {
    change(|s| {
        s.history = vec![s.hex().to_string()];
        s.current = 0;
        save(s);
    });
}

/// Takes the slot out of the bar, until the next pick.
pub fn remove() {
    change(|s| {
        s.slot_shown = false;
        save(s);
    });
}

fn save(s: &State) {
    let Some(path) = path() else { return };
    let saved = Saved { slot_shown: s.slot_shown, history: s.history.clone() };
    let result = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, serde_json::to_string(&saved).unwrap_or_default()));
    if let Err(e) = result {
        eprintln!("picker: saving {}: {e}", path.display());
    }
}

/// Puts `text` on the clipboard.
pub fn copy(text: String) {
    if let Err(e) = std::process::Command::new("wl-copy").args(["--", &text]).spawn() {
        eprintln!("wl-copy: {e}");
    }
}

/// `SHELL_STATE_DIR` overrides the directory, so a development copy keeps its own.
fn path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("SHELL_STATE_DIR") {
        return Some(PathBuf::from(dir).join("picker.json"));
    }
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))?;
    Some(state.join("shell/picker.json"))
}

/// Missing until the picker is first used.
fn load() -> Saved {
    path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn is_hex(c: &str) -> bool {
    c.len() == 7
        && c.starts_with('#')
        && c[1..]
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The first "#rrggbb" in hyprpicker's output, lowercased.
fn find_hex(text: &str) -> Option<String> {
    text.match_indices('#').find_map(|(i, _)| {
        let hex = text.get(i..i + 7)?.to_ascii_lowercase();
        is_hex(&hex).then_some(hex)
    })
}

/// "#rrggbb" as a colour (rune's linear `Color`).
pub fn color(hex: &str) -> rune::Color {
    rune::color::hex(hex).unwrap_or(rune::Color::BLACK)
}

/// "#rrggbb" as sRGB components, 0–1.
fn srgb(hex: &str) -> (f32, f32, f32) {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    let c = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;
    (c(16), c(8), c(0))
}

/// The colour in the formats offered for copying, as (name, value).
pub fn formats(hex: &str) -> [(&'static str, String); 4] {
    let (rn, gn, bn) = srgb(hex);
    let [r, g, b] = [rn, gn, bn].map(|x| (x * 255.).round() as u8);
    // JavaScript's Math.round, which the QML used: halves round up.
    let round = |x: f32| (x + 0.5).floor();
    let (mx, mn) = (rn.max(gn).max(bn), rn.min(gn).min(bn));
    let (l, d) = ((mx + mn) / 2., mx - mn);
    let (mut h, mut s) = (0., 0.);
    if d > 0. {
        s = d / (1. - (2. * l - 1.).abs());
        h = if mx == rn {
            ((gn - bn) / d) % 6.
        } else if mx == gn {
            (bn - rn) / d + 2.
        } else {
            (rn - gn) / d + 4.
        };
        h = round(h * 60.);
        if h < 0. {
            h += 360.;
        }
    }
    let pct = |x: f32| format!("{}%", round(x * 100.));
    [
        ("HEX", hex.to_uppercase()),
        ("RGB", format!("rgb({r}, {g}, {b})")),
        ("HSL", format!("hsl({h}, {}, {})", pct(s), pct(l))),
        ("QML", format!("Qt.rgba({rn:.3}, {gn:.3}, {bn:.3}, 1)")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_hex() {
        assert_eq!(find_hex("#FF00aa\n").as_deref(), Some("#ff00aa"));
        assert_eq!(find_hex("x # #12345g #abcdef").as_deref(), Some("#abcdef"));
        assert_eq!(find_hex(""), None);
    }

    #[test]
    fn hsl() {
        assert_eq!(formats("#ff0000")[2].1, "hsl(0, 100%, 50%)");
        assert_eq!(formats("#6fd3c9")[2].1, "hsl(174, 53%, 63%)");
        assert_eq!(formats("#808080")[2].1, "hsl(0, 0%, 50%)");
    }
}
