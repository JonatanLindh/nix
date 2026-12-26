//! Claude's browser: a Chrome of its own (a profile under `$XDG_STATE_HOME/shell/browser`, with
//! the Claude extension in it) that Claude Code drives through Claude in Chrome, out of sight on
//! Hyprland's special workspace `claude-browser`.
//!
//! **On demand.** Nothing runs until a session uses a browser tool. Claude Code's `PreToolUse`
//! hook on those tools runs `shell browser-hook` ([`hook`]), which starts the browser if it isn't
//! running and waits for the extension's native host before letting the call through. That
//! order matters: a browser tool called while no browser is reachable leaves the session "not
//! connected" until `/chrome`, even once the browser is back. The browser closes after
//! [`IDLE`] without a browser call.
//!
//! **Out of sight but drawn.** Launched through Hyprland (so it's no child of the shell) onto the
//! special workspace, with Chrome's occlusion throttling off: a hidden window is "suspended",
//! and Chrome would stop painting it, so screenshots would hang.
//!
//! **What it's doing** reaches the bar's pill from the same hook: each call's `action_summary`,
//! or what the call does ("Opening booli.se"). **Something to show** comes from Claude
//! (`shell mcp`'s `browser_show`): a message, maybe a screenshot, maybe a button that brings the
//! workspace up, in a bubble under the pill (`crate::browser`).
//!
//! **The tab in front.** Chrome only draws a window's active tab, and the extension can't change
//! which that is: a page opening a tab, or a tab closing, leaves Claude's tab behind, where a
//! screenshot hangs and where you'd find the wrong page. So the hooks bring Claude's tab to the
//! front through Chrome's DevTools HTTP endpoints (the browser listens on a random local port,
//! written to `DevToolsActivePort` in the profile): before a call, the tab it acts on; after
//! one, the tab it acted on, learnt from the tab list the extension returns. While you have the
//! browser up, a call that needn't draw (reading, navigating) leaves the tab you're looking at
//! alone, so the bubble's "Open browser" can show you a tab while Claude works in another.
//!
//! **The document.** Claude can keep a document beside the browser (`browser_doc`): an artifact
//! or a local file, in a window of its own on the same workspace, so bringing the workspace up
//! shows both. Claude works in the browser and keeps the document current; the bubble can point
//! at either.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use super::icons::{self, Image};

/// Hyprland's name for the special workspace, and the window's class (Wayland app id).
pub const WORKSPACE: &str = "claude-browser";
pub const CLASS: &str = "claude-browser";
/// The browser closes this long after the last browser call.
pub const IDLE: Duration = Duration::from_secs(10 * 60);
/// A call this recent counts as working on something; after it, the pill rests.
const BUSY: Duration = Duration::from_secs(20);
/// How long the setup waits for a running browser to close.
const STOP_WAIT: Duration = Duration::from_secs(10);
/// How often the process table is looked at.
const TICK: Duration = Duration::from_secs(2);
/// The Claude extension's native messaging host, as Claude Code installs it for Chrome.
const NATIVE_HOST: &str = "com.anthropic.claude_code_browser_extension.json";
/// The page the browser starts on: a tab that isn't the extension's, closed once its tabs exist.
const LAUNCH_PAGE: &str = "about:blank#claude-browser";

/// What the bar shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub running: bool,
    /// What the last browser call did, short.
    pub doing: Option<String>,
    /// A call came in lately.
    pub busy: bool,
    /// What Claude wants to show, while there's something.
    pub bubble: Option<Bubble>,
    /// The bubble is showing (it can be dismissed and brought back from the pill).
    pub bubble_open: bool,
    /// The monitor it shows on: the focused one when it came.
    pub bubble_monitor: Option<String>,
    /// Opened from the pill rather than by Claude: it carries the browser's controls.
    pub bubble_manual: bool,
    /// The document beside the browser (its URL), while there's one.
    pub doc: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bubble {
    /// Bumped per bubble, so the view can tell a new one from the same one.
    pub id: u64,
    pub message: String,
    pub image: Option<Image>,
    /// Offer a button that brings the browser's workspace up.
    pub open_button: bool,
    /// The tab Claude was on when it sent this (its URL), which the button brings up.
    pub tab: Option<String>,
    /// The button brings the document up rather than that tab.
    pub doc: bool,
}

struct Model {
    state: State,
    last_call: Option<Instant>,
    sink: Option<Box<dyn Fn(State) + Send>>,
    next_bubble: u64,
    /// The URL of the tab the last browser call acted on.
    tab: Option<String>,
    /// The document's tab (its DevTools id: its URL may change, an artifact's link redirects).
    doc_tab: Option<String>,
}

static MODEL: Mutex<Model> = Mutex::new(Model { state: State { running: false, doing: None, busy: false, bubble: None, bubble_open: false, bubble_monitor: None, bubble_manual: false, doc: None }, last_call: None, sink: None, next_bubble: 1, tab: None, doc_tab: None });

/// Watches the browser, hands `sink` each new state, and closes the browser when it idles.
pub fn start(sink: impl Fn(State) + Send + 'static) {
    MODEL.lock().unwrap().sink = Some(Box::new(sink));
    std::thread::Builder::new()
        .name("browser".into())
        .spawn(|| {
            loop {
                tick();
                std::thread::sleep(TICK);
            }
        })
        .expect("spawning the browser thread");
}

fn tick() {
    let running = find_browser().is_some();
    let idle = change(|m| {
        if m.state.running && !running {
            // Gone (closed, crashed, or stopped here): nothing it was doing stays.
            m.state.doing = None;
            m.state.bubble = None;
            m.state.bubble_open = false;
            m.state.doc = None;
            m.doc_tab = None;
        }
        if !m.state.running && running && m.last_call.is_none() {
            // Started outside a call (the setup, or a shell restarted under it).
            m.last_call = Some(Instant::now());
        }
        m.state.running = running;
        m.state.busy = running && m.last_call.is_some_and(|t| t.elapsed() < BUSY);
        running && m.last_call.is_some_and(|t| t.elapsed() > IDLE)
    });
    if idle {
        eprintln!("browser: idle for {} minutes, closing it", IDLE.as_secs() / 60);
        stop();
    }
}

/// Applies `f` to the model, and hands the state on if it changed.
fn change<R>(f: impl FnOnce(&mut Model) -> R) -> R {
    let mut m = MODEL.lock().unwrap();
    let before = m.state.clone();
    let r = f(&mut m);
    if m.state != before
        && let Some(sink) = &m.sink
    {
        sink(m.state.clone());
    }
    r
}

// ---- Commands (`shell msg browser-…`)

/// Starts the browser out of sight, unless it's running.
pub fn launch() {
    if find_browser().is_some() {
        return;
    }
    change(|m| m.last_call = Some(Instant::now()));
    if let Err(e) = spawn(&[LAUNCH_PAGE]) {
        eprintln!("browser: can't start it: {e}");
    }
}

/// Starts the browser at the extension's page and brings its workspace up: for setting the
/// profile up (installing the extension, signing in to claude.ai). It starts without DevTools,
/// closing a browser that has them: with `--remote-debugging-port=0` Chrome tells pages it's
/// automated (`navigator.webdriver`), and Cloudflare's check on the sign-in never lets you by.
/// Stop it when done; the next browser call starts it with DevTools again.
pub fn setup() {
    // Off the calling thread: the running browser takes a moment to close.
    std::thread::spawn(|| {
        stop();
        let started = Instant::now();
        while find_browser().is_some() {
            if started.elapsed() > STOP_WAIT {
                return eprintln!("browser: it didn't close, so it can't be set up");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        change(|m| m.last_call = Some(Instant::now()));
        // The last run's port, which nothing listens on now.
        let _ = std::fs::remove_file(profile().join("DevToolsActivePort"));
        if let Err(e) = spawn_with(false, &["https://claude.ai/chrome"]) {
            return eprintln!("browser: can't start it: {e}");
        }
        if !super::hyprland::special_shown(WORKSPACE) {
            super::hyprland::toggle_special(WORKSPACE);
        }
    });
}

/// Closes the browser.
pub fn stop() {
    if let Some(pid) = find_browser() {
        // SIGTERM: Chrome closes as if quit, so the profile is left clean.
        let _ = std::process::Command::new("kill").arg(pid.to_string()).status();
    }
}

/// A browser call happened: `doing` says what it did (`None` keeps the last).
pub fn activity(doing: Option<String>) {
    change(|m| {
        m.last_call = Some(Instant::now());
        m.state.busy = true;
        if doing.is_some() {
            m.state.doing = doing;
        }
    });
}

/// The last browser call acted on the tab at `url`.
pub fn tab(url: String) {
    MODEL.lock().unwrap().tab = Some(url);
}

/// Something to show: `message`, the image at `image`, and whether to offer the workspace. On
/// `monitor` (the focused one).
pub fn show(message: String, image: Option<PathBuf>, open_button: bool, doc: bool, monitor: Option<String>) {
    // Decoded here, off the UI thread (a screenshot is a few megapixels).
    let image = image.and_then(|p| {
        let loaded = icons::load(&p);
        if loaded.is_none() {
            eprintln!("browser: can't read the image {}", p.display());
        }
        loaded
    });
    change(|m| {
        let id = m.next_bubble;
        m.next_bubble += 1;
        let tab = m.tab.clone();
        let doc = doc && m.state.doc.is_some();
        m.state.bubble = Some(Bubble { id, message, image, open_button, tab, doc });
        m.state.bubble_open = true;
        m.state.bubble_monitor = monitor;
        m.state.bubble_manual = false;
    });
}

/// Hides the bubble (it stays, to bring back from the pill).
pub fn dismiss() {
    change(|m| m.state.bubble_open = false);
}

/// Shows or hides the bubble, from the pill. With nothing from Claude, it holds what the
/// browser is doing and its controls.
pub fn toggle_bubble(monitor: Option<String>) {
    change(|m| {
        m.state.bubble_open = !m.state.bubble_open;
        if m.state.bubble_open {
            m.state.bubble_monitor = monitor;
            m.state.bubble_manual = true;
        }
    });
}

/// Brings the browser's workspace up on the focused monitor, or puts it away. Seeing the real
/// thing answers the bubble, so it goes.
pub fn toggle_workspace() {
    super::hyprland::toggle_special(WORKSPACE);
    dismiss();
}

/// The bubble's "Open browser" (and its screenshot): the tab Claude showed in front, and the
/// workspace up.
pub fn open_shown() {
    let (tab, doc_tab) = {
        let m = MODEL.lock().unwrap();
        match &m.state.bubble {
            Some(b) if b.doc => (None, m.doc_tab.clone()),
            Some(b) => (b.tab.clone(), None),
            None => (None, None),
        }
    };
    std::thread::spawn(move || {
        let brought = match (tab, doc_tab) {
            (_, Some(id)) => devtools::activate(&id),
            (Some(url), _) => devtools::activate_url(&url),
            _ => Ok(()),
        };
        if let Err(e) = brought {
            eprintln!("browser: can't bring the shown tab up: {e}");
        }
        if !super::hyprland::special_shown(WORKSPACE) {
            super::hyprland::toggle_special(WORKSPACE);
        }
    });
    dismiss();
}

/// How long opening a document waits for a browser it started.
const DOC_WAIT: Duration = Duration::from_secs(20);

/// Opens `target` (a URL, or an absolute path) as the document beside the browser, starting the
/// browser if it isn't running. The same document again is brought to the front (a local file
/// is opened anew, to show its changes; a page keeps itself current); another one replaces it.
/// Off the calling thread: a browser starting takes a few seconds.
pub fn doc(target: String) {
    let url = if target.starts_with('/') { format!("file://{target}") } else { target };
    std::thread::spawn(move || {
        if let Err(e) = open_doc(&url) {
            eprintln!("browser: can't open the document {url}: {e}");
        }
    });
}

fn open_doc(url: &str) -> Result<(), String> {
    if find_browser().is_none() {
        change(|m| m.last_call = Some(Instant::now()));
        // Its DevTools port file is left from the last run until it writes the new one.
        let _ = std::fs::remove_file(profile().join("DevToolsActivePort"));
        spawn(&[LAUNCH_PAGE])?;
        let started = Instant::now();
        while devtools::tabs().is_err() {
            if started.elapsed() > DOC_WAIT {
                return Err("the browser didn't start".into());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    let (before, before_tab) = {
        let m = MODEL.lock().unwrap();
        (m.state.doc.clone(), m.doc_tab.clone())
    };
    let tabs = devtools::tabs()?;
    // The document's window, if it's still open (you may have closed it).
    let open = before_tab.filter(|id| tabs.iter().any(|t| &t.id == id));
    if let Some(id) = &open
        && before.as_deref() == Some(url)
        && !url.starts_with("file://")
    {
        return devtools::activate(id);
    }
    if let Some(id) = &open {
        devtools::close(id)?;
    }
    spawn(&["--new-window", url])?;
    // Its tab is the one that wasn't there before.
    let known: Vec<String> = tabs.into_iter().map(|t| t.id).collect();
    let started = Instant::now();
    let tab = loop {
        if let Some(t) = devtools::tabs()?.into_iter().find(|t| !known.contains(&t.id) && t.url != LAUNCH_PAGE) {
            break Some(t.id);
        }
        if started.elapsed() > Duration::from_secs(5) {
            break None;
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    change(|m| {
        m.state.doc = Some(url.to_string());
        m.doc_tab = tab;
    });
    Ok(())
}

// ---- The browser and its native host, from the process table

/// The browser profile.
pub fn profile() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/state"));
    state.join("shell/browser")
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/".into())
}

/// Starts Chrome on the profile through Hyprland, out of sight on the special workspace (where
/// the Hyprland config's rule keeps its windows too), with `args` (pages to open, or
/// `--new-window` and one). With the browser running, Chrome hands them to it and exits.
fn spawn(args: &[&str]) -> Result<(), String> {
    spawn_with(true, args)
}

/// [`spawn`], with or without the DevTools endpoints (see [`setup`]).
fn spawn_with(devtools: bool, args: &[&str]) -> Result<(), String> {
    let profile = profile();
    std::fs::create_dir_all(&profile).map_err(|e| format!("{}: {e}", profile.display()))?;
    link_native_host(&profile);
    let mut argv = vec![
        "google-chrome-stable".to_string(),
        format!("--user-data-dir={}", profile.display()),
        format!("--class={CLASS}"),
        // A hidden window is "suspended"; without these Chrome stops painting it.
        "--disable-backgrounding-occluded-windows".into(),
        "--disable-renderer-backgrounding".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
    ];
    if devtools {
        // The tabs' DevTools endpoints, on a port of Chrome's choosing (`devtools`).
        argv.push("--remote-debugging-port=0".into());
    }
    argv.extend(args.iter().map(|a| a.to_string()));
    let command = shell_words(&argv)?;
    super::hyprland::exec(&command, Some(format!("special:{WORKSPACE} silent")));
    Ok(())
}

/// Chrome looks for user-level native messaging hosts in its user data directory, and Claude
/// Code installs its host for the default one: link it into the profile (again each start, in
/// case Claude Code moved it).
fn link_native_host(profile: &Path) {
    let source = home().join(".config/google-chrome/NativeMessagingHosts").join(NATIVE_HOST);
    if !source.exists() {
        eprintln!("browser: no {} yet (Claude Code installs it on its first /chrome)", source.display());
        return;
    }
    let dir = profile.join("NativeMessagingHosts");
    let link = dir.join(NATIVE_HOST);
    if std::fs::read_link(&link).is_ok_and(|t| t == source) {
        return;
    }
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::remove_file(&link);
    if let Err(e) = std::os::unix::fs::symlink(&source, &link) {
        eprintln!("browser: can't link the native host: {e}");
    }
}

/// `argv` as one command line for Hyprland (`sh -c`), each word single-quoted.
fn shell_words(argv: &[String]) -> Result<String, String> {
    // It goes into a Lua string too (`hyprland::exec`), which mustn't hold these.
    if argv.iter().any(|w| w.contains(['"', '\\', '\n'])) {
        return Err("a path holds a quote, backslash or newline".into());
    }
    Ok(argv.iter().map(|w| format!("'{}'", w.replace('\'', r"'\''"))).collect::<Vec<_>>().join(" "))
}

/// A process: its id, parent and command line, its words joined by spaces. Chrome rewrites its
/// processes' titles, which leaves the whole command line as one word, so it's matched as a
/// line rather than word by word.
struct Proc {
    pid: u32,
    ppid: u32,
    line: String,
}

fn processes() -> Vec<Proc> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.filter_map(|e| {
        let pid: u32 = e.ok()?.file_name().to_str()?.parse().ok()?;
        let cmdline = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let line = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty()).map(String::from_utf8_lossy).collect::<Vec<_>>().join(" ");
        // `pid (comm) state ppid …`; the name can hold anything, so read after its last ')'.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let ppid = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?;
        Some(Proc { pid, ppid, line })
    })
    .collect()
}

/// Chrome's browser process (not a renderer or helper) on `profile`.
fn is_browser(p: &Proc, profile: &str) -> bool {
    let mut words = p.line.split(' ');
    words.next().is_some_and(|w| w.ends_with("/chrome"))
        && !words.clone().any(|w| w.starts_with("--type="))
        && words.any(|w| w.strip_prefix("--user-data-dir=").is_some_and(|d| d.trim_end_matches('/') == profile))
}

fn is_native_host(p: &Proc) -> bool {
    p.line.split(' ').any(|w| w == "--chrome-native-host")
}

/// The browser's process id, while it runs.
pub fn find_browser() -> Option<u32> {
    let profile = profile();
    let profile = profile.to_str()?.trim_end_matches('/');
    processes().into_iter().find(|p| is_browser(p, profile)).map(|p| p.pid)
}

/// Where the extension's native hosts are: ours (started by the browser), and whether another
/// Chrome has one (yours, with the extension, which a session would use as well).
#[derive(Debug, PartialEq)]
pub struct Hosts {
    pub ours: bool,
    pub others: bool,
}

pub fn native_hosts() -> Hosts {
    let procs = processes();
    let profile = profile();
    let profile = profile.to_str().unwrap_or_default().trim_end_matches('/');
    let ours = procs.iter().find(|p| is_browser(p, profile)).map(|p| p.pid);
    let parent = |pid: u32| procs.iter().find(|p| p.pid == pid).map(|p| p.ppid);
    // Chrome may start the host through a wrapper, so look a few generations up.
    let under = |host: &Proc, browser: u32| std::iter::successors(Some(host.ppid), |&p| parent(p)).take(4).any(|p| p == browser);
    let mut hosts = Hosts { ours: false, others: false };
    for host in procs.iter().filter(|p| is_native_host(p)) {
        if ours.is_some_and(|b| under(host, b)) {
            hosts.ours = true;
        } else {
            hosts.others = true;
        }
    }
    hosts
}

// ---- Tabs, through Chrome's DevTools HTTP endpoints

mod devtools {
    use serde::Deserialize;

    /// A tab (a page target).
    #[derive(Debug, Deserialize)]
    pub struct Target {
        pub id: String,
        #[serde(rename = "type")]
        pub kind: String,
        pub url: String,
    }

    /// The port Chrome chose, from `DevToolsActivePort` in the profile.
    fn port() -> Result<u16, String> {
        let file = super::profile().join("DevToolsActivePort");
        let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        text.lines().next().and_then(|l| l.trim().parse().ok()).ok_or_else(|| "no port in DevToolsActivePort".into())
    }

    fn get(path: &str) -> Result<String, String> {
        let url = format!("http://127.0.0.1:{}{path}", port()?);
        let mut response = ureq::get(&url).call().map_err(|e| format!("{path}: {e}"))?;
        response.body_mut().read_to_string().map_err(|e| format!("{path}: {e}"))
    }

    /// The browser's tabs.
    pub fn tabs() -> Result<Vec<Target>, String> {
        let all: Vec<Target> = serde_json::from_str(&get("/json/list")?).map_err(|e| e.to_string())?;
        Ok(all.into_iter().filter(|t| t.kind == "page").collect())
    }

    pub fn activate(id: &str) -> Result<(), String> {
        get(&format!("/json/activate/{id}")).map(|_| ())
    }

    pub fn close(id: &str) -> Result<(), String> {
        get(&format!("/json/close/{id}")).map(|_| ())
    }

    /// Brings the tab at `url` to the front (the first, if several are).
    pub fn activate_url(url: &str) -> Result<(), String> {
        let tabs = tabs()?;
        let tab = tabs.iter().find(|t| t.url == url).ok_or_else(|| format!("no tab at {url}"))?;
        activate(&tab.id)
    }
}

/// The extension's tabs as its last answer listed them (its tab id → URL), kept between hook
/// runs in the runtime directory.
fn tabs_file() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    runtime.join("shell-browser-tabs.json")
}

fn known_tabs() -> std::collections::BTreeMap<u64, String> {
    std::fs::read_to_string(tabs_file()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// What an answer from the extension says of its tabs: each tab's id and URL (from its
/// "• tabId N: "title" ("url")" lines), and the tab the call acted on ("tabId: N").
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    pub tabs: std::collections::BTreeMap<u64, String>,
    pub acted_on: Option<u64>,
}

pub fn read_answer(response: &Value) -> Answer {
    // The answer's text, wherever it sits in the response (a string, or MCP content blocks).
    fn texts<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::String(s) => out.push(s),
            Value::Array(a) => a.iter().for_each(|v| texts(v, out)),
            Value::Object(o) => o.values().for_each(|v| texts(v, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    texts(response, &mut all);
    let mut answer = Answer::default();
    for line in all.iter().flat_map(|t| t.lines()).map(str::trim) {
        if let Some(rest) = line.strip_prefix("• tabId ")
            && let Some((id, rest)) = rest.split_once(':')
            && let Ok(id) = id.trim().parse()
            && let Some(url) = rest.trim_end().strip_suffix("\")").and_then(|r| r.rsplit_once("(\"")).map(|(_, url)| url)
        {
            answer.tabs.insert(id, url.to_string());
        } else if let Some(id) = line.strip_prefix("- Executed on tabId: ").or_else(|| line.strip_prefix("Executed on tabId: "))
            && let Ok(id) = id.trim().parse()
        {
            answer.acted_on = Some(id);
        }
    }
    answer
}

/// The tab a call is about to act on, and whether it has to draw it (input, screenshots), which
/// only the front tab does.
fn target(tool: &str, input: &Value) -> Option<(u64, bool)> {
    let tool = tool.rsplit("__").next().unwrap_or(tool);
    if tool == "browser_batch" {
        let steps: Vec<(u64, bool)> = input.get("actions")?.as_array()?.iter().filter_map(|a| target(a.get("name")?.as_str()?, a.get("input")?)).collect();
        // A step that draws decides; else the first tab named.
        return steps.iter().find(|(_, draws)| *draws).or(steps.first()).copied();
    }
    let tab = input.get("tabId")?.as_u64()?;
    Some((tab, matches!(tool, "computer" | "gif_creator" | "upload_image")))
}

/// Brings the tab the extension knows as `id` to the front.
fn bring_up(id: u64) {
    let Some(url) = known_tabs().remove(&id) else { return };
    if let Err(e) = devtools::activate_url(&url) {
        eprintln!("browser: can't bring tab {id} up: {e}");
    }
}

/// After a call: the starting page goes once the extension has tabs of its own.
fn close_launch_page() {
    let Ok(tabs) = devtools::tabs() else { return };
    if tabs.iter().any(|t| t.url != LAUNCH_PAGE) {
        for t in tabs.iter().filter(|t| t.url == LAUNCH_PAGE) {
            let _ = devtools::close(&t.id);
        }
    }
}

// ---- The hooks (`shell browser-hook [post]`)

/// How long a browser call waits for the browser to start.
const START_WAIT: Duration = Duration::from_secs(25);
/// After the native host is up, the extension still has to connect to it.
const SETTLE: Duration = Duration::from_millis(2000);

#[derive(Deserialize)]
struct HookInput {
    #[serde(default)]
    tool_name: String,
    #[serde(default)]
    tool_input: Value,
    #[serde(default)]
    tool_response: Value,
}

/// Claude Code's hooks on the Claude in Chrome tools. `PreToolUse` (no argument) makes sure the
/// browser runs, starting it and waiting until its extension can answer, tells the shell what
/// the call does, and brings the call's tab to the front. It exits 2 to stop the call when the
/// browser can't be had, so the session never calls a browser that isn't there (see the module
/// doc). With no shell running, or your own Chrome connected, it stays out of the way.
/// `PostToolUse` (`post`) learns the tabs from the answer and keeps the one acted on in front.
pub fn hook(post: bool) -> ! {
    let mut input = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut input);
    let call: Option<HookInput> = serde_json::from_str(&input).ok();
    let send = |command: &str, args: &[String]| super::ipc::request(command, args).is_ok();

    let hosts = native_hosts();
    if !hosts.ours && hosts.others {
        // Your own Chrome is connected: the call goes there.
        std::process::exit(0);
    }
    // While you look at the browser, only a call that has to draw changes the tab in front.
    let watching = || super::hyprland::special_shown(WORKSPACE);

    if post {
        let Some(call) = call else { std::process::exit(0) };
        if !hosts.ours {
            std::process::exit(0);
        }
        let answer = read_answer(&call.tool_response);
        if !answer.tabs.is_empty() {
            if let Ok(json) = serde_json::to_string(&answer.tabs) {
                let _ = std::fs::write(tabs_file(), json);
            }
            close_launch_page();
        }
        if let Some(id) = answer.acted_on {
            if let Some(url) = answer.tabs.get(&id) {
                send("browser-tab", std::slice::from_ref(url));
            }
            let draws = target(&call.tool_name, &call.tool_input).is_some_and(|(_, d)| d);
            if draws || !watching() {
                bring_up(id);
            }
        }
        std::process::exit(0);
    }

    if !hosts.ours {
        if !send("browser-start", &[]) {
            // No shell: nothing to start it with, so the call goes ahead as it would without.
            std::process::exit(0);
        }
        let started = Instant::now();
        while !native_hosts().ours {
            if started.elapsed() > START_WAIT {
                eprintln!(
                    "Claude's browser didn't come up within {}s, so this call was stopped (a browser call with no browser leaves the session disconnected until /chrome). \
                     If its profile is new, the Claude extension needs installing there: run `shell msg browser-setup`, install it and sign in to claude.ai, then try again.",
                    START_WAIT.as_secs()
                );
                std::process::exit(2);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        std::thread::sleep(SETTLE);
    }
    let Some(call) = call else { std::process::exit(0) };
    let doing = summary(&call.tool_name, &call.tool_input);
    send("browser-activity", &doing.into_iter().collect::<Vec<_>>());
    if let Some((id, draws)) = target(&call.tool_name, &call.tool_input)
        && (draws || !watching())
    {
        bring_up(id);
    }
    std::process::exit(0);
}

/// A few words on what a browser call does, for the pill. `None` for calls that change nothing
/// worth showing (listing tabs).
pub fn summary(tool: &str, input: &Value) -> Option<String> {
    let tool = tool.rsplit("__").next().unwrap_or(tool);
    let said = |i: &Value| i.get("action_summary").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    match tool {
        "navigate" => {
            let url = input.get("url").and_then(Value::as_str)?;
            Some(match url {
                "back" => "Going back".into(),
                "forward" => "Going forward".into(),
                url => format!("Opening {}", site(url)),
            })
        }
        "computer" => said(input).or_else(|| {
            Some(
                match input.get("action").and_then(Value::as_str)? {
                    "screenshot" | "zoom" => "Looking at the page",
                    "scroll" | "scroll_to" => "Scrolling",
                    "wait" => "Waiting for the page",
                    "hover" => "Pointing at something",
                    _ => return None,
                }
                .into(),
            )
        }),
        "form_input" => said(input).or_else(|| Some("Filling in a form".into())),
        "read_page" | "get_page_text" | "find" => Some("Reading the page".into()),
        "javascript_tool" => Some("Running a script on the page".into()),
        "file_upload" | "upload_image" => Some("Uploading a file".into()),
        "gif_creator" => Some("Recording".into()),
        // The last step that says something.
        "browser_batch" => input.get("actions")?.as_array()?.iter().rev().find_map(|a| summary(a.get("name")?.as_str()?, a.get("input")?)),
        _ => None,
    }
}

/// "booli.se" from "https://www.booli.se/sok?x=1".
fn site(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summaries() {
        assert_eq!(summary("mcp__claude-in-chrome__navigate", &json!({"url": "https://www.booli.se/sok?x=1"})).as_deref(), Some("Opening booli.se"));
        assert_eq!(summary("navigate", &json!({"url": "back"})).as_deref(), Some("Going back"));
        assert_eq!(summary("computer", &json!({"action": "left_click", "action_summary": "Opens the Filters menu"})).as_deref(), Some("Opens the Filters menu"));
        assert_eq!(summary("computer", &json!({"action": "screenshot"})).as_deref(), Some("Looking at the page"));
        assert_eq!(summary("computer", &json!({"action": "left_click"})), None);
        assert_eq!(summary("tabs_context_mcp", &json!({})), None);
        let batch = json!({"actions": [
            {"name": "navigate", "input": {"url": "https://example.com"}},
            {"name": "computer", "input": {"action": "screenshot"}},
            {"name": "tabs_context_mcp", "input": {}},
        ]});
        assert_eq!(summary("browser_batch", &batch).as_deref(), Some("Looking at the page"));
    }

    #[test]
    fn reads_answers() {
        let text = "Clicked at (1, 2)\n\nTab Context:\n- Executed on tabId: 635036289\n- Available tabs:\n  • tabId 635036289: \"Jobs | Anthropic\" (\"https://www.anthropic.com/careers/jobs\")\n  • tabId 635036290: \"A title: with (\\\"quotes\\\")\" (\"https://job-boards.greenhouse.io/anthropic/jobs/5\")";
        let answer = read_answer(&json!([{"type": "text", "text": text}]));
        assert_eq!(answer.acted_on, Some(635036289));
        assert_eq!(answer.tabs.get(&635036289).map(String::as_str), Some("https://www.anthropic.com/careers/jobs"));
        assert_eq!(answer.tabs.get(&635036290).map(String::as_str), Some("https://job-boards.greenhouse.io/anthropic/jobs/5"));
        assert_eq!(read_answer(&json!("nothing here")), Answer::default());
    }

    #[test]
    fn targets() {
        assert_eq!(target("mcp__claude-in-chrome__computer", &json!({"action": "screenshot", "tabId": 7})), Some((7, true)));
        assert_eq!(target("get_page_text", &json!({"tabId": 7})), Some((7, false)));
        assert_eq!(target("tabs_context_mcp", &json!({})), None);
        let batch = json!({"actions": [
            {"name": "navigate", "input": {"tabId": 1, "url": "x"}},
            {"name": "computer", "input": {"tabId": 2, "action": "screenshot"}},
        ]});
        assert_eq!(target("browser_batch", &batch), Some((2, true)));
    }

    #[test]
    fn sites() {
        assert_eq!(site("https://www.booli.se/"), "booli.se");
        assert_eq!(site("example.com/a"), "example.com");
        assert_eq!(site("https://user@host.example:8080/x"), "host.example:8080");
    }

    #[test]
    fn quotes_words() {
        let argv = vec!["chrome".to_string(), "--user-data-dir=/a b/it's".to_string()];
        assert_eq!(shell_words(&argv).unwrap(), r"'chrome' '--user-data-dir=/a b/it'\''s'");
        assert!(shell_words(&["a\"b".to_string()]).is_err());
    }

    #[test]
    fn tells_browsers_from_helpers() {
        let p = |line: &str| Proc { pid: 1, ppid: 0, line: line.into() };
        // As Chrome leaves its title: one word with spaces in it, some inside values.
        let browser = "/nix/store/x/share/google/chrome/chrome --simulate-outdated-no-au=Tue, 31 Dec 2099 --user-data-dir=/s/browser/ --class=claude-browser";
        assert!(is_browser(&p(browser), "/s/browser"));
        assert!(!is_browser(&p(browser), "/s/browser-other"));
        assert!(!is_browser(&p("/nix/store/x/share/google/chrome/chrome --type=renderer --user-data-dir=/s/browser"), "/s/browser"));
        assert!(!is_browser(&p("/nix/store/x/share/google/chrome/chrome"), "/s/browser"));
        assert!(!is_browser(&p("/bin/bash -c pgrep /nix/store/x/chrome --user-data-dir=/s/browser"), "/s/browser"));
        assert!(is_native_host(&p("/nix/store/y/bin/.claude-wrapped --chrome-native-host")));
    }
}
