//! Whether everything that should be running is, and what needs a look.

use jiff::{SignedDuration, Timestamp};

use crate::{
    downloads::Download,
    raw::{Disk, Raw, Unit, Vpn},
};

/// WireGuard shakes hands every two minutes while there's traffic, and
/// vpn-watchdog moves on after five.
const HANDSHAKE: SignedDuration = SignedDuration::from_mins(5);
/// vpn-watchdog runs every minute.
const CHECKED: SignedDuration = SignedDuration::from_mins(4);
const DISK_LOW: f64 = 0.10;
const DISK_FULL: f64 = 0.03;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Ok,
    Warning,
    Error,
}

/// One line of the health list.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    pub name: String,
    pub level: Level,
    pub text: String,
    /// More to say, for the fold-out
    pub details: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Health {
    pub vpn: Option<Check>,
    pub apps: Vec<Check>,
    pub indexers: Option<Check>,
    pub units: Vec<Check>,
    pub disks: Vec<(Check, Disk)>,
}

impl Health {
    pub fn checks(&self) -> impl Iterator<Item = &Check> {
        let disks = self.disks.iter().map(|(check, _)| check);
        let one = self.vpn.iter().chain(&self.indexers);
        one.chain(&self.apps).chain(&self.units).chain(disks)
    }

    pub fn worst(&self) -> Level {
        self.checks().map(|c| c.level).max().unwrap_or(Level::Ok)
    }
}

/// Something that won't sort itself out.
#[derive(Debug, Clone, PartialEq)]
pub struct Attention {
    pub key: String,
    pub level: Level,
    pub title: String,
    pub text: String,
}

pub fn attention(downloads: &[Download], health: &Health) -> Vec<Attention> {
    let failing = health.checks().filter(|c| c.level > Level::Ok).map(|c| Attention {
        key: format!("check-{}", c.name),
        level: c.level,
        title: c.name.clone(),
        text: c.text.clone(),
    });
    let stuck = downloads.iter().filter_map(|d| {
        Some(Attention {
            key: d.target.key(),
            level: Level::Warning,
            title: [d.title.as_str(), &d.subtitle].join(" ").trim_end().to_owned(),
            text: d.problem()?.to_owned(),
        })
    });
    let mut all: Vec<_> = failing.chain(stuck).collect();
    all.sort_by_key(|a| std::cmp::Reverse(a.level));
    all
}

pub fn health(raw: &Raw, now: Timestamp) -> Health {
    let system = &raw.system.data;
    Health {
        vpn: system.vpn.as_ref().map(|v| vpn(v, now)),
        apps: apps(raw),
        indexers: indexers(raw, now),
        units: system.units.iter().map(unit).collect(),
        disks: system.disks.iter().map(|d| (disk(d), d.clone())).collect(),
    }
}

fn vpn(vpn: &Vpn, now: Timestamp) -> Check {
    let ago = |at: Timestamp| now.duration_since(at);
    let (level, text) = if ago(vpn.checked) > CHECKED {
        (Level::Error, "Its watchdog has stopped checking it".to_owned())
    } else {
        match vpn.handshake {
            Some(at) if ago(at) < HANDSHAKE => (Level::Ok, "Connected".to_owned()),
            Some(at) => (
                Level::Error,
                format!("No contact for {} minutes: torrents are stopped", ago(at).as_mins()),
            ),
            None => (Level::Error, "Never connected: torrents are stopped".to_owned()),
        }
    };
    Check {
        name: "VPN".to_owned(),
        level,
        text,
        details: vec![format!("Server: {}", vpn.endpoint)],
    }
}

fn apps(raw: &Raw) -> Vec<Check> {
    use crate::raw::Service;
    let services = raw.services().into_iter();
    services
        .map(|(service, error)| {
            let warnings: &[_] = match service {
                Service::Sonarr => &raw.sonarr.data.health,
                Service::Radarr => &raw.radarr.data.health,
                Service::Prowlarr => &raw.prowlarr.data.health,
                _ => &[],
            };
            let warnings: Vec<_> = warnings
                .iter()
                .filter(|w| w.kind == "warning" || w.kind == "error")
                .collect();
            let (level, text) = match (error, &warnings[..]) {
                (Some(error), _) => {
                    let mut text = error.to_owned();
                    text[..1].make_ascii_uppercase();
                    (Level::Error, text)
                }
                (None, []) => (Level::Ok, "Running".to_owned()),
                (None, [one]) => (Level::Warning, one.message.clone()),
                (None, many) => (Level::Warning, format!("{} warnings", many.len())),
            };
            Check {
                name: service.name().to_owned(),
                level,
                text,
                details: warnings.iter().map(|w| w.message.clone()).collect(),
            }
        })
        .collect()
}

fn indexers(raw: &Raw, now: Timestamp) -> Option<Check> {
    let data = &raw.prowlarr.data;
    let enabled: Vec<_> = data.indexers.iter().filter(|i| i.enable).collect();
    if enabled.is_empty() {
        return None;
    }
    // Prowlarr leaves one alone for a while after it fails
    let failing = |id: i64| {
        data.statuses
            .iter()
            .any(|s| s.indexer_id == id && s.disabled_till.is_some_and(|t| t > now))
    };
    let failing: Vec<_> = enabled
        .iter()
        .filter(|i| failing(i.id))
        .map(|i| i.name.clone())
        .collect();
    let working = enabled.len() - failing.len();
    Some(Check {
        name: "Indexers".to_owned(),
        level: match (working, failing.len()) {
            (_, 0) => Level::Ok,
            (0, _) => Level::Error,
            _ => Level::Warning,
        },
        text: if failing.is_empty() {
            format!("All {working} working")
        } else {
            format!("{working} of {} working", enabled.len())
        },
        details: failing.into_iter().map(|name| format!("{name} is failing")).collect(),
    })
}

fn unit(unit: &Unit) -> Check {
    let (level, text) = match (unit.active.as_str(), unit.sub.as_str()) {
        ("failed", _) => (Level::Error, "Failed"),
        (_, "auto-restart" | "auto-restart-queued") => (Level::Error, "Keeps failing and restarting"),
        ("active", "running") => (Level::Ok, "Running"),
        ("activating", _) => (Level::Ok, if unit.service { "Starting" } else { "Running now" }),
        _ if unit.service => (Level::Error, "Stopped"),
        _ => (Level::Ok, "Did its job"),
    };
    Check {
        name: unit.name.clone(),
        level,
        text: text.to_owned(),
        details: vec![format!("systemctl status {}", unit.name)],
    }
}

fn disk(disk: &Disk) -> Check {
    let free = if disk.total > 0 {
        disk.free as f64 / disk.total as f64
    } else {
        0.0
    };
    let (level, text) = if free < DISK_FULL {
        (Level::Error, "Almost full")
    } else if free < DISK_LOW {
        (Level::Warning, "Getting full")
    } else {
        (Level::Ok, "Room left")
    };
    Check {
        name: disk.name.clone(),
        level,
        text: text.to_owned(),
        details: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn now() -> Timestamp {
        "2026-12-26T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn vpn_states() {
        let level = |handshake: Option<i64>, checked: i64| {
            let before = |mins: i64| now() - SignedDuration::from_mins(mins);
            let state = Vpn {
                handshake: handshake.map(before),
                endpoint: "se3:1637".into(),
                checked: before(checked),
            };
            vpn(&state, now()).level
        };
        assert_eq!(level(Some(1), 0), Level::Ok);
        assert_eq!(level(Some(7), 0), Level::Error);
        assert_eq!(level(None, 0), Level::Error);
        // An old good answer isn't one
        assert_eq!(level(Some(11), 10), Level::Error);
    }

    #[test]
    fn units() {
        let level = |service, active: &str, sub: &str| {
            let state = Unit {
                name: "x".into(),
                service,
                active: active.into(),
                sub: sub.into(),
                since: None,
            };
            unit(&state).level
        };
        assert_eq!(level(true, "active", "running"), Level::Ok);
        assert_eq!(level(true, "inactive", "dead"), Level::Error);
        assert_eq!(level(false, "inactive", "dead"), Level::Ok);
        assert_eq!(level(false, "active", "exited"), Level::Ok);
        assert_eq!(level(false, "failed", "failed"), Level::Error);
        assert_eq!(level(false, "activating", "auto-restart"), Level::Error);
    }

    #[test]
    fn failing_indexers() {
        let mut raw = Raw::default();
        raw.prowlarr.data.indexers = serde_json::from_value(json!([
            { "id": 1, "name": "One", "enable": true }, { "id": 2, "name": "Two", "enable": true }, { "id": 3, "name": "Off", "enable": false }
        ]))
        .unwrap();
        assert_eq!(indexers(&raw, now()).unwrap().text, "All 2 working");
        raw.prowlarr.data.statuses = serde_json::from_value(json!([
            { "indexerId": 1, "disabledTill": "2026-12-26T13:00:00Z" }, { "indexerId": 2, "disabledTill": "2026-12-26T11:00:00Z" }
        ]))
        .unwrap();
        let check = indexers(&raw, now()).unwrap();
        assert_eq!((check.level, check.text.as_str()), (Level::Warning, "1 of 2 working"));
        assert_eq!(check.details, ["One is failing"]);
    }

    #[test]
    fn an_app_that_stops_answering() {
        let mut raw = Raw::default();
        raw.sonarr.used = true;
        raw.sonarr.update(Ok(Default::default()));
        raw.sonarr_queue.update(Err("can't be reached".into()));
        let health = health(&raw, now());
        assert_eq!(health.apps[0].text, "Can't be reached");
        assert_eq!(attention(&[], &health)[0].title, "Sonarr");
        assert_eq!(raw.stale(), [crate::raw::Service::Sonarr]);
    }
}
