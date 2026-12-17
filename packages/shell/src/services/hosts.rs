//! Hosts pinned to the bar (`$XDG_CONFIG_HOME/shell/hosts.json`, written by the nix config;
//! `SHELL_HOSTS` points elsewhere): your own machines and phone, each a Tailscale peer, maybe
//! wakeable (Wake-on-LAN sent by the router) and maybe a KDE Connect phone.
//!
//! ```json
//! {"hosts": [
//!   {"name": "desktop", "peer": "desktop", "icon": "desktop",
//!    "wake": {"ssh": "router", "interface": "br-lan", "mac": "a0:ad:9f:7d:e4:04"}},
//!   {"name": "phone", "peer": "pixel-7-pro", "icon": "phone", "kdeconnect": "<device id>"}
//! ]}
//! ```
//!
//! What the bar shows of them is the Tailscale state (online, address), the phones' KDE Connect
//! state, and [`Busy`]: what the shell is doing for each (waking it, sending to it). This
//! module keeps the busy part and does the work: waking, sending files, opening a terminal or
//! the file manager on it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Deserialize;

use super::kdeconnect::{self, Phones};
use super::tailscale;

/// How long a woken host has to show up on the tailnet.
const WAKE_TIMEOUT: Duration = Duration::from_secs(150);
/// How often to look while waiting.
const WAKE_POLL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Host {
    /// What the shell calls it, and what `shell msg wake/send/host` take.
    pub name: String,
    /// Its Tailscale name (MagicDNS label).
    pub peer: String,
    /// "desktop", "laptop", "phone", or any shell icon.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub wake: Option<Wake>,
    /// KDE Connect device id: a phone.
    #[serde(default)]
    pub kdeconnect: Option<String>,
    /// ssh destination for the terminal and files (default: the peer name).
    #[serde(default)]
    pub ssh: Option<String>,
}

impl Host {
    pub fn icon(&self) -> &str {
        match self.icon.as_deref() {
            Some("desktop") => "monitor",
            Some(other) => other,
            None if self.is_phone() => "phone",
            None => "monitor",
        }
    }

    pub fn is_phone(&self) -> bool {
        self.kdeconnect.is_some()
    }

    pub fn ssh(&self) -> &str {
        self.ssh.as_deref().unwrap_or(&self.peer)
    }
}

/// Wake-on-LAN, sent from a machine on the host's LAN (the router) over ssh.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Wake {
    /// ssh destination of the machine that sends the packet.
    pub ssh: String,
    /// Its interface on the host's LAN (etherwake's `-i`).
    #[serde(default)]
    pub interface: Option<String>,
    pub mac: String,
}

impl Wake {
    /// The ssh command line: etherwake on OpenWrt.
    pub fn argv(&self) -> Vec<String> {
        let mut remote = String::from("etherwake");
        if let Some(i) = &self.interface {
            remote.push_str(&format!(" -i {i}"));
        }
        remote.push(' ');
        remote.push_str(&self.mac);
        ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", &self.ssh, &remote].map(String::from).to_vec()
    }
}

#[derive(Deserialize)]
struct File {
    hosts: Vec<Host>,
}

fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SHELL_HOSTS") {
        return path.into();
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"));
    config.join("shell/hosts.json")
}

fn parse(json: &str) -> anyhow::Result<Vec<Host>> {
    let file: File = serde_json::from_str(json)?;
    let mut seen = std::collections::HashSet::new();
    Ok(file.hosts.into_iter().filter(|h| !h.name.is_empty() && seen.insert(h.name.clone())).collect())
}

/// The pinned hosts, read once at start. A missing file pins nothing.
pub fn pinned() -> &'static [Host] {
    static HOSTS: LazyLock<Vec<Host>> = LazyLock::new(|| {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            Ok(json) => parse(&json).unwrap_or_else(|e| {
                eprintln!("hosts: {}: {e:#}", path.display());
                Vec::new()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                eprintln!("hosts: {}: {e}", path.display());
                Vec::new()
            }
        }
    });
    &HOSTS
}

pub fn find(name: &str) -> Option<&'static Host> {
    pinned().iter().find(|h| h.name == name)
}

/// What the shell is doing for a host.
#[derive(Debug, Clone, PartialEq)]
pub enum Busy {
    /// The packet went out; waiting for it to come online.
    Waking,
    /// Files on their way (and, for a sleeping host, waiting for it to wake first).
    Sending(usize),
}

/// Everything about the hosts that isn't config: pushed to the bars and host panels whole.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Live {
    pub busy: HashMap<String, Busy>,
    /// The last failure per host, until the next thing done for it.
    pub failed: HashMap<String, String>,
    pub phones: Phones,
    /// The last Tailscale state.
    pub ts: tailscale::State,
}

impl Live {
    /// The pinned hosts to show: all but this machine.
    pub fn shown(&self) -> impl Iterator<Item = &'static Host> + '_ {
        let me = self.ts.me.as_ref().map(|m| m.name.as_str());
        pinned().iter().filter(move |h| Some(h.peer.as_str()) != me)
    }

    pub fn peer(&self, host: &Host) -> Option<&tailscale::Peer> {
        self.ts.peers.iter().find(|p| p.node.name == host.peer)
    }

    pub fn online(&self, host: &Host) -> bool {
        self.peer(host).is_some_and(|p| p.online)
    }

    pub fn phone(&self, host: &Host) -> Option<&kdeconnect::Phone> {
        host.kdeconnect.as_ref().and_then(|id| self.phones.get(id))
    }

    /// A phone KDE Connect can reach and is paired with.
    pub fn connected(&self, host: &Host) -> bool {
        self.phone(host).is_some_and(|p| p.reachable && p.paired)
    }

    /// One line on how it is: "Online", "Waking…", "Offline · seen 3 h ago".
    pub fn status(&self, host: &Host) -> String {
        match self.busy.get(&host.name) {
            Some(Busy::Waking) => return "Waking…".into(),
            Some(Busy::Sending(n)) => return format!("Sending {}…", plural(*n, "file")),
            None => {}
        }
        if self.online(host) || self.connected(host) {
            return "Online".into();
        }
        match self.peer(host).and_then(|p| p.last_seen) {
            Some(seen) => format!("Offline · seen {}", ago(seen)),
            None if self.ts.available => "Offline".into(),
            None => "Tailscale isn't running".into(),
        }
    }
}

pub fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// "just now", "5 min ago", "3 h ago", "2 days ago".
pub fn ago(when: chrono::DateTime<chrono::Utc>) -> String {
    let secs = (chrono::Utc::now() - when).num_seconds().max(0);
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86400 => format!("{} h ago", secs / 3600),
        _ => plural((secs / 86400) as usize, "day") + " ago",
    }
}

static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static SINK: OnceLock<Box<dyn Fn(Live) + Send + Sync>> = OnceLock::new();

/// Starts the phones' watch; every change to [`Live`] goes to `sink`.
pub fn start(sink: impl Fn(Live) + Send + Sync + 'static) {
    if SINK.set(Box::new(sink)).is_err() {
        return;
    }
    let ids: Vec<String> = pinned().iter().filter_map(|h| h.kdeconnect.clone()).collect();
    crate::runtime::forward(kdeconnect::watch(ids), |phones| change(|l| l.phones = phones));
}

/// A new Tailscale state (from the shell's watch).
pub fn tailscale(ts: tailscale::State) {
    change(|l| l.ts = ts);
}

fn change(f: impl FnOnce(&mut Live)) {
    let live = {
        let mut guard = LIVE.lock().unwrap();
        let live = guard.get_or_insert_with(Live::default);
        let before = live.clone();
        f(live);
        if *live == before {
            return;
        }
        live.clone()
    };
    if let Some(sink) = SINK.get() {
        sink(live);
    }
}

pub fn live() -> Live {
    LIVE.lock().unwrap().clone().unwrap_or_default()
}

fn set_busy(name: &str, busy: Option<Busy>) {
    change(|l| {
        match busy {
            Some(b) => l.busy.insert(name.to_string(), b),
            None => l.busy.remove(name),
        };
    });
}

fn fail(name: &str, message: String) {
    eprintln!("hosts: {name}: {message}");
    change(|l| {
        l.busy.remove(name);
        l.failed.insert(name.to_string(), message);
    });
}

fn clear_failure(name: &str) {
    change(|l| {
        l.failed.remove(name);
    });
}

async fn notify(title: String, body: String) {
    super::spawn("notify-send", &["-a", "Hosts", "-i", "network-workgroup", &title, &body]).await;
}

/// Runs `argv`, failing with its last line of stderr.
async fn exec(argv: &[String]) -> anyhow::Result<()> {
    let [program, args @ ..] = argv else { anyhow::bail!("nothing to run") };
    let out = tokio::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("{program}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    anyhow::bail!("{program}: {}", if line.is_empty() { out.status.to_string() } else { line.to_string() })
}

/// Waits for `host` to come online on the tailnet; whether it did in time.
async fn until_online(host: &Host) -> bool {
    let start = Instant::now();
    while start.elapsed() < WAKE_TIMEOUT {
        if live().online(host) {
            return true;
        }
        tailscale::refresh();
        tokio::time::sleep(WAKE_POLL).await;
    }
    live().online(host)
}

/// Sends the Wake-on-LAN packet for `host`, then waits for it to come up and says so.
pub async fn wake(name: String) {
    let Some(host) = find(&name) else { return eprintln!("hosts: no host {name:?}") };
    let Some(wake) = &host.wake else { return fail(&name, "Can't be woken (no wake in hosts.json)".into()) };
    if live().online(host) {
        return;
    }
    clear_failure(&name);
    set_busy(&name, Some(Busy::Waking));
    if let Err(e) = exec(&wake.argv()).await {
        let message = format!("Couldn't send the wake packet: {e:#}");
        fail(&name, message.clone());
        return notify(format!("{name} didn't wake"), message).await;
    }
    if until_online(host).await {
        set_busy(&name, None);
        notify(format!("{name} is awake"), "It's on the tailnet now".into()).await;
    } else {
        let message = format!("Not on the tailnet after {} s", WAKE_TIMEOUT.as_secs());
        fail(&name, message.clone());
        notify(format!("{name} didn't wake"), message).await;
    }
}

/// Sends `files` to `host`: a connected phone by KDE Connect, anything else by Taildrop (where
/// the shell on the other end puts them on its shelf). A sleeping host that can be woken is
/// woken first.
pub async fn send(name: String, files: Vec<String>) {
    let Some(host) = find(&name) else { return eprintln!("hosts: no host {name:?}") };
    let files: Vec<String> = files.into_iter().filter(|f| !f.is_empty()).collect();
    if files.is_empty() {
        return;
    }
    let count = files.len();
    clear_failure(&name);
    if live().connected(host) {
        set_busy(&name, Some(Busy::Sending(count)));
        let urls = files.iter().map(|f| file_url(f)).collect();
        let id = host.kdeconnect.clone().unwrap_or_default();
        return match kdeconnect::share(id, urls).await {
            Ok(()) => {
                set_busy(&name, None);
                notify(format!("Sent to {name}"), plural(count, "file")).await;
            }
            Err(e) => {
                fail(&name, format!("{e:#}"));
                notify(format!("Couldn't send to {name}"), format!("{e:#}")).await;
            }
        };
    }
    if !live().online(host) {
        if host.wake.is_none() {
            let message = format!("{name} is offline");
            fail(&name, message.clone());
            return notify(format!("Couldn't send to {name}"), message).await;
        }
        set_busy(&name, Some(Busy::Waking));
        if let Err(e) = exec(&host.wake.as_ref().expect("checked").argv()).await {
            let message = format!("{name} is asleep and the wake packet failed: {e:#}");
            fail(&name, message.clone());
            return notify(format!("Couldn't send to {name}"), message).await;
        }
        if !until_online(host).await {
            let message = format!("{name} didn't wake to take the files");
            fail(&name, message.clone());
            return notify(format!("Couldn't send to {name}"), message).await;
        }
    }
    set_busy(&name, Some(Busy::Sending(count)));
    let mut argv: Vec<String> = vec!["tailscale".into(), "file".into(), "cp".into()];
    argv.extend(files);
    argv.push(format!("{}:", host.peer));
    match exec(&argv).await {
        Ok(()) => {
            set_busy(&name, None);
            notify(format!("Sent to {name}"), plural(count, "file")).await;
        }
        Err(e) => {
            fail(&name, format!("{e:#}"));
            notify(format!("Couldn't send to {name}"), format!("{e:#}")).await;
        }
    }
}

/// A `file://` URL for a path, percent-encoding what a URL can't hold.
fn file_url(path: &str) -> String {
    if path.contains("://") {
        return path.to_string();
    }
    let mut url = String::from("file://");
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// A phone action by name ("ping", "ring", "clipboard", "browse", "pair"), with a failure shown
/// on the host.
pub async fn phone(name: String, action: &'static str) {
    let Some(id) = find(&name).and_then(|h| h.kdeconnect.clone()) else { return };
    clear_failure(&name);
    let result = match action {
        "ping" => kdeconnect::ping(id).await,
        "ring" => kdeconnect::ring(id).await,
        "clipboard" => kdeconnect::send_clipboard(id).await,
        "browse" => kdeconnect::browse(id).await,
        "pair" => kdeconnect::pair(id).await,
        other => Err(anyhow::anyhow!("no phone action {other:?}")),
    };
    if let Err(e) = result {
        fail(&name, format!("{e:#}"));
    }
}

/// A terminal with ssh to the host.
pub fn terminal(host: &Host) {
    crate::ui::launch(&["uwsm-app", "--", "ghostty", "-e", "ssh", host.ssh()]);
}

/// The host's files in the file manager (KIO's sftp).
pub fn files(host: &Host) {
    let url = format!("sftp://{}/", host.ssh());
    crate::ui::launch(&["uwsm-app", "--", "xdg-open", &url]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_config() {
        let hosts = parse(
            r#"{"hosts": [
                {"name": "desktop", "peer": "desktop", "icon": "desktop",
                 "wake": {"ssh": "router", "interface": "br-lan", "mac": "a0:ad:9f:7d:e4:04"}},
                {"name": "phone", "peer": "pixel", "kdeconnect": "abc"},
                {"name": "phone", "peer": "again"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].icon(), "monitor");
        assert_eq!(hosts[1].icon(), "phone");
        assert!(hosts[1].is_phone());
        assert_eq!(
            hosts[0].wake.as_ref().unwrap().argv(),
            ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", "router", "etherwake -i br-lan a0:ad:9f:7d:e4:04"]
        );
    }

    #[test]
    fn file_urls() {
        assert_eq!(file_url("/home/a b/ä.txt"), "file:///home/a%20b/%C3%A4.txt");
        assert_eq!(file_url("https://x.org"), "https://x.org");
    }
}
