//! Hyprland over its IPC sockets: monitors and workspaces, kept current from the event socket.
//!
//! Own client: this Hyprland runs a Lua config, so dispatches are Lua
//! (`hl.dsp.focus({ workspace = 2 })`), which the `hyprland` crate doesn't speak.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::Result;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub monitors: Vec<Monitor>,
    pub workspaces: Vec<Workspace>,
    /// Workspaces with a window asking for attention, until they are next focused.
    pub urgent: BTreeSet<i32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitor {
    pub name: String,
    #[serde(deserialize_with = "workspace_id")]
    pub active_workspace: i32,
    pub focused: bool,
}

fn workspace_id<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<i32, D::Error> {
    // 0 is no workspace: the bar then goes by the workspaces on the monitor.
    Ok(WorkspaceRef::deserialize(d)?.id.unwrap_or(0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub id: i32,
    pub name: String,
    pub monitor: String,
    pub windows: u32,
}

/// Since Hyprland 0.57 a special workspace has no `id`, only a name.
#[derive(Deserialize)]
struct WorkspaceRef {
    id: Option<i32>,
}

/// A workspace as Hyprland lists it. The bar only shows those with an id.
#[derive(Deserialize)]
struct Listed {
    id: Option<i32>,
    name: String,
    monitor: Option<String>,
    windows: u32,
}

/// The listed workspaces the bar knows, leaving out the special ones.
fn numbered(listed: Vec<Listed>) -> Vec<Workspace> {
    (listed.into_iter())
        .filter_map(|w| Some(Workspace { id: w.id?, name: w.name, monitor: w.monitor.unwrap_or_default(), windows: w.windows }))
        .collect()
}

#[derive(Deserialize)]
struct Client {
    address: String,
    workspace: WorkspaceRef,
}

impl State {
    /// The workspace shown on `monitor`.
    pub fn shown_on(&self, monitor: &str) -> Option<i32> {
        self.monitors.iter().find(|m| m.name == monitor).map(|m| m.active_workspace)
    }

    /// The pills for `monitor`: the block of five around the shown workspace (1–5, 6–10: the
    /// desktop pins one block per output), empty ones included so there's somewhere to click,
    /// plus any other workspace on this monitor. Empty slots that live on another monitor are
    /// left out.
    pub fn slots(&self, monitor: &str) -> Vec<i32> {
        let here: Vec<i32> = (self.workspaces.iter())
            .filter(|w| w.id > 0 && w.monitor == monitor)
            .map(|w| w.id)
            .collect();
        let current = match self.shown_on(monitor) {
            Some(id) if id > 0 => id,
            _ => here.first().copied().unwrap_or(1),
        };
        let first = (current - 1) / 5 * 5 + 1;
        let block = first..first + 5;
        let elsewhere = |id: i32| self.workspaces.iter().any(|w| w.id == id && w.monitor != monitor);
        let mut ids: Vec<i32> = block.clone().filter(|&id| !elsewhere(id)).collect();
        ids.extend(here.into_iter().filter(|id| !block.contains(id)));
        ids.sort_unstable();
        ids
    }

    pub fn workspace(&self, id: i32) -> Option<&Workspace> {
        self.workspaces.iter().find(|w| w.id == id)
    }
}

/// Calls `sink` with the whole state on every change.
pub fn watch(sink: impl Fn(State) + Send + 'static) {
    super::supervise("hyprland", Duration::from_secs(2), move || run(&sink));
}

fn run(sink: &impl Fn(State)) -> Result {
    let events = UnixStream::connect(socket_dir()?.join(".socket2.sock"))?;
    // Lines arrive through a channel so a burst can be drained with a timeout.
    let (tx, lines) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(events).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut state = State::default();
    refresh(&mut state)?;
    sink(state.clone());
    loop {
        let line = lines.recv().map_err(|_| "event socket closed")?;
        let mut dirty = handle(&mut state, &line)?;
        // Events come in bursts (a workspace switch is several); refresh once per burst.
        while let Ok(line) = lines.recv_timeout(Duration::from_millis(15)) {
            dirty |= handle(&mut state, &line)?;
        }
        if dirty {
            refresh(&mut state)?;
            sink(state.clone());
        }
    }
}

/// Applies one event line; returns whether monitors or workspaces need a refresh.
fn handle(state: &mut State, line: &str) -> Result<bool> {
    let (event, data) = line.split_once(">>").unwrap_or((line, ""));
    Ok(match event {
        "urgent" => {
            let address = format!("0x{data}");
            let clients: Vec<Client> = query("j/clients")?;
            if let Some(id) = clients.iter().find(|c| c.address == address).and_then(|c| c.workspace.id) {
                state.urgent.insert(id);
            }
            true
        }
        "workspacev2" => {
            if let Some(id) = data.split(',').next().and_then(|id| id.parse().ok()) {
                state.urgent.remove(&id);
            }
            true
        }
        "workspace" | "focusedmon" | "focusedmonv2" | "createworkspace" | "createworkspacev2"
        | "destroyworkspace" | "destroyworkspacev2" | "moveworkspace" | "moveworkspacev2"
        | "renameworkspace" | "openwindow" | "closewindow" | "movewindow" | "movewindowv2"
        | "monitoradded" | "monitoraddedv2" | "monitorremoved" | "monitorremovedv2" => true,
        _ => false,
    })
}

fn refresh(state: &mut State) -> Result {
    state.monitors = query("j/monitors")?;
    state.workspaces = numbered(query("j/workspaces")?);
    Ok(())
}

/// Focuses workspace `id` (it need not exist yet), off the calling thread.
pub fn focus_workspace(id: i32) {
    dispatch(format!("hl.dsp.focus({{ workspace = {id} }})"));
}

/// Runs `command` (a shell command line) as Hyprland's child, not the shell's, so it outlives
/// the shell; on `workspace` if given ("special:x silent"). `command` must not hold `"` or `\`.
pub fn exec(command: &str, workspace: Option<String>) {
    let rules = workspace.map(|w| format!(", {{ workspace = \"{w}\" }}")).unwrap_or_default();
    // `exec_cmd` acts as it's called rather than being a dispatcher, so it's wrapped in one.
    dispatch(format!("function() hl.exec_cmd(\"{command}\"{rules}) end"));
}

/// Whether special workspace `name` is showing on any monitor. `false` if Hyprland can't say.
pub fn special_shown(name: &str) -> bool {
    let want = format!("special:{name}");
    query::<Vec<serde_json::Value>>("j/monitors")
        .is_ok_and(|monitors| monitors.iter().any(|m| m["specialWorkspace"]["name"].as_str() == Some(want.as_str())))
}

/// Shows special workspace `name` on the focused monitor, or hides it.
pub fn toggle_special(name: &str) {
    dispatch(format!("hl.dsp.workspace.toggle_special(\"{name}\")"));
}

fn dispatch(lua: String) {
    std::thread::spawn(move || match request(&format!("dispatch {lua}")) {
        Ok(reply) if reply.trim() == "ok" => {}
        Ok(reply) => eprintln!("hyprland: dispatch {lua}: {}", reply.trim()),
        Err(e) => eprintln!("hyprland: dispatch {lua}: {e}"),
    });
}

/// Pastes into the focused window, as Ctrl+V would (for the launcher's clipboard and 1Password
/// modes). Hyprland has no "paste this" request, so this sends the app's own paste shortcut:
/// Ctrl+Shift+V for terminals, Ctrl+V for everything else. Waits a moment first for focus to
/// come back from the launcher that just closed.
pub async fn paste() {
    #[derive(Deserialize)]
    struct Active {
        #[serde(default)]
        class: String,
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    let class = tokio::task::spawn_blocking(|| query::<Active>("j/activewindow").map(|a| a.class).unwrap_or_default()).await.unwrap_or_default();
    dispatch(format!("hl.dsp.send_shortcut({{ mods = '{}', key = 'V' }})", paste_mods(&class)));
}

/// The modifiers of the paste shortcut in a window of `class`.
fn paste_mods(class: &str) -> &'static str {
    const TERMINALS: &[&str] = &["ghostty", "kitty", "alacritty", "Alacritty", "foot", "wezterm", "konsole", "terminal", "Terminal"];
    if TERMINALS.iter().any(|t| class.contains(t)) { "CTRL SHIFT" } else { "CTRL" }
}

fn socket_dir() -> Result<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR unset")?;
    let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").ok_or("not running under Hyprland")?;
    Ok(PathBuf::from(runtime).join("hypr").join(instance))
}

fn request(command: &str) -> Result<String> {
    let mut socket = UnixStream::connect(socket_dir()?.join(".socket.sock"))?;
    socket.write_all(command.as_bytes())?;
    let mut reply = String::new();
    socket.read_to_string(&mut reply)?;
    Ok(reply)
}

pub(crate) fn query<T: DeserializeOwned>(command: &str) -> Result<T> {
    Ok(serde_json::from_str(&request(command)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paste_shortcut() {
        assert_eq!(paste_mods("com.mitchellh.ghostty"), "CTRL SHIFT");
        assert_eq!(paste_mods("Alacritty"), "CTRL SHIFT");
        assert_eq!(paste_mods("firefox"), "CTRL");
        assert_eq!(paste_mods(""), "CTRL");
    }

    fn ws(id: i32, monitor: &str) -> Workspace {
        Workspace { id, name: id.to_string(), monitor: monitor.into(), windows: 1 }
    }

    /// Hyprland 0.57's answers while a special workspace exists, which has no id.
    #[test]
    fn special_workspaces_have_no_id() {
        let listed = r#"[{"address": "2", "id": 2, "type": "normal", "name": "2", "monitor": "DP-1", "windows": 1},
            {"address": "special:x", "type": "special", "name": "special:x", "monitor": "DP-1", "windows": 1}]"#;
        assert_eq!(numbered(serde_json::from_str(listed).unwrap()), [Workspace { id: 2, name: "2".into(), monitor: "DP-1".into(), windows: 1 }]);
        let client: Client = serde_json::from_str(r#"{"address": "0x1", "workspace": {"type": "special", "name": "special:x"}}"#).unwrap();
        assert_eq!(client.workspace.id, None);
        let monitor = r#"{"name": "DP-1", "focused": true, "activeWorkspace": {"id": 2, "name": "2"}, "specialWorkspace": {"name": "special:x"}}"#;
        assert_eq!(serde_json::from_str::<Monitor>(monitor).unwrap().active_workspace, 2);
    }

    #[test]
    fn slots_keep_the_block_and_skip_other_monitors() {
        let state = State {
            monitors: vec![Monitor { name: "DP-1".into(), active_workspace: 7, focused: true }],
            workspaces: vec![ws(7, "DP-1"), ws(8, "DP-2"), ws(12, "DP-1")],
            urgent: BTreeSet::new(),
        };
        assert_eq!(state.slots("DP-1"), [6, 7, 9, 10, 12]);
    }
}
