//! Ports exposed to the LAN, forwarded to another host (usually a Tailscale device only this
//! machine can reach): the network panel's "Exposed to LAN".
//!
//! Each forward is an instance of the system's `lan-expose@<lan port>:<host>:<port>.service`
//! (graphical/shell.nix), which opens the port in the firewall and runs socat while it's up, and
//! closes it again when it stops. polkit lets the user start and stop those units, and nothing
//! else, without a password. Nothing is enabled, so forwards last until stopped or a reboot.
//!
//! The units are listed every [`POLL`], and again after each command.

use std::time::Duration;

use futures::SinkExt;
use futures::channel::mpsc::Sender;
use serde::Deserialize;
use tokio::sync::Notify;

const PREFIX: &str = "lan-expose@";
const POLL: Duration = Duration::from_secs(15);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forward {
    /// The port opened on the LAN.
    pub port: u16,
    /// Where it goes.
    pub host: String,
    pub target_port: u16,
    pub status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Starting,
    Stopping,
    /// socat exited: most likely the port was taken.
    Failed,
}

impl Forward {
    pub fn new(port: u16, host: impl Into<String>, target_port: u16) -> Self {
        Self {
            port,
            host: host.into(),
            target_port,
            status: Status::Starting,
        }
    }

    pub fn unit(&self) -> String {
        format!("{PREFIX}{}:{}:{}.service", self.port, self.host, self.target_port)
    }

    /// Reads a unit name back; `None` for anything that isn't a forward.
    fn from_unit(unit: &str, active: &str) -> Option<Self> {
        let instance = unit.strip_prefix(PREFIX)?.strip_suffix(".service")?;
        let (port, rest) = instance.split_once(':')?;
        let (host, target_port) = rest.rsplit_once(':')?;
        let status = match active {
            "active" | "reloading" => Status::Running,
            "activating" => Status::Starting,
            "deactivating" => Status::Stopping,
            "failed" => Status::Failed,
            _ => return None,
        };
        Some(Self {
            port: port.parse().ok()?,
            host: valid_host(host).then(|| host.to_string())?,
            target_port: target_port.parse().ok()?,
            status,
        })
    }
}

/// What the unit accepts as a host (its script checks the same): a name or an IPv4 address.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// "100.1.2.3:8096" or "jellyfin:8096" → host and port.
pub fn parse_target(target: &str) -> Option<(String, u16)> {
    let (host, port) = target.trim().rsplit_once(':')?;
    let port: u16 = port.trim().parse().ok().filter(|&p| p > 0)?;
    let host = host.trim();
    valid_host(host).then(|| (host.to_string(), port))
}

/// Asks for a fresh list (a command finished, the panel opened).
static POKE: Notify = Notify::const_new();

pub fn refresh() {
    POKE.notify_one();
}

/// The forwards, each time they change.
pub fn watch() -> futures::channel::mpsc::Receiver<Vec<Forward>> {
    crate::runtime::stream(4, run)
}

async fn run(mut out: Sender<Vec<Forward>>) {
    let mut last = None;
    let mut poll = tokio::time::interval(POLL);
    loop {
        tokio::select! {
            _ = poll.tick() => {}
            () = POKE.notified() => {}
        }
        let Some(forwards) = list().await else { continue };
        if last.as_ref() != Some(&forwards) {
            last = Some(forwards.clone());
            if out.send(forwards).await.is_err() {
                break;
            }
        }
    }
}

#[derive(Deserialize)]
struct Unit {
    unit: String,
    active: String,
}

async fn list() -> Option<Vec<Forward>> {
    let out = tokio::process::Command::new("systemctl")
        .args(["list-units", "--all", "--output=json", "--no-pager"])
        .arg(format!("{PREFIX}*"))
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .inspect_err(|e| eprintln!("lan-expose: systemctl: {e}"))
        .ok()?;
    parse(&out.stdout)
}

fn parse(json: &[u8]) -> Option<Vec<Forward>> {
    let units: Vec<Unit> = serde_json::from_slice(json)
        .inspect_err(|e| eprintln!("lan-expose: systemctl's list: {e}"))
        .ok()?;
    let mut forwards: Vec<Forward> = units
        .iter()
        .filter_map(|u| Forward::from_unit(&u.unit, &u.active))
        .collect();
    forwards.sort_by_key(|f| f.port);
    Some(forwards)
}

/// Opens the port and starts forwarding it.
pub async fn start(forward: Forward) -> Result<(), String> {
    let result = systemctl(&["start", &forward.unit()]).await;
    refresh();
    // socat only fails once it's running (the port is taken, say): look again in a moment.
    tokio::time::sleep(Duration::from_millis(800)).await;
    refresh();
    result
}

/// Stops forwarding and closes the port; a failed one is forgotten.
pub async fn stop(forward: Forward) -> Result<(), String> {
    let unit = forward.unit();
    let result = if forward.status == Status::Failed {
        systemctl(&["reset-failed", &unit]).await
    } else {
        systemctl(&["stop", &unit]).await
    };
    refresh();
    result
}

/// `systemctl <args>`, never asking for a password (polkit allows these). The error is its last
/// line of output.
async fn systemctl(args: &[&str]) -> Result<(), String> {
    let child = tokio::process::Command::new("systemctl")
        .arg("--no-ask-password")
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(COMMAND_TIMEOUT, child)
        .await
        .map_err(|_| "systemctl timed out".to_string())?
        .map_err(|e| format!("couldn't run systemctl: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    eprintln!("lan-expose: systemctl {}: {stderr}", args.join(" "));
    Err(stderr
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .map_or_else(|| "systemctl failed".to_string(), str::to_string))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_units() {
        let json = br#"[
            {"unit":"lan-expose@8096:100.110.60.46:8096.service","load":"loaded","active":"active","sub":"running","description":""},
            {"unit":"lan-expose@80:media-box:8080.service","load":"loaded","active":"failed","sub":"failed","description":""},
            {"unit":"lan-expose@9000:x.service","load":"loaded","active":"active","sub":"running","description":""},
            {"unit":"lan-expose@1:a:2.service","load":"loaded","active":"inactive","sub":"dead","description":""}
        ]"#;
        let forwards = parse(json).unwrap();
        assert_eq!(
            forwards,
            [
                Forward {
                    status: Status::Failed,
                    ..Forward::new(80, "media-box", 8080)
                },
                Forward {
                    status: Status::Running,
                    ..Forward::new(8096, "100.110.60.46", 8096)
                },
            ]
        );
        assert_eq!(
            forwards[1].unit(),
            "lan-expose@8096:100.110.60.46:8096.service"
        );
    }

    #[test]
    fn parses_targets() {
        assert_eq!(
            parse_target(" 100.1.2.3:8096 "),
            Some(("100.1.2.3".into(), 8096))
        );
        assert_eq!(parse_target("jelly-fin:80"), Some(("jelly-fin".into(), 80)));
        assert_eq!(parse_target("box"), None);
        assert_eq!(parse_target("box:0"), None);
        assert_eq!(parse_target("box:99999"), None);
        assert_eq!(parse_target("-x:80"), None);
        assert_eq!(parse_target("a b:80"), None);
        assert_eq!(parse_target("a/b:80"), None);
    }
}
