//! Claude Code, seen from the shell through herdr: the sessions running in it, and background
//! tasks the shell starts there itself. A session started outside herdr isn't seen.
//!
//! herdr tells the shell everything: `herdr agent list`, every couple of seconds, gives each
//! agent's state (working, blocked on you, idle), its title, and a count of the turns it has
//! finished. A session is a Claude agent herdr lists that isn't a task; you're notified when
//! it needs you, or finishes a long turn, unless herdr is in front.
//!
//! **Tasks.** A prompt sent from the launcher (`@`) or `shell msg task` to a repo (a jj repo
//! listed in `$XDG_CONFIG_HOME/shell/agents.json`, ~/nix by default) gets a jj workspace of its
//! own and a herdr workspace in it, where Claude Code runs interactively (auto mode) with that
//! prompt. Nobody needs to watch it. When a turn ends, its transcript says what it said last,
//! and whether that was a question (a final `NEEDS INPUT:` line); blocked, it waits on its
//! question tool or a permission prompt. Either way you're notified, and Answer brings herdr up
//! on it; when it's done its change can be applied (put before your working copy, as a change
//! of its own) or thrown away. Its herdr workspace outlives the shell and any window; tasks are
//! kept under `$XDG_STATE_HOME/shell/agents/<id>/`.

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// How often herdr is asked about its agents.
const TICK: Duration = Duration::from_secs(2);
/// A session that worked at least this long says so when it finishes out of sight.
const WORTH_TELLING: Duration = Duration::from_secs(20);
/// The title of the terminal window the shell opens herdr in.
const HERDR_WINDOW: &str = "herdr";
/// The start of a task's agent's name in herdr.
const TASK_AGENT: &str = "task-";

// ---- Sessions

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Working,
    /// A permission prompt or a question waits for you.
    NeedsYou,
    Idle,
}

impl SessionState {
    fn of(status: &str) -> Self {
        match status {
            "working" => Self::Working,
            "blocked" => Self::NeedsYou,
            _ => Self::Idle,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// Its herdr pane.
    pub id: String,
    pub cwd: String,
    pub state: SessionState,
    /// Since the state last changed (or the shell first saw it).
    pub since: DateTime<Utc>,
    /// What it's on: the title Claude Code gives its terminal.
    pub title: Option<String>,
}

impl Session {
    /// The directory's name ("shell").
    pub fn project(&self) -> String {
        Path::new(&self.cwd).file_name().map_or_else(|| self.cwd.clone(), |n| n.to_string_lossy().into_owned())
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
    /// herdr's count of its agent's finished turns, when the last one was looked at.
    #[serde(default)]
    pub turns: Option<u64>,
    /// What it's doing while it starts ("Making its workspace").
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
        format!("{TASK_AGENT}{}", self.id)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Agents {
    /// In herdr's order.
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
        let mut seen = false;
        loop {
            tick(seen).await;
            seen = true;
            tokio::time::sleep(TICK).await;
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

// ---- Windows

#[derive(Deserialize)]
struct Client {
    address: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    focus_history_id: i64,
}

fn hyprctl_json<T: serde::de::DeserializeOwned>(what: &str) -> Option<T> {
    let out = std::process::Command::new("hyprctl").args([what, "-j"]).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// The window the shell opened herdr in.
fn herdr_window() -> Option<String> {
    let clients: Vec<Client> = hyprctl_json("clients")?;
    let mut herdr: Vec<Client> = clients.into_iter().filter(|c| c.title == HERDR_WINDOW).collect();
    herdr.sort_by_key(|c| c.focus_history_id);
    herdr.into_iter().next().map(|c| c.address)
}

/// herdr's window is in front (where its agents show without being told).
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

/// Brings the session's pane up in herdr.
pub fn focus_session(id: &str) {
    let pane = id.to_string();
    std::thread::spawn(move || show_herdr(None, Some(&pane)));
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

/// An agent, as `herdr agent list` and `get` describe it.
#[derive(Debug, Clone, Deserialize)]
struct Listed {
    #[serde(default)]
    name: Option<String>,
    /// What it is ("claude").
    #[serde(default)]
    agent: String,
    #[serde(default)]
    agent_status: String,
    /// The turns it has finished.
    #[serde(default)]
    completion_seq: u64,
    #[serde(default)]
    cwd: Option<String>,
    pane_id: String,
    #[serde(default)]
    terminal_title_stripped: Option<String>,
}

/// herdr's agents, or `None` when its server doesn't answer.
async fn list() -> Option<Vec<Listed>> {
    let got = herdr(&["agent", "list"]).await.ok()?;
    serde_json::from_value(got.get("agents")?.clone()).ok()
}

/// One agent, or `None` when herdr has no such agent (it exited, or herdr restarted).
async fn get(agent: &str) -> Option<Listed> {
    let got = herdr(&["agent", "get", agent]).await.ok()?;
    serde_json::from_value(got.get("agent").unwrap_or(&got).clone()).ok()
}

/// `herdr agent read`: what's on the agent's screen.
async fn screen(agent: &str) -> String {
    match tokio::process::Command::new("herdr").args(["agent", "read", agent]).output().await {
        Ok(out) => String::from_utf8_lossy(&out.stdout).into_owned(),
        Err(_) => String::new(),
    }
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
/// repo you listed) and one-off notices. Its count of finished turns, then.
async fn ready(agent: &str) -> anyhow::Result<u64> {
    for _ in 0..45 {
        let shown = screen(agent).await;
        let tail: String = shown.lines().rev().take(30).collect::<Vec<_>>().join("\n");
        if tail.contains("Yes, I trust this folder") {
            herdr(&["agent", "send-keys", agent, "down", "enter"]).await?;
        } else if tail.contains("Esc to close") || tail.contains("Esc to dismiss") || tail.contains("Esc to skip") {
            herdr(&["agent", "send-keys", agent, "esc"]).await?;
        } else if let Some(a) = get(agent).await.filter(|a| a.agent_status == "idle") {
            return Ok(a.completion_seq);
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

/// Starts Claude Code in `pane` as the task's agent (continuing its session, if it has one),
/// and counts its turns from there.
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
    let turns = ready(&agent).await?;
    change_task(&task.id, |t| t.turns = Some(turns));
    Ok(())
}

/// A herdr workspace for the task, in its jj workspace.
async fn herdr_workspace(task: &Task) -> anyhow::Result<(String, String)> {
    let label = format!("{} · {}", task.repo, truncate(&task.title(), 40));
    let ws = task.workspace().to_string_lossy().into_owned();
    let made = herdr(&["workspace", "create", "--cwd", &ws, "--label", &label, "--no-focus"]).await?;
    let workspace = made.pointer("/workspace/workspace_id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("herdr made no workspace"))?;
    let pane = made.pointer("/root_pane/pane_id").and_then(Value::as_str).ok_or_else(|| anyhow::anyhow!("herdr made no pane"))?;
    Ok((workspace.to_string(), pane.to_string()))
}

/// The task's agent running in herdr, starting it again where it was if it isn't (it exited,
/// or herdr restarted): in its workspace's first pane, or in a new workspace.
async fn revive(id: &str) -> anyhow::Result<()> {
    let Some(task) = find_task(id) else { return Ok(()) };
    if get(&task.agent()).await.is_some() {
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

// ---- Following herdr

async fn tick(seen: bool) {
    let Some(listed) = list().await else {
        // herdr isn't running: no sessions, and tasks wait for it.
        return change(|a| a.sessions.clear());
    };
    sessions(&listed, seen);
    let snapshot = agents();
    for task in snapshot.tasks.iter().filter(|t| matches!(t.state, TaskState::Running | TaskState::NeedsYou | TaskState::Done)) {
        let agent = task.agent();
        match listed.iter().find(|l| l.name.as_deref() == Some(agent.as_str())) {
            Some(l) => follow(task, l).await,
            // Gone without finishing its turn (it exited, or herdr restarted).
            None if task.state == TaskState::Running => settle(&task.id).await,
            None => {}
        }
    }
}

/// The sessions herdr lists now, telling you what changed out of sight (not on the first look,
/// `seen` false).
fn sessions(listed: &[Listed], seen: bool) {
    let now = Utc::now();
    let mut tells = Vec::new();
    change(|a| {
        let before = std::mem::take(&mut a.sessions);
        a.sessions = listed
            .iter()
            .filter(|l| l.agent == "claude" && !l.name.as_deref().unwrap_or("").starts_with(TASK_AGENT))
            .map(|l| {
                let state = SessionState::of(&l.agent_status);
                let was = before.iter().find(|s| s.id == l.pane_id);
                let s = Session {
                    id: l.pane_id.clone(),
                    cwd: l.cwd.clone().unwrap_or_default(),
                    state,
                    since: was.filter(|w| w.state == state).map_or(now, |w| w.since),
                    title: l.terminal_title_stripped.clone().filter(|t| !t.trim().is_empty()),
                };
                let what = s.title.clone().unwrap_or_default();
                match was {
                    Some(w) if w.state != state && state == SessionState::NeedsYou => tells.push((format!("Claude needs you · {}", s.project()), what, s.id.clone())),
                    Some(w) if w.state == SessionState::Working && state == SessionState::Idle && (now - w.since).to_std().unwrap_or_default() >= WORTH_TELLING => {
                        tells.push((format!("Claude finished · {}", s.project()), what, s.id.clone()))
                    }
                    _ => {}
                }
                s
            })
            .collect();
    });
    if !seen || cfg!(test) {
        return;
    }
    for (title, body, id) in tells {
        crate::runtime::detach(async move {
            if herdr_in_front() {
                return;
            }
            if notify(title, body, &[("default", "Show")]).await.is_some() {
                focus_session(&id);
            }
        });
    }
}

/// A task, as herdr sees its agent: a finished turn to look at, blocked on you, or working
/// again (after an answer, or something you asked it in herdr after it was done).
async fn follow(task: &Task, l: &Listed) {
    // Turns before the shell counted them (a task from before it did): the one that's over.
    let turn_over = match task.turns {
        Some(turns) => l.completion_seq > turns,
        None => matches!(l.agent_status.as_str(), "idle" | "done"),
    };
    match l.agent_status.as_str() {
        "idle" | "done" if turn_over => {
            change_task(&task.id, |t| t.turns = Some(l.completion_seq));
            settle(&task.id).await;
        }
        "blocked" if task.state != TaskState::NeedsYou => {
            let question = transcript_of(task).and_then(|t| asking(&t)).unwrap_or_else(|| "Waiting for you in herdr".into());
            change_task(&task.id, |t| {
                t.state = TaskState::NeedsYou;
                t.question = Some(question.clone());
            });
            tell(&task.id, question);
        }
        "working" if task.state != TaskState::Running => {
            change_task(&task.id, |t| {
                t.state = TaskState::Running;
                t.question = None;
                t.finished = None;
                t.error = None;
            });
        }
        _ => {}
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
async fn settle(id: &str) {
    let Some(task) = find_task(id) else { return };
    let diffstat = diffstat(&task.workspace()).await;
    let transcript = transcript_of(&task);
    let session = transcript.as_ref().and_then(|t| t.file_stem()).map(|s| s.to_string_lossy().into_owned());
    let said = transcript.and_then(|t| last_text(&t));
    let (summary, question) = match &said {
        Some(said) => split_question(said),
        None => (String::new(), None),
    };
    let states = change_task(id, |t| {
        t.diffstat = Some(diffstat.clone());
        t.doing = None;
        if session.is_some() {
            t.session = session.clone();
        }
        if said.is_some() {
            t.summary = Some(summary.clone()).filter(|s| !s.is_empty()).or(t.summary.take());
        }
        if let Some(q) = &question {
            t.state = TaskState::NeedsYou;
            t.question = Some(q.clone());
        } else {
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

/// The task's transcript: its session's, else the newest in Claude Code's project directory for
/// its workspace (the path, with all but letters and digits as `-`).
fn transcript_of(task: &Task) -> Option<PathBuf> {
    let project: String = task.workspace().to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let dir = home().join(".claude/projects").join(project);
    if let Some(session) = &task.session {
        let path = dir.join(format!("{session}.jsonl"));
        if path.is_file() {
            return Some(path);
        }
    }
    std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

/// The content of the last assistant message in a transcript (Claude Code's session JSONL).
fn last_assistant(transcript: &Path) -> Option<Vec<Value>> {
    let mut file = std::fs::File::open(transcript).ok()?;
    // The end is enough: the last message is there.
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(512 * 1024))).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let tail = String::from_utf8_lossy(&buf);
    last_assistant_in(&tail)
}

fn last_assistant_in(jsonl: &str) -> Option<Vec<Value>> {
    jsonl.lines().rev().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find_map(|v| {
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            return None;
        }
        v.pointer("/message/content")?.as_array().cloned()
    })
}

/// The last thing the assistant said in a transcript.
fn last_text(transcript: &Path) -> Option<String> {
    let parts = last_assistant(transcript)?;
    said(&parts)
}

fn said(parts: &[Value]) -> Option<String> {
    let text: Vec<&str> = parts.iter().filter(|p| p.get("type").and_then(Value::as_str) == Some("text")).filter_map(|p| p.get("text").and_then(Value::as_str)).collect();
    (!text.is_empty()).then(|| text.join("\n").trim().to_string()).filter(|t| !t.is_empty())
}

/// What its question tool asks, if that's what it called last.
fn asking(transcript: &Path) -> Option<String> {
    asked(&last_assistant(transcript)?)
}

fn asked(parts: &[Value]) -> Option<String> {
    parts.iter().rev().find(|p| p.get("type").and_then(Value::as_str) == Some("tool_use") && p.get("name").and_then(Value::as_str) == Some("AskUserQuestion")).and_then(|p| ask_text(p.get("input")))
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
        turns: None,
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
        t.doing = Some("Copying build caches".into());
    });
    seed_builds(task).await;
    change_task(&task.id, |t| t.doing = Some("Starting Claude in herdr".into()));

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
            t.doing = None;
        }
    });
    Ok(())
}

fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).map(|d| d.join(program)).find(|p| p.is_file())
}

// ---- Tasks: build caches
//
// Cargo keeps a project's build in a directory named after the project's path (`build-dir`,
// or `target/` inside it), so in a new workspace every Cargo project would build from scratch.
// Instead each starts from a copy of the freshest build of the same project, in the repo or
// in another task's workspace, and Cargo rebuilds only what changed. Incremental caches stay
// behind: they're most of the size, and only speed up recompiling crates being edited.

/// The Cargo projects under `dir`: the directories holding the topmost `Cargo.toml`s (a Cargo
/// workspace's members are in its build).
fn cargo_projects(dir: &Path) -> Vec<PathBuf> {
    if dir.join("Cargo.toml").is_file() {
        return vec![dir.to_path_buf()];
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut projects = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || matches!(&*name, "target" | "node_modules" | "result") {
            continue;
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            projects.extend(cargo_projects(&entry.path()));
        }
    }
    projects
}

/// Where Cargo builds the project in `project`.
async fn build_dir(project: &Path) -> Option<PathBuf> {
    let cargo = which("cargo")?;
    let json = run(project, &[&cargo.to_string_lossy(), "metadata", "--format-version", "1", "--no-deps", "--offline"]).await.ok()?;
    let meta: Value = serde_json::from_str(&json).ok()?;
    let dir = meta.get("build_directory").or_else(|| meta.get("target_directory"))?.as_str()?;
    Some(PathBuf::from(dir))
}

/// When anything was last built in a build directory (its profiles' `deps`), if ever.
fn last_built(build: &Path) -> Option<std::time::SystemTime> {
    std::fs::read_dir(build)
        .ok()?
        .flatten()
        .map(|profile| profile.path().join("deps"))
        .filter(|deps| std::fs::read_dir(deps).is_ok_and(|mut d| d.next().is_some()))
        .filter_map(|deps| deps.metadata().and_then(|m| m.modified()).ok())
        .max()
}

/// Copies a build directory, without its profiles' incremental caches, keeping modification
/// times (Cargo compares them).
fn copy_build(from: &Path, to: &Path, depth: usize) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if depth == 1 && entry.file_name() == "incremental" {
                continue;
            }
            copy_build(&src, &dst, depth + 1)?;
        } else if kind.is_symlink() {
            let _ = std::fs::remove_file(&dst);
            std::os::unix::fs::symlink(std::fs::read_link(&src)?, &dst)?;
        } else if kind.is_file() {
            std::fs::copy(&src, &dst)?;
            std::fs::File::open(&dst)?.set_modified(entry.metadata()?.modified()?)?;
        }
    }
    Ok(())
}

/// Gives the task's Cargo projects a copy of the freshest build of each.
async fn seed_builds(task: &Task) {
    let ws = task.workspace();
    let others: Vec<PathBuf> = std::iter::once(PathBuf::from(&task.repo_path))
        .chain(agents().tasks.iter().filter(|t| t.repo_path == task.repo_path && t.id != task.id).map(Task::workspace))
        .collect();
    for project in cargo_projects(&ws) {
        let Ok(rel) = project.strip_prefix(&ws) else { continue };
        let Some(to) = build_dir(&project).await else { continue };
        if last_built(&to).is_some() {
            continue;
        }
        let mut freshest: Option<(std::time::SystemTime, PathBuf)> = None;
        for other in &others {
            let there = other.join(rel);
            if !there.join("Cargo.toml").is_file() {
                continue;
            }
            // A build directory shared by every project (one `target-dir` for all) is its own seed.
            let Some(from) = build_dir(&there).await.filter(|from| *from != to) else { continue };
            if let Some(when) = last_built(&from)
                && freshest.as_ref().is_none_or(|(w, _)| when > *w)
            {
                freshest = Some((when, from));
            }
        }
        let Some((_, from)) = freshest else { continue };
        let (f, t) = (from.clone(), to.clone());
        let copied = tokio::task::spawn_blocking(move || copy_build(&f, &t, 0)).await;
        if !matches!(copied, Ok(Ok(()))) {
            eprintln!("agents: copying {} to {} failed", from.display(), to.display());
            let _ = std::fs::remove_dir_all(&to);
        }
    }
}

/// Removes the task's build directories that are outside its workspace (those inside go with it).
async fn remove_builds(task: &Task) {
    let ws = task.workspace();
    let repo = PathBuf::from(&task.repo_path);
    for project in cargo_projects(&ws) {
        let Some(build) = build_dir(&project).await.filter(|b| !b.starts_with(&ws)) else { continue };
        // Not one shared with the repo (one `target-dir` for all).
        let shared = match project.strip_prefix(&ws) {
            Ok(rel) => build_dir(&repo.join(rel)).await.is_none_or(|b| b == build),
            Err(_) => true,
        };
        if !shared {
            let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(build)).await;
        }
    }
}

// ---- Tasks: kept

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
    remove_builds(task).await;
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
    fn task_names_suit_herdr() {
        let name = format!("{TASK_AGENT}{}", new_id());
        assert!(name.len() <= 32);
        assert!(name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
    }

    #[test]
    fn transcripts_are_read() {
        let jsonl = [
            r#"{"type":"user","message":{"content":"hi"}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Which one?"},{"type":"tool_use","name":"AskUserQuestion","input":{"questions":[{"question":"Port 8080 or 3000?"}]}}]}}"#,
            r#"{"type":"user","message":{"content":[{"type":"tool_result"}]}}"#,
        ]
        .join("\n");
        let parts = last_assistant_in(&jsonl).unwrap();
        assert_eq!(said(&parts).as_deref(), Some("Which one?"));
        assert_eq!(asked(&parts).as_deref(), Some("Port 8080 or 3000?"));
        let plain = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Done."}]}}"#;
        assert_eq!(asked(&last_assistant_in(plain).unwrap()), None);
    }

    #[test]
    fn herdr_lists_sessions() {
        let listed: Vec<Listed> = serde_json::from_value(serde_json::json!([
            {"name": "task-20261218-201536-496b", "agent": "claude", "agent_status": "idle", "completion_seq": 3, "cwd": "/x/ws", "pane_id": "wE:p1"},
            {"name": "claude", "agent": "claude", "agent_status": "working", "completion_seq": 1, "cwd": "/a/proj", "pane_id": "w1:p1", "terminal_title_stripped": "Fix the bar"},
            {"name": "opencode", "agent": "opencode", "agent_status": "idle", "cwd": "/a", "pane_id": "w2:p1"},
        ]))
        .unwrap();
        sessions(&listed, false);
        let s = agents().sessions;
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].id.as_str(), s[0].state, s[0].project().as_str()), ("w1:p1", SessionState::Working, "proj"));
        assert_eq!(s[0].title.as_deref(), Some("Fix the bar"));
        assert_eq!(SessionState::of("blocked"), SessionState::NeedsYou);
    }
}
