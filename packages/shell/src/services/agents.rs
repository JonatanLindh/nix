//! Claude Code, seen from the shell: the sessions running in terminals (reported by Claude
//! Code's hooks), and background tasks the shell starts itself, which live in herdr.
//!
//! **Sessions.** `~/.claude/hooks/shell-agent-state.sh` passes each hook's JSON on as
//! `shell msg agent <json> <pid> [<task>] [<herdr pane>]` (the pid of the hook's parent, Claude
//! Code or the shell it ran the hook in). A session is working from a prompt until it stops,
//! needs you while a permission prompt (or question) waits, and is idle in between. Its
//! terminal window is the one that was focused when you sent it a prompt, if that window
//! belongs to one of Claude Code's ancestors; failing that, the one window of its terminal. A
//! session in a herdr pane is shown through herdr instead. Sessions whose Claude Code process
//! has gone are dropped.
//!
//! **Tasks.** A prompt sent from the launcher (`@`) or `shell msg task` to a repo (a jj repo
//! listed in `$XDG_CONFIG_HOME/shell/agents.json`, ~/nix by default) gets a jj workspace of its
//! own and a herdr workspace in it, where Claude Code runs interactively (auto mode) with that
//! prompt. Nobody needs to watch it: its hooks (`SHELL_AGENT_TASK` in its environment) and
//! herdr's view of the agent tell the shell how it goes. When it needs you (a question, a
//! permission prompt, or a final `NEEDS INPUT:` line) you're notified, and Answer brings herdr
//! up on it; when it's done its change can be applied (put before your working copy, as a
//! change of its own) or thrown away. Its herdr workspace outlives the shell and any window;
//! tasks are kept under `$XDG_STATE_HOME/shell/agents/<id>/`.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// How often tasks are checked with herdr, and sessions for a Claude Code that's gone.
const TICK: Duration = Duration::from_secs(2);
/// A session that worked at least this long says so when it finishes out of sight.
const WORTH_TELLING: Duration = Duration::from_secs(20);
/// The title of the terminal window the shell opens herdr in.
const HERDR_WINDOW: &str = "herdr";

// ---- Sessions

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Working,
    /// A permission prompt or a question waits for you.
    NeedsYou,
    Idle,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub id: String,
    pub cwd: String,
    pub state: SessionState,
    /// Since the state last changed.
    pub since: DateTime<Utc>,
    /// The last prompt's first line.
    pub prompt: Option<String>,
    /// What it needs you for ("Claude needs your permission to use Bash").
    pub note: Option<String>,
    /// Its terminal window (Hyprland address).
    pub window: Option<String>,
    /// Its herdr pane, when it runs in herdr.
    pub herdr: Option<String>,
    /// Claude Code's process.
    pid: Option<u32>,
    /// It and its ancestors.
    lineage: Vec<u32>,
}

impl Session {
    /// The directory's name ("shell").
    pub fn project(&self) -> String {
        Path::new(&self.cwd).file_name().map_or_else(|| self.cwd.clone(), |n| n.to_string_lossy().into_owned())
    }

    /// There's somewhere to show it.
    pub fn focusable(&self) -> bool {
        self.window.is_some() || self.herdr.is_some()
    }
}

// ---- Tasks

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskState {
    Starting,
    Running,
    /// It asked something, or waits on a permission prompt.
    NeedsYou,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub prompt: String,
    pub repo: String,
    pub repo_path: String,
    pub state: TaskState,
    pub started: DateTime<Utc>,
    #[serde(default)]
    pub finished: Option<DateTime<Utc>>,
    /// The workspace's working-copy change.
    #[serde(default)]
    pub change: Option<String>,
    /// Claude Code's session, to start it again where it was.
    #[serde(default)]
    pub session: Option<String>,
    /// Its herdr workspace.
    #[serde(default)]
    pub herdr: Option<String>,
    /// Tool calls so far.
    #[serde(default)]
    pub steps: usize,
    /// What it's doing now ("Edit: foo.nix").
    #[serde(default)]
    pub doing: Option<String>,
    /// What it said last.
    #[serde(default)]
    pub summary: Option<String>,
    /// What it needs from you.
    #[serde(default)]
    pub question: Option<String>,
    /// "3 files changed, 40 insertions(+), 2 deletions(-)" once it has stopped; empty when it
    /// changed nothing.
    #[serde(default)]
    pub diffstat: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Task {
    /// The prompt's first line.
    pub fn title(&self) -> String {
        let line = self.prompt.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        truncate(line, 90)
    }

    pub fn running(&self) -> bool {
        matches!(self.state, TaskState::Starting | TaskState::Running)
    }

    /// It has stopped, with a change to apply.
    pub fn applicable(&self) -> bool {
        !self.running() && self.change.is_some() && self.diffstat.as_deref().is_some_and(|d| !d.is_empty())
    }

    fn dir(&self) -> PathBuf {
        tasks_dir().join(&self.id)
    }

    pub fn workspace(&self) -> PathBuf {
        self.dir().join("ws")
    }

    fn workspace_name(&self) -> String {
        format!("shell-agent-{}", self.id)
    }

    /// Its agent's name in herdr.
    fn agent(&self) -> String {
        format!("task-{}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Agents {
    /// Oldest first.
    pub sessions: Vec<Session>,
    /// Newest first.
    pub tasks: Vec<Task>,
}

impl Agents {
    pub fn working(&self) -> usize {
        self.sessions.iter().filter(|s| s.state == SessionState::Working).count() + self.tasks.iter().filter(|t| t.running()).count()
    }

    /// Sessions and tasks waiting for you.
    pub fn needs_you(&self) -> usize {
        self.sessions.iter().filter(|s| s.state == SessionState::NeedsYou).count() + self.tasks.iter().filter(|t| t.state == TaskState::NeedsYou).count()
    }

    /// Tasks that stopped and wait for a look.
    pub fn to_review(&self) -> usize {
        self.tasks.iter().filter(|t| matches!(t.state, TaskState::Done | TaskState::Failed)).count()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && self.tasks.is_empty()
    }
}

// ---- Repos

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Repo {
    pub name: String,
    pub path: String,
}

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    repos: Vec<Repo>,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home().join(rest),
        None if path == "~" => home(),
        None => PathBuf::from(path),
    }
}

/// The repos tasks can run in (`agents.json`'s `repos`, else ~/nix).
pub fn repos() -> &'static [Repo] {
    static REPOS: LazyLock<Vec<Repo>> = LazyLock::new(|| {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".config"));
        let path = std::env::var_os("SHELL_AGENTS").map(PathBuf::from).unwrap_or_else(|| config.join("shell/agents.json"));
        let listed = std::fs::read_to_string(&path).ok().and_then(|json| match serde_json::from_str::<Config>(&json) {
            Ok(c) => Some(c.repos),
            Err(e) => {
                eprintln!("agents: {}: {e}", path.display());
                None
            }
        });
        listed.filter(|r| !r.is_empty()).unwrap_or_else(|| vec![Repo { name: "nix".into(), path: "~/nix".into() }])
    });
    &REPOS
}

fn tasks_dir() -> PathBuf {
    let state = match std::env::var_os("SHELL_STATE_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/state")).join("shell"),
    };
    state.join("agents")
}

// ---- The state and its sink

static STATE: Mutex<Option<Agents>> = Mutex::new(None);
static SINK: OnceLock<Box<dyn Fn(Agents) + Send + Sync>> = OnceLock::new();

/// Loads the tasks, and from then on hands every change to `sink`.
pub fn start(sink: impl Fn(Agents) + Send + Sync + 'static) {
    if SINK.set(Box::new(sink)).is_err() {
        return;
    }
    let tasks = load_tasks();
    change(|a| a.tasks = tasks);
    crate::runtime::detach(async {
        loop {
            tokio::time::sleep(TICK).await;
            tick().await;
        }
    });
}

pub fn agents() -> Agents {
    STATE.lock().unwrap().clone().unwrap_or_default()
}

fn change(f: impl FnOnce(&mut Agents)) {
    let now = {
        let mut guard = STATE.lock().unwrap();
        let agents = guard.get_or_insert_with(Agents::default);
        let before = agents.clone();
        f(agents);
        if *agents == before {
            return;
        }
        agents.clone()
    };
    if let Some(sink) = SINK.get() {
        sink(now);
    }
}

/// Changes task `id` and saves it; its state before and after.
fn change_task(id: &str, f: impl FnOnce(&mut Task)) -> Option<(TaskState, TaskState)> {
    let mut saved = None;
    let mut states = None;
    change(|a| {
        if let Some(t) = a.tasks.iter_mut().find(|t| t.id == id) {
            let before = t.state;
            f(t);
            states = Some((before, t.state));
            saved = Some(t.clone());
        }
    });
    if let Some(task) = saved {
        save(&task);
    }
    states
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max - 1).collect();
    out.push('…');
    out
}

async fn notify(title: String, body: String, actions: &[(&str, &str)]) -> Option<String> {
    let mut args = vec!["-a".to_string(), "Claude".to_string(), "-i".to_string(), "utilities-terminal".to_string()];
    for (key, label) in actions {
        args.push("-A".into());
        args.push(format!("{key}={label}"));
    }
    if !actions.is_empty() {
        args.push("--wait".into());
    }
    args.push(title);
    args.push(body);
    let out = tokio::process::Command::new("notify-send").args(&args).output().await.ok()?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!picked.is_empty()).then_some(picked)
}

// ---- Processes and windows

fn parent(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // "pid (comm) state ppid ...": comm may hold spaces and parentheses.
    let rest = &stat[stat.rfind(')')? + 2..];
    rest.split(' ').nth(1)?.parse().ok()
}

fn comm(pid: u32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim().to_string()
}

/// `pid` and its ancestors, nearest first.
fn lineage(pid: u32) -> Vec<u32> {
    let mut out = vec![pid];
    let mut at = pid;
    while out.len() < 16 {
        match parent(at) {
            Some(p) if p > 1 && !out.contains(&p) => {
                out.push(p);
                at = p;
            }
            _ => break,
        }
    }
    out
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[derive(Deserialize)]
struct Client {
    address: String,
    pid: i64,
    #[serde(default)]
    title: String,
    #[serde(default)]
    focus_history_id: i64,
}

fn hyprctl_json<T: serde::de::DeserializeOwned>(what: &str) -> Option<T> {
    let out = std::process::Command::new("hyprctl").args([what, "-j"]).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// The focused window, if it belongs to `lineage`.
fn focused_window_of(lineage: &[u32]) -> Option<String> {
    let active: Client = hyprctl_json("activewindow")?;
    lineage.contains(&(active.pid as u32)).then_some(active.address)
}

/// The window of `lineage`'s terminal (the one used last, if it has several).
fn window_of(lineage: &[u32]) -> Option<String> {
    let clients: Vec<Client> = hyprctl_json("clients")?;
    let mut mine: Vec<Client> = clients.into_iter().filter(|c| c.pid > 0 && lineage.contains(&(c.pid as u32))).collect();
    mine.sort_by_key(|c| c.focus_history_id);
    mine.into_iter().next().map(|c| c.address)
}

fn window_exists(address: &str) -> bool {
    hyprctl_json::<Vec<Client>>("clients").is_some_and(|clients| clients.iter().any(|c| c.address == address))
}

fn focused_address() -> Option<String> {
    hyprctl_json::<Client>("activewindow").map(|c| c.address)
}

/// The window the shell opened herdr in.
fn herdr_window() -> Option<String> {
    let clients: Vec<Client> = hyprctl_json("clients")?;
    let mut herdr: Vec<Client> = clients.into_iter().filter(|c| c.title == HERDR_WINDOW).collect();
    herdr.sort_by_key(|c| c.focus_history_id);
    herdr.into_iter().next().map(|c| c.address)
}

/// herdr's window is in front (where tasks show without being told).
fn herdr_in_front() -> bool {
    hyprctl_json::<Client>("activewindow").is_some_and(|c| c.title == HERDR_WINDOW)
}

/// Brings `address` forward (its workspace too).
pub fn focus(address: &str) {
    let lua = format!("hl.dsp.focus({{ window = \"address:{address}\" }})");
    if let Err(e) = std::process::Command::new("hyprctl").args(["dispatch", &lua]).output() {
        eprintln!("agents: focus: {e}");
    }
}

/// Focuses the session: its terminal, or its pane in herdr.
pub fn focus_session(id: &str) {
    let Some(s) = agents().sessions.into_iter().find(|s| s.id == id) else { return };
    std::thread::spawn(move || match (s.herdr, s.window) {
        (Some(pane), _) => show_herdr(None, Some(&pane)),
        (None, Some(window)) => focus(&window),
        (None, None) => {}
    });
}

// ---- herdr

/// Runs `herdr <args>` and reads its JSON answer: the `result`, or its error.
async fn herdr(args: &[&str]) -> anyhow::Result<Value> {
    let out = tokio::process::Command::new("herdr")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("herdr: {e}"))?;
    // Answers on stdout, errors (also JSON) on stderr.
    let reply: Value = serde_json::from_slice(&out.stdout).or_else(|_| serde_json::from_slice(&out.stderr)).map_err(|_| {
        let err = String::from_utf8_lossy(&out.stderr);
        anyhow::anyhow!("herdr {}: {}", args.first().unwrap_or(&""), err.lines().last().unwrap_or("no answer").trim())
    })?;
    if let Some(error) = reply.get("error") {
        let code = error.get("code").and_then(Value::as_str).unwrap_or("error");
        let message = error.get("message").and_then(Value::as_str).unwrap_or("");
        anyhow::bail!("herdr: {code}: {message}");
    }
    Ok(reply.get("result").cloned().unwrap_or(Value::Null))
}

/// `herdr agent read`: what's on the agent's screen.
async fn screen(agent: &str) -> String {
    match tokio::process::Command::new("herdr").args(["agent", "read", agent]).output().await {
        Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
        Err(_) => String::new(),
    }
}

/// The agent's state ("idle", "working", "blocked", "done", "unknown"), or `None` when herdr has
/// no such agent (it exited, or herdr restarted).
async fn agent_status(agent: &str) -> Option<String> {
    let got = herdr(&["agent", "get", agent]).await.ok()?;
    let agent = got.get("agent").unwrap_or(&got);
    agent.get("agent_status").and_then(Value::as_str).map(str::to_string)
}

/// Starts herdr's server unless it runs (its user service, else a transient one).
async fn ensure_herdr() -> anyhow::Result<()> {
    if herdr(&["workspace", "list"]).await.is_ok() {
        return Ok(());
    }
    let started = tokio::process::Command::new("systemctl").args(["--user", "start", "herdr.service"]).status().await.is_ok_and(|s| s.success());
    if !started {
        let herdr = which("herdr").ok_or_else(|| anyhow::anyhow!("herdr isn't installed"))?;
        let _ = tokio::process::Command::new("systemd-run")
            .args(["--user", "--collect", "--quiet", "--unit", "herdr"])
            .arg(herdr)
            .arg("server")
            .status()
            .await;
    }
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if herdr(&["workspace", "list"]).await.is_ok() {
            return Ok(());
        }
    }
    anyhow::bail!("herdr's server didn't start")
}

/// Brings herdr forward on `workspace` and/or `target` (an agent or pane): its window, or a new
/// one attached to it. Blocking; call it off the UI thread.
fn show_herdr(workspace: Option<&str>, target: Option<&str>) {
    let run = |args: &[&str]| {
        let _ = std::process::Command::new("herdr").args(args).stdin(std::process::Stdio::null()).output();
    };
    if let Some(w) = workspace {
        run(&["workspace", "focus", w]);
    }
    if let Some(t) = target {
        run(&["agent", "focus", t]);
    }
    match herdr_window() {
        Some(window) => focus(&window),
        None => crate::ui::launch(&["uwsm-app", "--", "ghostty", &format!("--title={HERDR_WINDOW}"), "-e", "herdr"]),
    }
}

/// Waits for Claude Code in `agent` to take a prompt, getting it past what it shows first: the
/// trust question for a folder it hasn't seen (the task's workspace, which the shell made in a
/// repo you listed) and one-off notices.
async fn ready(agent: &str) -> anyhow::Result<()> {
    for _ in 0..45 {
        let shown = screen(agent).await;
        let tail: String = shown.lines().rev().take(30).collect::<Vec<_>>().join("\n");
        if tail.contains("Yes, I trust this folder") {
            herdr(&["agent", "send-keys", agent, "down", "enter"]).await?;
        } else if tail.contains("Esc to close") || tail.contains("Esc to dismiss") || tail.contains("Esc to skip") {
            herdr(&["agent", "send-keys", agent, "esc"]).await?;
        } else if agent_status(agent).await.as_deref() == Some("idle") {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    anyhow::bail!("Claude Code didn't get ready in herdr")
}

const SYSTEM: &str = "You are running as a background task the user started from their desktop shell. You run in a herdr pane that \
nobody watches while you work, so work on your own: make reasonable choices yourself and say what you chose. Only when \
you can't go on without the user (a decision only they can make, something you need that isn't there, or an action you \
need that was refused) ask them, with your question tool or by ending your turn with a line starting `NEEDS INPUT:` \
followed by what you need. They're notified, and answer here.\n\
You work in a jj workspace of the user's repo REPO, at WS, on a working-copy change of your own; the user's own working \
copy is untouched. The workspace has no .git directory: use jj for version control (not git). Keep the change focused on \
the request.\n\
When you're done: describe the change with `jj describe -m \"...\"` in the style of the repo's history (see `jj log`), and \
end with a short summary of what you changed and how you checked it. Don't push, don't create bookmarks, and don't run \
anything that needs sudo or changes the running system (no `just switch`, no `nixos-rebuild switch`).";

/// Starts Claude Code in `pane` as the task's agent (continuing its session, if it has one).
async fn start_agent(task: &Task, pane: &str) -> anyhow::Result<()> {
    let agent = task.agent();
    let mut args = vec!["agent", "start", &agent, "--kind", "claude", "--pane", pane, "--timeout", "60000", "--", "--permission-mode", "auto"];
    if let Some(session) = &task.session {
        args.extend(["--resume", session]);
    }
    if let Err(e) = herdr(&args).await {
        // Blocked on its first screen: `ready` deals with that.
        if !e.to_string().contains("agent_not_ready") {
            return Err(e);
        }
    }
    ready(&agent).await
}

/// A herdr workspace for the task, in its jj workspace, with its id in the environment.
async fn herdr_workspace(task: &Task) -> anyhow::Result<(String, String)> {
    let label = format!("{} · {}", task.repo, truncate(&task.title(), 40));
    let ws = task.workspace().to_string_lossy().into_owned();
    let env = format!("SHELL_AGENT_TASK={}", task.id);
    let mut args = vec!["workspace", "create", "--cwd", &ws, "--label", &label, "--env", &env, "--no-focus"];
    // A shell on its own socket (a test copy) hears its tasks' hooks.
    let socket = std::env::var("SHELL_SOCKET").map(|s| format!("SHELL_SOCKET={s}"));
    if let Ok(socket) = &socket {
        args.extend(["--env", socket]);
    }
    let made = herdr(&args).await?;
    let workspace = made.pointer("/workspace/workspace_id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("herdr made no workspace"))?;
    let pane = made.pointer("/root_pane/pane_id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("herdr made no pane"))?;
    Ok((workspace.to_string(), pane.to_string()))
}

/// The task's agent running in herdr, starting it again where it was if it isn't (it exited,
/// or herdr restarted): in its workspace's first pane, or in a new workspace.
async fn revive(id: &str) -> anyhow::Result<()> {
    let Some(task) = find_task(id) else { return Ok(()) };
    if agent_status(&task.agent()).await.is_some() {
        return Ok(());
    }
    ensure_herdr().await?;
    let pane = match &task.herdr {
        Some(w) => herdr(&["pane", "list", "--workspace", w])
            .await
            .ok()
            .and_then(|r| r.get("panes").and_then(Value::as_array).and_then(|p| p.first()).and_then(|p| p.get("pane_id")).and_then(Value::as_str).map(str::to_string)),
        None => None,
    };
    let pane = match pane {
        Some(pane) => pane,
        None => {
            let (workspace, pane) = herdr_workspace(&task).await?;
            change_task(id, |t| t.herdr = Some(workspace.clone()));
            pane
        }
    };
    start_agent(&task, &pane).await
}

// ---- Hooks

/// A Claude Code hook's input (`json`), sent from the hook script with its parent's pid, the task
/// it belongs to (`SHELL_AGENT_TASK`), and its herdr pane (`HERDR_PANE_ID`).
pub fn hook(json: &str, pid: Option<u32>, task: Option<&str>, herdr_pane: Option<&str>) {
    let Ok(input) = serde_json::from_str::<Value>(json) else {
        return eprintln!("agents: a hook sent something that isn't JSON");
    };
    let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    // Subagents report through their session; their own events would only flicker it.
    if input.get("agent_id").is_some_and(|v| !v.is_null()) {
        return;
    }
    let (id, event) = (text("session_id"), text("hook_event_name"));
    if let Some(task) = task.filter(|t| !t.is_empty()) {
        return task_hook(task, &input, &event);
    }
    if id.is_empty() {
        return;
    }
    if event == "SessionEnd" {
        return change(|a| a.sessions.retain(|s| s.id != id));
    }
    let herdr_pane = herdr_pane.filter(|p| !p.is_empty()).map(str::to_string);
    let lineage = pid.map(lineage).unwrap_or_default();
    let claude = lineage.iter().copied().find(|p| comm(*p).contains("claude"));
    // Asked of Hyprland off the lock: the window focused now, if it's this session's. A session
    // in herdr has none of its own (herdr's server runs it).
    let focused = (event == "UserPromptSubmit" && herdr_pane.is_none()).then(|| focused_window_of(&lineage)).flatten();
    let fallback = if herdr_pane.is_none() { window_of(&lineage) } else { None };
    let now = Utc::now();

    let mut tell: Option<(String, String, Session)> = None;
    change(|a| {
        let i = match a.sessions.iter().position(|s| s.id == id) {
            Some(i) => i,
            None => {
                a.sessions.push(Session {
                    id: id.clone(),
                    cwd: text("cwd"),
                    state: SessionState::Idle,
                    since: now,
                    prompt: None,
                    note: None,
                    window: None,
                    herdr: None,
                    pid: None,
                    lineage: Vec::new(),
                });
                a.sessions.len() - 1
            }
        };
        let s = &mut a.sessions[i];
        if !lineage.is_empty() {
            s.lineage = lineage.clone();
        }
        if claude.is_some() {
            s.pid = claude;
        }
        if herdr_pane.is_some() {
            s.herdr = herdr_pane.clone();
        }
        let cwd = text("cwd");
        if !cwd.is_empty() {
            s.cwd = cwd;
        }
        if let Some(w) = focused {
            s.window = Some(w);
        } else if s.window.is_none() {
            s.window = fallback.clone();
        }
        let set = |s: &mut Session, state: SessionState| {
            if s.state != state {
                s.state = state;
                s.since = now;
            }
        };
        match event.as_str() {
            "UserPromptSubmit" => {
                let prompt = text("prompt");
                let line = prompt.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
                if !line.is_empty() {
                    s.prompt = Some(truncate(line, 120));
                }
                s.note = None;
                set(s, SessionState::Working);
            }
            // Its question tool: waiting for an answer, which the call holds.
            "PreToolUse" if text("tool_name") == "AskUserQuestion" => {
                let question = ask_text(input.get("tool_input")).unwrap_or_else(|| "It has a question for you".into());
                s.note = Some(question.clone());
                set(s, SessionState::NeedsYou);
                tell = Some((format!("Claude asks · {}", s.project()), question, s.clone()));
            }
            "PreToolUse" | "PostToolUse" | "SubagentStop" | "PreCompact" => {
                s.note = None;
                set(s, SessionState::Working);
            }
            "Notification" => {
                let message = text("message");
                // Sent a while after it stops when nothing's typed: it's idle, not stuck. A
                // question it asked already says more.
                let idle = text("notification_type") == "idle_prompt" || message.contains("waiting for your input");
                if !(idle && s.state == SessionState::Idle) && s.state != SessionState::NeedsYou {
                    s.note = Some(message.clone());
                    set(s, SessionState::NeedsYou);
                    tell = Some((format!("Claude needs you · {}", s.project()), message, s.clone()));
                }
            }
            "Stop" => {
                let worked = (now - s.since).to_std().unwrap_or_default();
                let was_working = s.state == SessionState::Working;
                s.note = None;
                set(s, SessionState::Idle);
                if was_working && worked >= WORTH_TELLING {
                    let body = s.prompt.clone().unwrap_or_else(|| "Finished".into());
                    tell = Some((format!("Claude finished · {}", s.project()), body, s.clone()));
                }
            }
            _ => {}
        }
    });

    // Only when it isn't in front: there you see it anyway.
    if let Some((title, body, session)) = tell.filter(|_| !cfg!(test)) {
        crate::runtime::detach(async move {
            let in_front = match &session.herdr {
                Some(_) => herdr_in_front(),
                None => session.window.is_some() && session.window == focused_address(),
            };
            if in_front {
                return;
            }
            let actions: &[(&str, &str)] = if session.focusable() { &[("default", "Show")] } else { &[] };
            if notify(title, body, actions).await.is_some() {
                focus_session(&session.id);
            }
        });
    }
}

/// A hook from a task's Claude Code: the task follows its session.
fn task_hook(id: &str, input: &Value, event: &str) {
    let text = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let session = text("session_id");
    let mut asked = None;
    let mut stopped = false;
    let states = change_task(id, |t| {
        if !session.is_empty() {
            t.session = Some(session.clone());
        }
        match event {
            "UserPromptSubmit" => {
                t.state = TaskState::Running;
                t.question = None;
                t.error = None;
                t.doing = Some("Thinking".into());
            }
            // Its question tool: what it asks is in the call.
            "PreToolUse" if text("tool_name") == "AskUserQuestion" => {
                let question = ask_text(input.get("tool_input")).unwrap_or_else(|| "It has a question for you".into());
                t.state = TaskState::NeedsYou;
                t.question = Some(question.clone());
                asked = Some(question);
            }
            "PreToolUse" | "PostToolUse" => {
                t.state = TaskState::Running;
                t.question = None;
                if event == "PostToolUse" {
                    t.steps += 1;
                    let tool = json!({"name": input.get("tool_name"), "input": input.get("tool_input")});
                    t.doing = Some(describe_tool(&tool));
                }
            }
            "Notification" => {
                let message = text("message");
                let idle = text("notification_type") == "idle_prompt" || message.contains("waiting for your input");
                // A question it asked already says more than "needs your permission".
                if !idle && t.state != TaskState::NeedsYou {
                    t.state = TaskState::NeedsYou;
                    t.question = Some(message.clone());
                    asked = Some(message);
                }
            }
            "Stop" | "SessionEnd" => stopped = t.state == TaskState::Running || event == "SessionEnd",
            _ => {}
        }
    });
    if let Some((before, TaskState::NeedsYou)) = states
        && before != TaskState::NeedsYou
        && let Some(question) = asked
    {
        tell(id, question);
    }
    if stopped {
        let id = id.to_string();
        let transcript = text("transcript_path");
        let said = text("last_assistant_message");
        crate::runtime::detach(async move {
            if said.trim().is_empty() {
                // The last message reaches the transcript a moment after the hook.
                tokio::time::sleep(Duration::from_millis(1500)).await;
                settle(&id, Some(transcript), None).await;
            } else {
                settle(&id, None, Some(said)).await;
            }
        });
    }
}

/// The questions in a call to the question tool, one per line.
fn ask_text(input: Option<&Value>) -> Option<String> {
    let questions = input?.get("questions")?.as_array()?;
    let lines: Vec<&str> = questions.iter().filter_map(|q| q.get("question").and_then(Value::as_str)).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// After a turn: what the task's change is now, what it said last, and whether that was a
/// question (`NEEDS INPUT:`). Tells you either way.
async fn settle(id: &str, transcript: Option<String>, said: Option<String>) {
    let Some(task) = find_task(id) else { return };
    let diffstat = diffstat(&task.workspace()).await;
    let said = said.or_else(|| transcript.filter(|t| !t.is_empty()).and_then(|t| last_text(Path::new(&t))));
    let (summary, question) = match &said {
        Some(said) => split_question(said),
        None => (String::new(), None),
    };
    let states = change_task(id, |t| {
        t.diffstat = Some(diffstat.clone());
        t.doing = None;
        if said.is_some() {
            t.summary = Some(summary.clone()).filter(|s| !s.is_empty()).or(t.summary.take());
        }
        if let Some(q) = &question {
            t.state = TaskState::NeedsYou;
            t.question = Some(q.clone());
        } else if t.running() || said.is_some() {
            t.state = TaskState::Done;
            t.question = None;
            t.finished = Some(Utc::now());
        }
    });
    match (states, question) {
        (Some((before, TaskState::NeedsYou)), Some(q)) if before != TaskState::NeedsYou => tell(id, q),
        (Some((before, TaskState::Done)), _) if before != TaskState::Done => tell(id, String::new()),
        _ => {}
    }
}

/// Notifies about task `id` (a question, or that it's done), unless herdr is in front. Its
/// action brings the task up in herdr.
fn tell(id: &str, question: String) {
    if cfg!(test) {
        return;
    }
    let Some(task) = find_task(id) else { return };
    let id = id.to_string();
    crate::runtime::detach(async move {
        if herdr_in_front() {
            return;
        }
        let (title, body, action) = match task.state {
            TaskState::NeedsYou => (format!("Task needs you · {}", task.repo), format!("{}\n{question}", task.title()), "Answer"),
            _ => {
                let stat = task.diffstat.clone().filter(|d| !d.is_empty()).unwrap_or_else(|| "No changes".into());
                (format!("Task done · {}", task.repo), format!("{}\n{stat}", task.title()), "Show")
            }
        };
        if notify(title, body, &[("default", action)]).await.is_some() {
            if task.state == TaskState::NeedsYou {
                open(&id);
            } else {
                crate::commands::open_agents();
            }
        }
    });
}

/// The last thing the assistant said in a transcript (Claude Code's session JSONL).
fn last_text(transcript: &Path) -> Option<String> {
    let mut file = std::fs::File::open(transcript).ok()?;
    // The end is enough: the last message is there.
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(512 * 1024))).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let tail = String::from_utf8_lossy(&buf);
    tail.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find_map(|v| {
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            return None;
        }
        let parts = v.pointer("/message/content")?.as_array()?;
        let text: Vec<&str> = parts.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("text")).filter_map(|p| p.get("text").and_then(Value::as_str)).collect();
        (!text.is_empty()).then(|| text.join("\n").trim().to_string()).filter(|t| !t.is_empty())
    })
}

/// A final message's text before its `NEEDS INPUT:` line, and what that line asks.
fn split_question(message: &str) -> (String, Option<String>) {
    let marker = message.lines().position(|l| l.trim_start().trim_start_matches(['*', '_']).to_ascii_uppercase().starts_with("NEEDS INPUT:"));
    match marker {
        None => (message.trim().to_string(), None),
        Some(i) => {
            let lines: Vec<&str> = message.lines().collect();
            let before = lines[..i].join("\n").trim().to_string();
            let first = lines[i].trim_start().trim_start_matches(['*', '_']);
            let first = &first[first.to_ascii_uppercase().find("NEEDS INPUT:").map_or(0, |p| p + "NEEDS INPUT:".len())..];
            let rest = lines[i + 1..].join("\n");
            let question = format!("{}\n{rest}", first.trim_start_matches(['*', '_']).trim()).trim().to_string();
            (before, Some(question).filter(|q| !q.is_empty()))
        }
    }
}

/// "Edit: foo.nix", "Bash: Build it", ...
fn describe_tool(part: &Value) -> String {
    let name = part.get("name").and_then(Value::as_str).unwrap_or("Tool");
    let input = part.get("input").cloned().unwrap_or(Value::Null);
    let field = |k: &str| input.get(k).and_then(Value::as_str).map(str::to_string);
    let detail = match name {
        "Bash" => field("description").or_else(|| field("command")),
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => field("file_path").map(|p| {
            let p = PathBuf::from(p);
            p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
        }),
        "Grep" | "Glob" => field("pattern"),
        "WebFetch" => field("url"),
        "WebSearch" => field("query"),
        "Task" | "Agent" => field("description"),
        _ => None,
    };
    let line = match detail {
        Some(d) => format!("{name}: {}", d.lines().next().unwrap_or("")),
        None => name.to_string(),
    };
    truncate(&line, 100)
}

// ---- Tasks: starting

fn new_id() -> String {
    let now = Utc::now();
    format!("{}-{:04x}", now.format("%Y%m%d-%H%M%S"), (now.timestamp_subsec_nanos() >> 8) & 0xffff)
}

/// Runs `argv` in `dir`, its stdout on success, the end of its stderr on failure.
async fn run(dir: &Path, argv: &[&str]) -> anyhow::Result<String> {
    let [program, args @ ..] = argv else { anyhow::bail!("nothing to run") };
    let out = tokio::process::Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("{program}: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        anyhow::bail!("{program} {}: {}", args.first().unwrap_or(&""), if line.is_empty() { out.status.to_string() } else { line });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

async fn diffstat(ws: &Path) -> String {
    match run(ws, &["jj", "diff", "--stat", "-r", "@"]).await {
        Ok(stat) => stat.lines().last().filter(|l| l.contains("changed")).unwrap_or("").to_string(),
        Err(_) => String::new(),
    }
}

/// Starts `prompt` as a task in `repo` (a name from [`repos`]).
pub async fn start_task(repo: String, prompt: String) {
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        return;
    }
    let Some(r) = repos().iter().find(|r| r.name == repo).cloned() else {
        return eprintln!("agents: no repo {repo:?}");
    };
    let task = Task {
        id: new_id(),
        prompt,
        repo: r.name.clone(),
        repo_path: expand(&r.path).to_string_lossy().into_owned(),
        state: TaskState::Starting,
        started: Utc::now(),
        finished: None,
        change: None,
        session: None,
        herdr: None,
        steps: 0,
        doing: Some("Making its workspace".into()),
        summary: None,
        question: None,
        diffstat: None,
        error: None,
    };
    let id = task.id.clone();
    change(|a| a.tasks.insert(0, task.clone()));
    save(&task);
    if let Err(e) = launch(&task).await {
        let message = format!("{e:#}");
        change_task(&id, |t| {
            t.state = TaskState::Failed;
            t.finished = Some(Utc::now());
            t.error = Some(message.clone());
            t.doing = None;
        });
        notify(format!("Task failed to start · {}", task.repo), message, &[]).await;
    }
}

async fn launch(task: &Task) -> anyhow::Result<()> {
    std::fs::create_dir_all(task.dir())?;
    let repo = PathBuf::from(&task.repo_path);
    let ws = task.workspace();
    let ws_str = ws.to_string_lossy().into_owned();
    // A new working-copy change on top of the user's, in a workspace of its own.
    run(&repo, &["jj", "workspace", "add", "--name", &task.workspace_name(), "-r", "@", &ws_str]).await?;
    let change = run(&ws, &["jj", "log", "--no-graph", "-r", "@", "-T", "change_id.short(12)"]).await?;
    change_task(&task.id, |t| {
        t.change = Some(change.clone());
        t.doing = Some("Starting Claude in herdr".into());
    });

    ensure_herdr().await?;
    let (workspace, pane) = herdr_workspace(task).await?;
    change_task(&task.id, |t| t.herdr = Some(workspace.clone()));
    start_agent(task, &pane).await?;
    // How to work goes first in the prompt (herdr types the command line into the pane's shell,
    // and won't quote prose for it, so it can't be an argument).
    let how = SYSTEM.replace("REPO", &task.repo_path).replace("WS", &task.workspace().to_string_lossy());
    let prompt = format!("{how}\n\nThe task:\n{}", task.prompt);
    herdr(&["agent", "prompt", &task.agent(), &prompt]).await?;
    change_task(&task.id, |t| {
        if t.state == TaskState::Starting {
            t.state = TaskState::Running;
            t.doing = Some("Thinking".into());
        }
    });
    Ok(())
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(program)).find(|p| p.is_file())
}

// ---- Tasks: following

fn save(task: &Task) {
    let dir = task.dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(task) {
        let tmp = dir.join("task.json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(tmp, dir.join("task.json"));
        }
    }
}

fn load_tasks() -> Vec<Task> {
    let Ok(entries) = std::fs::read_dir(tasks_dir()) else { return Vec::new() };
    let mut tasks: Vec<Task> = entries
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("task.json")).ok())
        .filter_map(|json| serde_json::from_str(&json).ok())
        .collect();
    tasks.sort_by_key(|t| std::cmp::Reverse(t.started));
    tasks
}

async fn tick() {
    let snapshot = agents();
    // Sessions whose Claude Code has gone (closed without SessionEnd), and windows closed.
    let gone: Vec<String> = snapshot.sessions.iter().filter(|s| s.pid.is_some_and(|p| !alive(p))).map(|s| s.id.clone()).collect();
    if !gone.is_empty() {
        change(|a| a.sessions.retain(|s| !gone.contains(&s.id)));
    }
    let stale: Vec<String> = snapshot.sessions.iter().filter(|s| s.window.as_deref().is_some_and(|w| !window_exists(w))).map(|s| s.id.clone()).collect();
    if !stale.is_empty() {
        change(|a| {
            for s in a.sessions.iter_mut().filter(|s| stale.contains(&s.id)) {
                s.window = if s.herdr.is_none() { window_of(&s.lineage) } else { None };
            }
        });
    }

    // What herdr sees of the tasks that are at it: a question the hooks didn't report (its
    // question tool), it working again after an answer, or it gone without its hooks.
    for task in snapshot.tasks.iter().filter(|t| matches!(t.state, TaskState::Running | TaskState::NeedsYou)) {
        match agent_status(&task.agent()).await.as_deref() {
            Some("blocked") if task.state == TaskState::Running => {
                let question = "Waiting for you in herdr".to_string();
                change_task(&task.id, |t| {
                    t.state = TaskState::NeedsYou;
                    t.question = Some(question.clone());
                });
                tell(&task.id, question);
            }
            Some("working") if task.state == TaskState::NeedsYou => {
                change_task(&task.id, |t| {
                    t.state = TaskState::Running;
                    t.question = None;
                });
            }
            None if task.state == TaskState::Running => settle(&task.id, None, None).await,
            _ => {}
        }
    }
}

// ---- Tasks: after

fn find_task(id: &str) -> Option<Task> {
    agents().tasks.into_iter().find(|t| t.id == id)
}

/// Removes the task's herdr workspace (and its Claude Code), its jj workspace and its record
/// (the change stays or goes with the caller).
async fn clean_up(task: &Task) {
    if let Some(w) = &task.herdr
        && let Err(e) = herdr(&["workspace", "close", w]).await
        && !e.to_string().contains("not_found")
    {
        eprintln!("agents: {e:#}");
    }
    let repo = PathBuf::from(&task.repo_path);
    if let Err(e) = run(&repo, &["jj", "workspace", "forget", &task.workspace_name()]).await {
        eprintln!("agents: {e:#}");
    }
    let _ = std::fs::remove_dir_all(task.dir());
    let id = task.id.clone();
    change(|a| a.tasks.retain(|t| t.id != id));
}

/// Puts the task's change before your working copy (a change of its own), and drops the task.
pub async fn apply(id: String) {
    let Some(task) = find_task(&id) else { return };
    let Some(change) = task.change.clone().filter(|_| task.applicable()) else { return };
    let repo = PathBuf::from(&task.repo_path);
    match run(&repo, &["jj", "rebase", "-r", &change, "--insert-before", "@"]).await {
        Ok(_) => {
            clean_up(&task).await;
            notify(format!("Applied · {}", task.repo), format!("{}\nnow before your working copy ({change})", task.title()), &[]).await;
        }
        Err(e) => {
            let message = format!("{e:#}");
            change_task(&id, |t| t.error = Some(message));
        }
    }
}

/// Throws the task and its change away (stopping its Claude Code if it runs).
pub async fn discard(id: String) {
    let Some(task) = find_task(&id) else { return };
    if let Some(change) = &task.change {
        let repo = PathBuf::from(&task.repo_path);
        if let Err(e) = run(&repo, &["jj", "abandon", change]).await {
            eprintln!("agents: {e:#}");
        }
    }
    clean_up(&task).await;
}

/// Brings the task up in herdr (starting its Claude Code again where it was, if it isn't
/// running).
pub fn open(id: &str) {
    let id = id.to_string();
    crate::runtime::detach(async move {
        if let Err(e) = revive(&id).await {
            let message = format!("{e:#}");
            change_task(&id, |t| t.error = Some(message.clone()));
            return;
        }
        let Some(task) = find_task(&id) else { return };
        let _ = tokio::task::spawn_blocking(move || show_herdr(task.herdr.as_deref(), Some(&task.agent()))).await;
    });
}

/// The task's diff, in a new tab of its herdr workspace.
pub fn diff(id: &str) {
    let id = id.to_string();
    crate::runtime::detach(async move {
        let Some(task) = find_task(&id) else { return };
        let Some(workspace) = task.herdr.clone() else { return };
        let ws = task.workspace().to_string_lossy().into_owned();
        let Ok(tab) = herdr(&["tab", "create", "--workspace", &workspace, "--cwd", &ws, "--label", "diff", "--focus"]).await else { return };
        if let Some(pane) = tab.pointer("/root_pane/pane_id").and_then(Value::as_str) {
            let _ = herdr(&["pane", "send-text", pane, "jj diff --git --color=always -r @ | less -R\n"]).await;
        }
        let _ = tokio::task::spawn_blocking(move || show_herdr(Some(&workspace), None)).await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_are_split_off() {
        let (summary, q) = split_question("Did half of it.\n\nNEEDS INPUT: Which port should it listen on?\n8080 or 3000?");
        assert_eq!(summary, "Did half of it.");
        assert_eq!(q.as_deref(), Some("Which port should it listen on?\n8080 or 3000?"));
        let (_, q) = split_question("**NEEDS INPUT:** allow `nix build`?");
        assert_eq!(q.as_deref(), Some("allow `nix build`?"));
        assert_eq!(split_question("All done.").1, None);
    }

    #[test]
    fn tools_are_described() {
        let edit = json!({"name": "Edit", "input": {"file_path": "/x/modules/foo.nix"}});
        assert_eq!(describe_tool(&edit), "Edit: foo.nix");
        let bash = json!({"name": "Bash", "input": {"command": "nix build", "description": "Build it"}});
        assert_eq!(describe_tool(&bash), "Bash: Build it");
    }

    #[test]
    fn task_names_suit_herdr() {
        let name = format!("task-{}", new_id());
        assert!(name.len() <= 32);
        assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    }

    #[test]
    fn lineage_of_this_process() {
        let me = std::process::id();
        let l = lineage(me);
        assert_eq!(l[0], me);
        assert!(l.len() > 1);
    }

    #[test]
    fn hooks_make_sessions() {
        // Without a sink the state still changes.
        hook(r#"{"session_id":"s1","hook_event_name":"UserPromptSubmit","cwd":"/a/proj","prompt":"Do the thing\nplease"}"#, None, None, None);
        let s = agents().sessions.into_iter().find(|s| s.id == "s1").unwrap();
        assert_eq!(s.state, SessionState::Working);
        assert_eq!(s.prompt.as_deref(), Some("Do the thing"));
        assert_eq!(s.project(), "proj");
        hook(r#"{"session_id":"s1","hook_event_name":"Notification","message":"Claude needs your permission to use Bash"}"#, None, None, None);
        assert_eq!(agents().sessions.iter().find(|s| s.id == "s1").unwrap().state, SessionState::NeedsYou);
        hook(r#"{"session_id":"s1","hook_event_name":"Stop"}"#, None, None, None);
        hook(r#"{"session_id":"s1","hook_event_name":"Notification","message":"Claude is waiting for your input"}"#, None, None, None);
        assert_eq!(agents().sessions.iter().find(|s| s.id == "s1").unwrap().state, SessionState::Idle);
        hook(r#"{"session_id":"s1","hook_event_name":"SessionEnd"}"#, None, None, Some("w1:p2"));
        assert!(agents().sessions.iter().all(|s| s.id != "s1"));
    }
}
