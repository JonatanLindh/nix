//! Where the services are, from the environment.

use std::{env, fs, path::PathBuf};

/// A service's address and API key.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub url: String,
    pub key: String,
}

/// Every service is optional: one that isn't set isn't shown.
///
/// - `<SERVICE>_URL`, and its key in the file `<SERVICE>_KEY_FILE`, or in
///   `<service>-api-key` in systemd's `$CREDENTIALS_DIRECTORY`
/// - `STATUS_SERVICES`, `STATUS_JOBS`: systemd units, by spaces: services
///   should be running, jobs only not have failed
/// - `STATUS_DISKS`: `name=path`, by spaces
/// - `STATUS_REMOVALS`: "on", "list" (say what would go, and change nothing)
///   or "off"; and systemd's `$STATE_DIRECTORY`, for what people asked to have
///   deleted
/// - `STATUS_VPN_FILE`: what vpn-watchdog writes (services/arr)
#[derive(Debug, Clone, Default)]
pub struct Config {
    pub seerr: Option<Endpoint>,
    pub sonarr: Option<Endpoint>,
    pub radarr: Option<Endpoint>,
    pub prowlarr: Option<Endpoint>,
    pub qbittorrent: Option<Endpoint>,
    pub jellyfin: Option<Endpoint>,
    pub services: Vec<String>,
    pub jobs: Vec<String>,
    pub disks: Vec<(String, PathBuf)>,
    pub vpn_file: Option<PathBuf>,
    pub removals: Removals,
    pub state: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Removals {
    #[default]
    Off,
    /// Say what would go, and change nothing
    List,
    On,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Ok(Self {
            seerr: endpoint("seerr")?,
            sonarr: endpoint("sonarr")?,
            radarr: endpoint("radarr")?,
            prowlarr: endpoint("prowlarr")?,
            qbittorrent: endpoint("qbittorrent")?,
            jellyfin: endpoint("jellyfin")?,
            services: words("STATUS_SERVICES"),
            jobs: words("STATUS_JOBS"),
            disks: words("STATUS_DISKS")
                .iter()
                .filter_map(|d| d.split_once('='))
                .map(|(name, path)| (name.to_owned(), path.into()))
                .collect(),
            vpn_file: env::var_os("STATUS_VPN_FILE").map(Into::into),
            removals: match env::var("STATUS_REMOVALS").as_deref() {
                Ok("on") => Removals::On,
                Ok("list") => Removals::List,
                Ok("off" | "") | Err(_) => Removals::Off,
                Ok(other) => return Err(format!("STATUS_REMOVALS is on, list or off, not {other}")),
            },
            state: env::var_os("STATE_DIRECTORY").map(Into::into),
        })
    }
}

fn words(name: &str) -> Vec<String> {
    let value = env::var(name).unwrap_or_default();
    value.split_whitespace().map(str::to_owned).collect()
}

fn endpoint(service: &str) -> Result<Option<Endpoint>, String> {
    let upper = service.to_uppercase();
    let Ok(url) = env::var(format!("{upper}_URL")) else {
        return Ok(None);
    };
    let file = env::var_os(format!("{upper}_KEY_FILE"))
        .map(PathBuf::from)
        .or_else(|| {
            let dir = env::var_os("CREDENTIALS_DIRECTORY")?;
            Some(PathBuf::from(dir).join(format!("{service}-api-key")))
        })
        .ok_or_else(|| format!("{upper}_URL is set, but not {upper}_KEY_FILE"))?;
    let key = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(Endpoint {
        url: url.trim_end_matches('/').to_owned(),
        key: key.trim().to_owned(),
    }))
}
