//! What the pages show, collected from the services.
//!
//! [`Collector::start`] polls each service on its own ([`poll`]), keeps the
//! latest answers ([`raw::Raw`]) and builds a [`Snapshot`] of them whenever
//! something changed. Building it is plain functions of the answers
//! ([`requests`], [`downloads`], [`streams`], [`health`]), which is where the
//! logic and its tests are.
//!
//! Nothing here knows about the web framework.

mod api;
pub mod choose;
mod config;
pub mod downloads;
pub mod health;
mod http;
pub mod media;
mod poll;
mod posters;
pub mod raw;
pub mod removal;
mod remove;
pub mod requests;
pub mod storage;
pub mod streams;
mod system;

pub use config::{Config, Removals};
pub use poll::Collector;
pub use posters::{Poster, PosterImage};
pub use remove::write_whole;
pub use remove::{Done, Part, Proposal, Refusal, Standing, Subject, User, Want};

/// Everything the pages show, at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// False until every service has been asked once.
    pub ready: bool,
    pub requests: Vec<requests::Request>,
    pub recent: Vec<requests::Recent>,
    pub downloads: Vec<downloads::Download>,
    /// Wanted and out, but nothing found to download.
    pub missing: Vec<downloads::Missing>,
    pub attention: Vec<health::Attention>,
    pub streams: Vec<streams::Stream>,
    pub health: health::Health,
    /// What people asked to have deleted
    pub wishes: Vec<requests::Wished>,
    /// Torrents that go once they've seeded
    pub outgoing: Vec<removal::Outgoing>,
    pub storage: storage::Storage,
    /// The services whose last answer was an error: what's shown of them is
    /// from before.
    pub stale: Vec<raw::Service>,
}

impl Snapshot {
    pub fn is_stale(&self, service: raw::Service) -> bool {
        self.stale.contains(&service)
    }

    pub fn build(raw: &raw::Raw, now: jiff::Timestamp) -> Self {
        let downloads = downloads::downloads(raw, now);
        let missing = downloads::missing(raw, now);
        let health = health::health(raw, now);
        Self {
            ready: raw.asked_all(),
            requests: requests::requests(raw, now),
            recent: requests::recent(raw),
            attention: health::attention(&downloads, &health),
            downloads,
            missing,
            streams: streams::streams(raw),
            health,
            wishes: requests::wishes(raw),
            outgoing: removal::outgoing(&raw.torrents.data, now),
            storage: storage::storage(raw),
            stale: raw.stale(),
        }
    }
}
