//! The services' latest answers, as they gave them.

use std::collections::HashMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

pub use crate::api::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Seerr,
    Sonarr,
    Radarr,
    Prowlarr,
    Qbittorrent,
    Jellyfin,
}

impl Service {
    pub fn name(self) -> &'static str {
        match self {
            Self::Seerr => "Seerr",
            Self::Sonarr => "Sonarr",
            Self::Radarr => "Radarr",
            Self::Prowlarr => "Prowlarr",
            Self::Qbittorrent => "qBittorrent",
            Self::Jellyfin => "Jellyfin",
        }
    }
}

/// One thing asked of a service: the last good answer, and what went wrong
/// since, if anything did.
#[derive(Debug, Clone)]
pub struct Answer<T> {
    pub data: T,
    pub error: Option<String>,
    pub asked: bool,
    /// The service is set up at all.
    pub used: bool,
}

impl<T: Default> Default for Answer<T> {
    fn default() -> Self {
        Self {
            data: T::default(),
            error: None,
            asked: false,
            used: false,
        }
    }
}

impl<T> Answer<T> {
    /// There's no good answer to go by, though there should be.
    pub fn used_but_unknown(&self) -> bool {
        self.error.is_some() || self.used && !self.asked
    }

    pub fn update(&mut self, answer: Result<T, String>) {
        self.asked = true;
        match answer {
            Ok(data) => {
                self.data = data;
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Raw {
    pub seerr: Answer<Vec<seerr::Request>>,
    /// By kind ("movie", "tv") and TMDB id
    pub details: HashMap<(String, i64), seerr::Details>,
    pub sonarr_queue: Answer<Vec<arr::Queued>>,
    /// Monitored, aired and without a file; asked for along with the queue
    pub sonarr_missing: Vec<arr::Episode>,
    pub sonarr: Answer<Library<arr::Series>>,
    /// By series
    pub sonarr_files: HashMap<i64, Vec<arr::MediaFile>>,
    pub radarr_queue: Answer<Vec<arr::Queued>>,
    /// Monitored and without a file, out or not
    pub radarr_missing: Vec<arr::Movie>,
    pub radarr: Answer<Library<arr::Movie>>,
    pub prowlarr: Answer<Indexers>,
    pub torrents: Answer<Vec<qbittorrent::Torrent>>,
    pub sessions: Answer<Vec<jellyfin::Session>>,
    /// Whether a session's video is being tone mapped, by session id, from
    /// its ffmpeg command; none where that couldn't be told
    pub tonemaps: HashMap<String, Option<bool>>,
    pub watching: Answer<Watching>,
    pub system: Answer<System>,
    /// What people asked to have deleted, from this app's own file
    pub wishes: Vec<Wish>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    /// Seerr's id
    pub request: i64,
    /// None for a film
    pub season: Option<i64>,
    pub by: String,
    pub at: Timestamp,
}

/// Who watched what, from Jellyfin.
#[derive(Debug, Clone, Default)]
pub struct Watching {
    /// Every film and show there
    pub library: Vec<jellyfin::Item>,
    /// By name: the films and episodes they watched, or started to
    pub people: Vec<(String, Vec<jellyfin::Item>)>,
}

#[derive(Debug, Clone)]
pub struct Library<T> {
    pub items: Vec<T>,
    /// Imports of the last weeks, newest first
    pub imports: Vec<arr::History>,
    pub health: Vec<arr::Health>,
}

impl<T> Default for Library<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            imports: Vec::new(),
            health: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Indexers {
    pub indexers: Vec<prowlarr::Indexer>,
    pub statuses: Vec<prowlarr::IndexerStatus>,
    pub health: Vec<arr::Health>,
}

#[derive(Debug, Clone, Default)]
pub struct System {
    pub units: Vec<Unit>,
    pub disks: Vec<Disk>,
    pub vpn: Option<Vpn>,
}

#[derive(Debug, Clone, Default)]
pub struct Unit {
    pub name: String,
    /// It should be running, rather than run now and then
    pub service: bool,
    pub active: String,
    pub sub: String,
    pub since: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub name: String,
    pub total: u64,
    pub free: u64,
}

/// What vpn-watchdog last wrote.
#[derive(Debug, Clone, PartialEq)]
pub struct Vpn {
    pub handshake: Option<Timestamp>,
    pub endpoint: String,
    pub checked: Timestamp,
}

impl Raw {
    /// Each service, whether it's used, and what's wrong with it.
    pub fn services(&self) -> Vec<(Service, Option<&str>)> {
        fn error(answers: [Option<&String>; 2]) -> Option<&str> {
            answers.into_iter().flatten().next().map(String::as_str)
        }
        [
            (
                Service::Seerr,
                self.seerr.used,
                error([self.seerr.error.as_ref(), None]),
            ),
            (
                Service::Sonarr,
                self.sonarr.used,
                error([self.sonarr_queue.error.as_ref(), self.sonarr.error.as_ref()]),
            ),
            (
                Service::Radarr,
                self.radarr.used,
                error([self.radarr_queue.error.as_ref(), self.radarr.error.as_ref()]),
            ),
            (
                Service::Prowlarr,
                self.prowlarr.used,
                error([self.prowlarr.error.as_ref(), None]),
            ),
            (
                Service::Qbittorrent,
                self.torrents.used,
                error([self.torrents.error.as_ref(), None]),
            ),
            (
                Service::Jellyfin,
                self.sessions.used,
                error([self.sessions.error.as_ref(), None]),
            ),
        ]
        .into_iter()
        .filter(|(_, used, _)| *used)
        .map(|(service, _, error)| (service, error))
        .collect()
    }

    pub fn stale(&self) -> Vec<Service> {
        let services = self.services().into_iter();
        services.filter(|(_, e)| e.is_some()).map(|(s, _)| s).collect()
    }

    pub fn asked_all(&self) -> bool {
        [
            (self.seerr.used, self.seerr.asked),
            (self.sonarr.used, self.sonarr.asked && self.sonarr_queue.asked),
            (self.radarr.used, self.radarr.asked && self.radarr_queue.asked),
            (self.prowlarr.used, self.prowlarr.asked),
            (self.torrents.used, self.torrents.asked),
            (self.sessions.used, self.sessions.asked),
            (self.system.used, self.system.asked),
        ]
        .iter()
        .all(|(used, asked)| !used || *asked)
    }
}
