//! EasyEffects, through its CLI (it has no D-Bus API). Careful: with no instance running, the
//! CLI starts a whole new EasyEffects instead of failing, so every call first checks that the
//! service is active and its socket exists.
//!
//! The last state read is kept for the life of the shell, so the sound panel opens with it
//! instead of starting blank and jumping once a read comes back. Read at startup, each time the
//! panel opens, and after each change made here; each read runs on a thread of its own.

use std::process::Command;
use std::sync::Mutex;

/// What the sound panel shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Effects are bypassed (sound passes through untouched).
    pub bypass: bool,
    pub presets: Vec<String>,
    /// The output preset last loaded.
    pub preset: String,
}

/// The last state shown, and where it goes.
struct Shown {
    /// `None` while EasyEffects isn't running (or hasn't been read yet).
    state: Option<State>,
    sink: Option<Box<dyn Fn(Option<State>) + Send>>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown { state: None, sink: None });

fn show(state: Option<State>) {
    let mut shown = SHOWN.lock().unwrap();
    if shown.state != state {
        shown.state = state;
        if let Some(sink) = &shown.sink {
            sink(shown.state.clone());
        }
    }
}

/// Sends what's shown again, changed or not: the end of a start or stop, which the panel waits
/// for.
fn show_again(state: Option<State>) {
    let mut shown = SHOWN.lock().unwrap();
    shown.state = state;
    if let Some(sink) = &shown.sink {
        sink(shown.state.clone());
    }
}

/// Whether EasyEffects runs as a user service here, which the panel can start and stop.
pub fn installed() -> bool {
    static INSTALLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *INSTALLED.get_or_init(|| {
        Command::new("systemctl")
            .args(["--user", "cat", "easyeffects.service"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    })
}

/// Starts the service, then waits (up to 10 s) for EasyEffects to answer on its socket.
pub fn start() {
    std::thread::spawn(|| {
        let _ = Command::new("systemctl").args(["--user", "start", "easyeffects.service"]).status();
        for _ in 0..20 {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if let Some(state) = read() {
                return show_again(Some(state));
            }
        }
        eprintln!("easyeffects: started, but it didn't answer within 10 s");
        show_again(read());
    });
}

/// Stops the service, and EasyEffects with it.
pub fn stop() {
    std::thread::spawn(|| {
        let _ = Command::new("systemctl").args(["--user", "stop", "easyeffects.service"]).status();
        show_again(None);
    });
}

/// Starts reading; `sink` gets each state that differs from the last.
pub fn watch(sink: impl Fn(Option<State>) + Send + 'static) {
    SHOWN.lock().unwrap().sink = Some(Box::new(sink));
    refresh();
}

/// Reads the state again; what's shown meanwhile is the last one.
pub fn refresh() {
    std::thread::spawn(|| show(read()));
}

/// Bypasses effects (or stops bypassing): shown right away, then confirmed by a read.
pub fn set_bypass(bypass: bool) {
    edit(|s| s.bypass = bypass);
    // -b: 1 enables bypass, 2 disables it.
    std::thread::spawn(move || {
        cli(&["-b", if bypass { "1" } else { "2" }]);
        show(read());
    });
}

pub fn load(preset: String) {
    edit(|s| s.preset.clone_from(&preset));
    std::thread::spawn(move || {
        cli(&["-l", &preset]);
        show(read());
    });
}

fn edit(change: impl FnOnce(&mut State)) {
    let state = SHOWN.lock().unwrap().state.clone();
    if let Some(mut state) = state {
        change(&mut state);
        show(Some(state));
    }
}

/// Runs the CLI against the running instance only; `None` when it isn't running.
fn cli(args: &[&str]) -> Option<String> {
    let guarded = r#"systemctl --user is-active --quiet easyeffects.service && [ -S "$XDG_RUNTIME_DIR/EasyEffectsServer" ] && exec easyeffects "$@""#;
    let output = Command::new("sh").args(["-c", guarded, "sh"]).args(args).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn read() -> Option<State> {
    let bypass = cli(&["-b", "3"])?;
    let presets = cli(&["-p"]);
    let last = cli(&["-s"]);
    Some(State { bypass: bypass.trim() == "1", presets: presets.as_deref().map(parse_presets).unwrap_or_default(), preset: last.as_deref().map(parse_preset).unwrap_or_default() })
}

/// "Output presets:\n1\tName\n...\n\nInput presets..." → the output presets' names.
fn parse_presets(text: &str) -> Vec<String> {
    text.split("Output presets:")
        .nth(1)
        .and_then(|p| p.split("\n\n").next())
        .map(|p| {
            p.lines()
                .map(|l| l.trim().split_once('\t').map_or(l.trim(), |(_, name)| name).trim())
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The `output:` line of `easyeffects -s`.
fn parse_preset(text: &str) -> String {
    text.lines().find_map(|l| l.trim().strip_prefix("output:")).map(|s| s.trim().to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_output() {
        let presets = "Output presets:\n1\tLoudness\n2\tFlat\n\nInput presets:\n1\tVoice\n";
        assert_eq!(parse_presets(presets), ["Loudness", "Flat"]);
        assert_eq!(parse_preset("input: Voice\noutput: Loudness\n"), "Loudness");
    }
}
