//! This machine: systemd's units, the disks, and the VPN's last handshake.

use std::{collections::HashMap, path::Path};

use jiff::Timestamp;
use tokio::{fs, process::Command};

use crate::{
    config::Config,
    raw::{Disk, System, Unit, Vpn},
};

pub async fn system(config: &Config) -> Result<System, String> {
    Ok(System {
        units: units(config).await?,
        disks: config
            .disks
            .iter()
            .filter_map(|(name, path)| disk(name, path))
            .collect(),
        vpn: match &config.vpn_file {
            Some(file) => Some(vpn(file).await),
            None => None,
        },
    })
}

async fn units(config: &Config) -> Result<Vec<Unit>, String> {
    let names: Vec<_> = config.services.iter().chain(&config.jobs).collect();
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let output = Command::new("systemctl")
        .args([
            "show",
            "--timestamp=unix",
            "--property=Id,ActiveState,SubState,StateChangeTimestamp",
            "--",
        ])
        .args(names.iter().map(|n| format!("{n}.service")))
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| format!("systemctl: {e}"))?;
    if !output.status.success() {
        return Err("systemctl can't ask systemd".to_owned());
    }
    let mut units = parse_units(&String::from_utf8_lossy(&output.stdout));
    for unit in &mut units {
        unit.service = config.services.contains(&unit.name);
    }
    Ok(units)
}

/// Properties as `Key=value`, with an empty line between units.
fn parse_units(text: &str) -> Vec<Unit> {
    let blocks = text.split("\n\n").map(|block| {
        block
            .lines()
            .filter_map(|l| l.split_once('='))
            .collect::<HashMap<_, _>>()
    });
    blocks
        .filter_map(|unit| {
            let get = |key: &str| unit.get(key).copied().unwrap_or_default();
            Some(Unit {
                name: unit.get("Id")?.trim_end_matches(".service").to_owned(),
                service: false,
                active: get("ActiveState").to_owned(),
                sub: get("SubState").to_owned(),
                since: seconds(get("StateChangeTimestamp").trim_start_matches('@')),
            })
        })
        .collect()
}

fn seconds(text: &str) -> Option<Timestamp> {
    let seconds = text.trim().parse().ok().filter(|s| *s > 0)?;
    Timestamp::from_second(seconds).ok()
}

/// None when it isn't mounted, say.
fn disk(name: &str, path: &Path) -> Option<Disk> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(Disk {
        name: name.to_owned(),
        total: stat.f_blocks * stat.f_frsize,
        // What's left for others than root
        free: stat.f_bavail * stat.f_frsize,
    })
}

/// "handshake endpoint", the handshake 0 before the first; when it was
/// checked is the file's own time.
async fn vpn(file: &Path) -> Vpn {
    let text = fs::read_to_string(file).await.unwrap_or_default();
    let mut words = text.split_whitespace();
    let modified = fs::metadata(file).await.ok().and_then(|m| m.modified().ok());
    Vpn {
        handshake: words.next().and_then(seconds),
        endpoint: words.next().unwrap_or("unknown").to_owned(),
        checked: modified
            .and_then(|t| t.try_into().ok())
            .unwrap_or(Timestamp::UNIX_EPOCH),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_from_systemctl() {
        let units = parse_units(
            "Id=sonarr.service\nActiveState=active\nSubState=running\nStateChangeTimestamp=@1766740000\n\nId=recyclarr.service\nActiveState=inactive\nSubState=dead\nStateChangeTimestamp=\n",
        );
        assert_eq!(units.len(), 2);
        assert_eq!((units[0].name.as_str(), units[0].sub.as_str()), ("sonarr", "running"));
        assert_eq!(units[0].since, Timestamp::from_second(1_766_740_000).ok());
        assert_eq!(units[1].since, None);
    }
}
