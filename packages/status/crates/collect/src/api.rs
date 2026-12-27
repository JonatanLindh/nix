//! The parts of each service's API that are used.
//!
//! Every field may be missing: a service's update shouldn't blank the page.

use std::collections::HashMap;

use jiff::Timestamp;
use serde::{Deserialize, Deserializer};

/// A time, or none if it's missing or isn't one.
fn time<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Timestamp>, D::Error> {
    let text = Option::<String>::deserialize(d)?;
    Ok(text.and_then(|t| t.parse().ok()))
}

/// The default for `null` too, not only for a missing field.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

pub mod seerr {
    use super::*;

    #[derive(Debug, Clone, Default, Deserialize)]
    pub struct Page {
        #[serde(default)]
        pub results: Vec<Request>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Request {
        pub id: i64,
        /// 1 pending, 2 approved, 3 declined, 4 failed, 5 completed
        pub status: i64,
        /// "movie" or "tv"
        #[serde(rename = "type", deserialize_with = "or_default")]
        pub kind: String,
        #[serde(rename = "is4k", deserialize_with = "or_default")]
        pub is_4k: bool,
        #[serde(deserialize_with = "time")]
        pub created_at: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub updated_at: Option<Timestamp>,
        #[serde(deserialize_with = "or_default")]
        pub seasons: Vec<Season>,
        #[serde(deserialize_with = "or_default")]
        pub media: Media,
        pub requested_by: Option<User>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Season {
        pub season_number: i64,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Media {
        pub tmdb_id: Option<i64>,
        pub tvdb_id: Option<i64>,
        /// 1 unknown, 2 pending, 3 processing, 4 partially available,
        /// 5 available, 6 blocklisted, 7 deleted
        #[serde(deserialize_with = "or_default")]
        pub status: i64,
        #[serde(rename = "status4k", deserialize_with = "or_default")]
        pub status_4k: i64,
        #[serde(deserialize_with = "time")]
        pub media_added_at: Option<Timestamp>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct User {
        pub display_name: Option<String>,
        pub jellyfin_user_id: Option<String>,
    }

    /// A film's or a show's page: films have a title, shows a name.
    #[derive(Debug, Clone, Default, PartialEq, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Details {
        #[serde(alias = "name")]
        pub title: Option<String>,
        #[serde(alias = "firstAirDate")]
        pub release_date: Option<String>,
        pub poster_path: Option<String>,
    }
}

/// Sonarr and Radarr, which share most of their API.
pub mod arr {
    use super::*;

    /// One page of a list; asked for big enough to hold all of it.
    #[derive(Debug, Clone, Deserialize)]
    pub struct Page<T> {
        #[serde(default = "Vec::new")]
        pub records: Vec<T>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Queued {
        pub id: i64,
        pub series_id: Option<i64>,
        pub movie_id: Option<i64>,
        pub episode_id: Option<i64>,
        pub season_number: Option<i64>,
        pub episode: Option<Episode>,
        pub title: Option<String>,
        #[serde(deserialize_with = "or_default")]
        pub size: f64,
        #[serde(deserialize_with = "or_default")]
        pub sizeleft: f64,
        pub timeleft: Option<String>,
        #[serde(deserialize_with = "time")]
        pub added: Option<Timestamp>,
        #[serde(deserialize_with = "or_default")]
        pub status: String,
        #[serde(deserialize_with = "or_default")]
        pub tracked_download_status: String,
        #[serde(deserialize_with = "or_default")]
        pub tracked_download_state: String,
        #[serde(deserialize_with = "or_default")]
        pub status_messages: Vec<StatusMessage>,
        pub error_message: Option<String>,
        pub download_id: Option<String>,
        pub download_client: Option<String>,
        pub indexer: Option<String>,
        pub quality: Option<Quality>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct StatusMessage {
        #[serde(deserialize_with = "or_default")]
        pub messages: Vec<String>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Quality {
        pub quality: QualityName,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct QualityName {
        pub name: Option<String>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Episode {
        pub id: i64,
        /// 0 without one
        pub episode_file_id: i64,
        pub monitored: bool,
        pub series_id: i64,
        pub season_number: i64,
        pub episode_number: i64,
        pub title: Option<String>,
        #[serde(deserialize_with = "time")]
        pub air_date_utc: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub last_search_time: Option<Timestamp>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Series {
        pub id: i64,
        #[serde(deserialize_with = "or_default")]
        pub title: String,
        pub year: Option<i64>,
        pub tvdb_id: Option<i64>,
        pub tmdb_id: Option<i64>,
        pub original_language: Option<Language>,
        #[serde(deserialize_with = "time")]
        pub added: Option<Timestamp>,
        #[serde(deserialize_with = "or_default")]
        pub seasons: Vec<Season>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Season {
        pub season_number: i64,
        #[serde(deserialize_with = "or_default")]
        pub monitored: bool,
        #[serde(deserialize_with = "or_default")]
        pub statistics: SeasonStatistics,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct SeasonStatistics {
        #[serde(deserialize_with = "time")]
        pub next_airing: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub previous_airing: Option<Timestamp>,
        pub episode_file_count: i64,
        #[serde(deserialize_with = "or_default")]
        pub size_on_disk: i64,
        /// The monitored ones that have aired
        pub episode_count: i64,
        pub total_episode_count: i64,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Movie {
        pub id: i64,
        #[serde(deserialize_with = "or_default")]
        pub title: String,
        pub year: Option<i64>,
        pub tmdb_id: Option<i64>,
        pub original_language: Option<Language>,
        #[serde(deserialize_with = "or_default")]
        pub has_file: bool,
        pub movie_file: Option<MediaFile>,
        #[serde(deserialize_with = "or_default")]
        pub is_available: bool,
        #[serde(deserialize_with = "time")]
        pub in_cinemas: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub digital_release: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub physical_release: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub added: Option<Timestamp>,
        #[serde(deserialize_with = "time")]
        pub last_search_time: Option<Timestamp>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct History {
        #[serde(deserialize_with = "time")]
        pub date: Option<Timestamp>,
        pub series_id: Option<i64>,
        pub movie_id: Option<i64>,
        pub episode: Option<Episode>,
    }

    /// Something that happened to an episode or a film, from its history.
    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Event {
        pub id: i64,
        #[serde(deserialize_with = "time")]
        pub date: Option<Timestamp>,
        /// "grabbed", "downloadFolderImported", "episodeFileDeleted", …
        #[serde(deserialize_with = "or_default")]
        pub event_type: String,
        pub download_id: Option<String>,
        pub episode_id: Option<i64>,
        #[serde(deserialize_with = "or_default")]
        pub data: EventData,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct EventData {
        pub indexer: Option<String>,
    }

    /// An episode's or a film's file.
    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct MediaFile {
        pub id: i64,
        pub size: i64,
        /// None for a film's
        pub season_number: Option<i64>,
        #[serde(deserialize_with = "time")]
        pub date_added: Option<Timestamp>,
        pub quality: Option<Quality>,
        pub media_info: Option<MediaInfo>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct MediaInfo {
        /// "DV HDR10"; empty for SDR
        pub video_dynamic_range_type: Option<String>,
    }

    /// An episode's or a film's file, with where it is.
    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct StoredFile {
        pub id: i64,
        #[serde(deserialize_with = "or_default")]
        pub path: String,
        pub size: i64,
        pub custom_format_score: Option<i64>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Language {
        /// In English
        pub name: Option<String>,
    }

    /// A downloaded file that could be imported by hand.
    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct Importable {
        #[serde(deserialize_with = "or_default")]
        pub path: String,
        pub folder_name: Option<String>,
        pub size: i64,
        pub series: Option<Series>,
        #[serde(deserialize_with = "or_default")]
        pub episodes: Vec<Episode>,
        pub movie: Option<Movie>,
        pub release_group: Option<String>,
        /// Handed back as they are
        pub quality: serde_json::Value,
        pub languages: serde_json::Value,
        #[serde(deserialize_with = "or_default")]
        pub indexer_flags: i64,
        pub release_type: Option<serde_json::Value>,
        pub custom_format_score: Option<i64>,
        #[serde(deserialize_with = "or_default")]
        pub rejections: Vec<Rejection>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Rejection {
        #[serde(deserialize_with = "or_default")]
        pub reason: String,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Command {
        pub id: i64,
        /// "queued", "started", "completed", "failed", …
        #[serde(deserialize_with = "or_default")]
        pub status: String,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Indexer {
        #[serde(deserialize_with = "or_default")]
        pub name: String,
        #[serde(deserialize_with = "or_default")]
        pub fields: Vec<Field>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Field {
        pub name: String,
        pub value: serde_json::Value,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Health {
        /// "ok", "notice", "warning" or "error"
        #[serde(rename = "type", deserialize_with = "or_default")]
        pub kind: String,
        #[serde(deserialize_with = "or_default")]
        pub message: String,
    }
}

pub mod prowlarr {
    use super::*;

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Indexer {
        pub id: i64,
        #[serde(deserialize_with = "or_default")]
        pub name: String,
        #[serde(deserialize_with = "or_default")]
        pub enable: bool,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    pub struct IndexerStatus {
        pub indexer_id: i64,
        #[serde(deserialize_with = "time")]
        pub disabled_till: Option<Timestamp>,
    }
}

pub mod qbittorrent {
    use super::*;

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default)]
    pub struct Torrent {
        pub hash: String,
        pub name: String,
        pub state: String,
        /// "one, two"
        pub tags: String,
        pub size: i64,
        /// Bytes, and seconds
        pub downloaded: i64,
        pub seeding_time: i64,
        pub progress: f64,
        /// Bytes a second
        pub dlspeed: i64,
        /// Seconds; 8640000 for never
        pub eta: i64,
        /// Seeders connected to, and that the tracker knows of (-1: unknown)
        pub num_seeds: i64,
        pub num_complete: i64,
        /// Unix times
        pub added_on: i64,
        pub last_activity: i64,
    }
}

pub mod jellyfin {
    use super::*;

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct Session {
        #[serde(deserialize_with = "or_default")]
        pub id: String,
        pub user_name: Option<String>,
        pub client: Option<String>,
        pub device_name: Option<String>,
        pub now_playing_item: Option<Item>,
        #[serde(deserialize_with = "or_default")]
        pub play_state: PlayState,
        pub transcoding_info: Option<Transcoding>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct Item {
        #[serde(deserialize_with = "or_default")]
        pub id: String,
        #[serde(deserialize_with = "or_default")]
        pub name: String,
        #[serde(rename = "Type", deserialize_with = "or_default")]
        pub kind: String,
        pub series_name: Option<String>,
        pub series_id: Option<String>,
        /// "Tvdb", "Tmdb", "Imdb"
        #[serde(deserialize_with = "or_default")]
        pub provider_ids: HashMap<String, String>,
        /// Whoever's was asked for
        pub user_data: Option<UserData>,
        pub parent_index_number: Option<i64>,
        pub index_number: Option<i64>,
        pub production_year: Option<i64>,
        pub album_artist: Option<String>,
        /// 100 ns each
        pub run_time_ticks: Option<i64>,
        #[serde(deserialize_with = "or_default")]
        pub media_streams: Vec<MediaStream>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct UserData {
        #[serde(deserialize_with = "time")]
        pub last_played_date: Option<Timestamp>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct Items {
        #[serde(deserialize_with = "or_default")]
        pub items: Vec<Item>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct User {
        pub id: String,
        pub name: String,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct MediaStream {
        #[serde(rename = "Type", deserialize_with = "or_default")]
        pub kind: String,
        pub index: i64,
        pub codec: Option<String>,
        pub width: Option<i64>,
        pub height: Option<i64>,
        pub bit_rate: Option<i64>,
        pub channels: Option<i64>,
        /// "SDR" or "HDR"
        pub video_range: Option<String>,
        /// "HDR10", "DOVIWithHDR10", …
        pub video_range_type: Option<String>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct PlayState {
        pub position_ticks: Option<i64>,
        #[serde(deserialize_with = "or_default")]
        pub is_paused: bool,
        pub audio_stream_index: Option<i64>,
        pub media_source_id: Option<String>,
        /// "DirectPlay", "DirectStream" or "Transcode"
        pub play_method: Option<String>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct Transcoding {
        pub audio_codec: Option<String>,
        pub video_codec: Option<String>,
        #[serde(deserialize_with = "or_default")]
        pub is_video_direct: bool,
        #[serde(deserialize_with = "or_default")]
        pub is_audio_direct: bool,
        pub bitrate: Option<i64>,
        pub framerate: Option<f64>,
        pub width: Option<i64>,
        pub height: Option<i64>,
        pub audio_channels: Option<i64>,
        pub hardware_acceleration_type: Option<String>,
        #[serde(deserialize_with = "reasons")]
        pub transcode_reasons: Vec<String>,
    }

    #[derive(Debug, Clone, Default, Deserialize)]
    #[serde(default, rename_all = "PascalCase")]
    pub struct LogFile {
        #[serde(deserialize_with = "or_default")]
        pub name: String,
        #[serde(deserialize_with = "time")]
        pub date_created: Option<Timestamp>,
    }

    /// A list, or as older versions have it "A, B".
    fn reasons<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Reasons {
            List(Vec<String>),
            Text(String),
            Other(serde::de::IgnoredAny),
        }
        Ok(match Reasons::deserialize(d)? {
            Reasons::List(list) => list,
            Reasons::Text(text) => text.split(',').map(|r| r.trim().to_owned()).collect(),
            Reasons::Other(_) => Vec::new(),
        })
    }
}
