//! What's downloading, one row per film or season, and what's wanted but
//! wasn't found.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use crate::{
    posters::Poster,
    raw::{Raw, arr::Queued, qbittorrent::Torrent},
};

/// A download that hasn't moved for this long is stuck, not just slow.
const STALLED: SignedDuration = SignedDuration::from_mins(10);
/// How long to look for something before saying it can't be found.
pub const SEARCHING: SignedDuration = SignedDuration::from_hours(24);
/// qBittorrent's "never"
const NO_ETA: i64 = 8_640_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    Queued,
    Paused,
    Downloading,
    /// Downloaded; being moved into the library
    Importing,
}

/// Something wanted: a film, or a season of a show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Movie(i64),
    Season(i64, i64),
}

impl Target {
    /// For the page's element ids.
    pub fn key(self) -> String {
        match self {
            Self::Movie(id) => format!("movie-{id}"),
            Self::Season(id, season) => format!("series-{id}-{season}"),
        }
    }

    pub fn poster(self) -> Poster {
        match self {
            Self::Movie(id) => Poster::Radarr(id),
            Self::Season(id, _) => Poster::Sonarr(id),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub target: Target,
    pub title: String,
    /// "Season 2", or a film's year
    pub subtitle: String,
    pub stage: Stage,
    /// 0 to 1, over all its files
    pub progress: f64,
    /// Bytes a second
    pub speed: i64,
    pub eta: Option<SignedDuration>,
    pub files: Vec<File>,
}

impl Download {
    pub fn problem(&self) -> Option<&str> {
        self.files.iter().find_map(|f| f.problem.as_deref())
    }

    pub fn size(&self) -> i64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// One release being downloaded.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub release: String,
    /// "E03", "E01–E08"; empty for a film
    pub episodes: String,
    pub stage: Stage,
    pub problem: Option<String>,
    pub size: i64,
    pub progress: f64,
    pub speed: i64,
    pub eta: Option<SignedDuration>,
    /// Connected, and that the tracker knows of
    pub seeders: Option<(i64, Option<i64>)>,
    pub quality: Option<String>,
    pub client: Option<String>,
    pub indexer: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Missing {
    pub target: Target,
    pub title: String,
    pub subtitle: String,
    /// Episodes that are out but not here; 1 for a film
    pub count: i64,
    pub since: Option<Timestamp>,
}

pub fn downloads(raw: &Raw, now: Timestamp) -> Vec<Download> {
    // One release may be many queue entries: a season pack has one for each
    // episode, all with the same download id
    let mut targets: BTreeMap<Target, BTreeMap<String, Vec<&Queued>>> = BTreeMap::new();
    for entry in raw.sonarr_queue.data.iter().chain(&raw.radarr_queue.data) {
        let target = match (entry.movie_id, entry.series_id) {
            (Some(movie), _) => Target::Movie(movie),
            (_, Some(series)) => Target::Season(series, season(entry)),
            // Something in the client's folder it doesn't know
            _ => continue,
        };
        let release = entry.download_id.clone().unwrap_or_else(|| entry.id.to_string());
        targets
            .entry(target)
            .or_default()
            .entry(release)
            .or_default()
            .push(entry);
    }

    let mut downloads: Vec<_> = targets
        .into_iter()
        .map(|(target, releases)| {
            let mut files: Vec<_> = releases
                .iter()
                .map(|(id, entries)| {
                    let torrent = raw.torrents.data.iter().find(|t| t.hash.eq_ignore_ascii_case(id));
                    file(entries, torrent, now)
                })
                .collect();
            files.sort_by(|a, b| (&a.episodes, &a.release).cmp(&(&b.episodes, &b.release)));
            let (title, subtitle) = names(raw, target);
            Download {
                target,
                title: title.unwrap_or_else(|| files[0].release.clone()),
                subtitle,
                stage: files.iter().map(|f| f.stage).fold(Stage::Importing, |all, one| {
                    // Downloading as long as anything is
                    if all == Stage::Downloading || one == Stage::Downloading {
                        Stage::Downloading
                    } else {
                        all.min(one)
                    }
                }),
                progress: overall(&files),
                speed: files.iter().map(|f| f.speed).sum(),
                eta: longest(&files),
                files,
            }
        })
        .collect();
    // What's furthest along first
    downloads.sort_by(|a, b| {
        (b.stage, b.progress)
            .partial_cmp(&(a.stage, a.progress))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    downloads
}

fn season(entry: &Queued) -> i64 {
    let episode = entry.episode.as_ref().map(|e| e.season_number);
    entry.season_number.or(episode).unwrap_or_default()
}

pub fn names(raw: &Raw, target: Target) -> (Option<String>, String) {
    match target {
        Target::Movie(id) => {
            let movie = raw.radarr.data.items.iter().find(|m| m.id == id);
            let year = movie.and_then(|m| m.year).filter(|y| *y > 0);
            (
                movie.map(|m| m.title.clone()),
                year.map(|y| y.to_string()).unwrap_or_default(),
            )
        }
        Target::Season(id, season) => {
            let series = raw.sonarr.data.items.iter().find(|s| s.id == id);
            (series.map(|s| s.title.clone()), season_name(season))
        }
    }
}

pub fn season_name(season: i64) -> String {
    match season {
        0 => "Specials".to_owned(),
        n => format!("Season {n}"),
    }
}

/// By size: a season's big files count for more.
fn overall(files: &[File]) -> f64 {
    let size: i64 = files.iter().map(|f| f.size).sum();
    if size <= 0 {
        return 0.0;
    }
    files.iter().map(|f| f.progress * f.size as f64).sum::<f64>() / size as f64
}

/// None if any that's still downloading doesn't know.
fn longest(files: &[File]) -> Option<SignedDuration> {
    files
        .iter()
        .filter(|f| f.stage < Stage::Importing)
        .map(|f| f.eta)
        .collect::<Option<Vec<_>>>()?
        .into_iter()
        .max()
}

fn file(entries: &[&Queued], torrent: Option<&Torrent>, now: Timestamp) -> File {
    let first = entries[0];
    let stage = stage(first, torrent);
    // Every entry of a season pack has the whole pack's size
    let size = entries.iter().map(|e| e.size).fold(0.0, f64::max);
    let left = entries.iter().map(|e| e.sizeleft).fold(0.0, f64::max);
    let progress = match torrent {
        Some(torrent) => torrent.progress,
        None if size > 0.0 => 1.0 - left / size,
        None => 0.0,
    };
    let downloading = stage < Stage::Importing;
    File {
        release: first.title.clone().unwrap_or_default(),
        episodes: episodes(entries.iter().filter_map(|e| Some(e.episode.as_ref()?.episode_number))),
        stage,
        problem: problem(entries, torrent, stage, now),
        size: torrent.map(|t| t.size).filter(|s| *s > 0).unwrap_or(size as i64),
        progress: if downloading { progress.clamp(0.0, 1.0) } else { 1.0 },
        speed: torrent.map(|t| t.dlspeed).filter(|_| downloading).unwrap_or_default(),
        eta: match torrent {
            Some(t) => (t.eta > 0 && t.eta < NO_ETA).then(|| SignedDuration::from_secs(t.eta)),
            None => first.timeleft.as_deref().and_then(time_left),
        }
        .filter(|_| downloading),
        seeders: torrent
            .filter(|_| downloading)
            .map(|t| (t.num_seeds, (t.num_complete >= 0).then_some(t.num_complete))),
        quality: first.quality.as_ref().and_then(|q| q.quality.name.clone()),
        client: first.download_client.clone(),
        indexer: first.indexer.clone(),
    }
}

fn stage(entry: &Queued, torrent: Option<&Torrent>) -> Stage {
    match entry.tracked_download_state.as_str() {
        "importPending" | "importing" | "importBlocked" | "imported" => return Stage::Importing,
        _ => {}
    }
    match torrent.map(|t| t.state.as_str()) {
        Some("stoppedDL" | "pausedDL") => return Stage::Paused,
        Some("queuedDL" | "checkingResumeData") => return Stage::Queued,
        // Done, but Sonarr or Radarr hasn't noticed yet
        Some("uploading" | "stalledUP" | "forcedUP" | "stoppedUP" | "pausedUP" | "queuedUP" | "checkingUP") => {
            return Stage::Importing;
        }
        Some(_) => return Stage::Downloading,
        None => {}
    }
    match entry.status.as_str() {
        "paused" => Stage::Paused,
        "completed" => Stage::Importing,
        "queued" | "delay" | "downloadClientUnavailable" => Stage::Queued,
        _ => Stage::Downloading,
    }
}

fn problem(entries: &[&Queued], torrent: Option<&Torrent>, stage: Stage, now: Timestamp) -> Option<String> {
    let first = entries[0];
    match first.tracked_download_state.as_str() {
        "failed" | "failedPending" => return Some(because("The download failed", entries)),
        "importBlocked" => return Some(because("The import is blocked", entries)),
        "importPending" | "importing"
            if first.tracked_download_status != "ok" && !first.tracked_download_status.is_empty() =>
        {
            return Some(because("The import isn't going through", entries));
        }
        _ => {}
    }
    if let Some(torrent) = torrent.filter(|_| stage == Stage::Downloading) {
        match torrent.state.as_str() {
            "error" => return Some("qBittorrent stopped it with an error".to_owned()),
            "missingFiles" => return Some("Its files are gone from the disk".to_owned()),
            _ => {}
        }
        // A new torrent has no activity yet: from when it was added
        let since = Timestamp::from_second(torrent.last_activity.max(torrent.added_on)).unwrap_or(now);
        if now.duration_since(since) >= STALLED && torrent.dlspeed == 0 {
            return match torrent.state.as_str() {
                "metaDL" | "forcedMetaDL" => Some("Can't find anyone to get it from".to_owned()),
                "stalledDL" if torrent.num_seeds == 0 => Some("No seeders to download from".to_owned()),
                "stalledDL" => Some("Its seeders aren't sending anything".to_owned()),
                _ => None,
            };
        }
    }
    if first.status == "downloadClientUnavailable" {
        return Some("The download client can't be reached".to_owned());
    }
    if torrent.is_none()
        && (first.tracked_download_status == "error" || first.status == "warning" || first.status == "failed")
    {
        return Some(because("The download client reports a problem", entries));
    }
    None
}

/// With the reason Sonarr or Radarr gives, if it gives one.
fn because(what: &str, entries: &[&Queued]) -> String {
    let reason = entries.iter().find_map(|e| {
        let messages = e.status_messages.iter().flat_map(|m| &m.messages);
        messages.chain(&e.error_message).find(|m| !m.trim().is_empty())
    });
    match reason {
        Some(reason) => format!("{what}: {}", reason.trim()),
        None => what.to_owned(),
    }
}

/// "E03", "E01–E03", "E01, E04"
pub fn episodes(numbers: impl Iterator<Item = i64>) -> String {
    let mut numbers: Vec<_> = numbers.collect();
    numbers.sort_unstable();
    numbers.dedup();
    let mut runs: Vec<(i64, i64)> = Vec::new();
    for n in numbers {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == n => *last = n,
            _ => runs.push((n, n)),
        }
    }
    let runs = runs.iter().map(|(first, last)| match last - first {
        0 => format!("E{first:02}"),
        _ => format!("E{first:02}–E{last:02}"),
    });
    runs.collect::<Vec<_>>().join(", ")
}

/// .NET's "01:23:45" or "1.02:03:04"
fn time_left(text: &str) -> Option<SignedDuration> {
    let (days, clock) = match text.split_once(':')?.0.split_once('.') {
        Some((days, _)) => (days.parse::<i64>().ok()?, &text[days.len() + 1..]),
        None => (0, text),
    };
    let mut parts = clock.split(':');
    let mut next = || parts.next()?.split('.').next()?.parse::<i64>().ok();
    let (hours, minutes, seconds) = (next()?, next()?, next()?);
    let total = ((days * 24 + hours) * 60 + minutes) * 60 + seconds;
    (total > 0).then(|| SignedDuration::from_secs(total))
}

/// Wanted and out for a day or more, with nothing downloading.
pub fn missing(raw: &Raw, now: Timestamp) -> Vec<Missing> {
    let old = |since: Option<Timestamp>| since.is_none_or(|s| now.duration_since(s) >= SEARCHING);
    let queued = |target: Target| {
        let queue = raw.sonarr_queue.data.iter().chain(&raw.radarr_queue.data);
        queue.into_iter().any(|entry| match target {
            Target::Movie(id) => entry.movie_id == Some(id),
            Target::Season(id, s) => entry.series_id == Some(id) && season(entry) == s,
        })
    };

    let movies = raw
        .radarr
        .data
        .items
        .iter()
        .filter(|m| m.monitored && m.is_available && !m.has_file);
    let movies = movies.map(|m| (Target::Movie(m.id), 1, released(m).max(m.added)));
    let seasons = raw.sonarr.data.items.iter().filter(|s| s.monitored).flat_map(|series| {
        series.seasons.iter().filter(|s| s.monitored).map(|season| {
            let stats = &season.statistics;
            (
                Target::Season(series.id, season.season_number),
                stats.episode_count - stats.episode_file_count,
                stats.previous_airing.max(series.added),
            )
        })
    });

    let mut missing: Vec<_> = movies
        .chain(seasons)
        .filter(|(target, count, since)| *count > 0 && old(*since) && !queued(*target))
        .map(|(target, count, since)| {
            let (title, subtitle) = names(raw, target);
            Missing {
                target,
                title: title.unwrap_or_default(),
                subtitle,
                count,
                since,
            }
        })
        .collect();
    missing.sort_by_key(|m| std::cmp::Reverse(m.since));
    missing
}

/// When a film could be had: its first release outside cinemas.
pub fn released(movie: &crate::raw::arr::Movie) -> Option<Timestamp> {
    match (movie.digital_release, movie.physical_release) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn now() -> Timestamp {
        "2026-12-26T12:00:00Z".parse().unwrap()
    }

    fn raw(sonarr_queue: serde_json::Value, torrents: serde_json::Value) -> Raw {
        let mut raw = Raw::default();
        raw.sonarr_queue
            .update(Ok(serde_json::from_value(sonarr_queue).unwrap()));
        raw.torrents.update(Ok(serde_json::from_value(torrents).unwrap()));
        raw.sonarr.data.items = serde_json::from_value(json!([{ "id": 7, "title": "A Show" }])).unwrap();
        raw
    }

    fn pack_entry(id: i64, episode: i64) -> serde_json::Value {
        json!({
            "id": id, "seriesId": 7, "seasonNumber": 2, "downloadId": "ABC",
            "episode": { "seasonNumber": 2, "episodeNumber": episode },
            "title": "A.Show.S02", "size": 1000.0, "sizeleft": 400.0,
            "status": "downloading", "trackedDownloadState": "downloading", "trackedDownloadStatus": "ok",
            "timeleft": "01:00:00"
        })
    }

    #[test]
    fn a_season_pack_is_one_download() {
        let raw = raw(json!([pack_entry(1, 1), pack_entry(2, 2), pack_entry(3, 3)]), json!([]));
        let downloads = downloads(&raw, now());
        assert_eq!(downloads.len(), 1);
        let download = &downloads[0];
        assert_eq!(
            (download.title.as_str(), download.subtitle.as_str()),
            ("A Show", "Season 2")
        );
        assert_eq!(download.files.len(), 1);
        assert_eq!(download.files[0].episodes, "E01–E03");
        // Not three times the pack
        assert_eq!(download.size(), 1000);
        assert!((download.progress - 0.6).abs() < 1e-9);
        assert_eq!(download.eta, Some(SignedDuration::from_hours(1)));
    }

    #[test]
    fn episodes_add_up_by_size() {
        let mut one = pack_entry(1, 1);
        let mut two = pack_entry(2, 2);
        one["downloadId"] = json!("A");
        two["downloadId"] = json!("B");
        two["size"] = json!(3000.0);
        two["sizeleft"] = json!(3000.0);
        let raw = raw(json!([two, one]), json!([]));
        let download = &downloads(&raw, now())[0];
        assert_eq!(download.files.len(), 2);
        assert_eq!(download.files[0].episodes, "E01");
        assert!((download.progress - 0.15).abs() < 1e-9);
    }

    fn torrent(state: &str, minutes_quiet: i64, seeds: i64) -> serde_json::Value {
        let quiet = now().as_second() - minutes_quiet * 60;
        json!([{
            "hash": "abc", "state": state, "size": 1000, "progress": 0.25, "dlspeed": 0, "eta": 8640000,
            "num_seeds": seeds, "num_complete": 4, "added_on": quiet - 100, "last_activity": quiet
        }])
    }

    #[test]
    fn stalled_only_after_a_while() {
        let problem = |state, minutes, seeds| {
            let raw = raw(json!([pack_entry(1, 1)]), torrent(state, minutes, seeds));
            downloads(&raw, now())[0].problem().map(str::to_owned)
        };
        assert_eq!(problem("stalledDL", 3, 0), None);
        assert_eq!(problem("stalledDL", 30, 0).unwrap(), "No seeders to download from");
        assert_eq!(
            problem("stalledDL", 30, 2).unwrap(),
            "Its seeders aren't sending anything"
        );
        assert_eq!(problem("metaDL", 30, 0).unwrap(), "Can't find anyone to get it from");
    }

    #[test]
    fn the_torrent_knows_better_than_the_queue() {
        let raw = raw(json!([pack_entry(1, 1)]), torrent("downloading", 0, 3));
        let file = &downloads(&raw, now())[0].files[0];
        assert!((file.progress - 0.25).abs() < 1e-9);
        assert_eq!(file.eta, None);
        assert_eq!(file.seeders, Some((3, Some(4))));
    }

    #[test]
    fn a_blocked_import_says_why() {
        let mut entry = pack_entry(1, 1);
        entry["status"] = json!("completed");
        entry["trackedDownloadState"] = json!("importBlocked");
        entry["trackedDownloadStatus"] = json!("warning");
        entry["statusMessages"] = json!([{ "title": "x", "messages": ["Not an upgrade"] }]);
        let raw = raw(json!([entry]), json!([]));
        let download = &downloads(&raw, now())[0];
        assert_eq!(download.stage, Stage::Importing);
        assert_eq!(download.problem(), Some("The import is blocked: Not an upgrade"));
    }

    #[test]
    fn unknown_downloads_are_left_out() {
        let raw = raw(json!([{ "id": 1, "title": "whatever" }]), json!([]));
        assert!(downloads(&raw, now()).is_empty());
    }

    #[test]
    fn missing_is_out_wanted_and_not_downloading() {
        let mut raw = raw(json!([]), json!([]));
        raw.radarr.data.items = serde_json::from_value(json!([
            { "id": 1, "title": "Out", "monitored": true, "isAvailable": true, "added": "2026-12-01T00:00:00Z" },
            { "id": 2, "title": "Here", "monitored": true, "isAvailable": true, "hasFile": true },
            { "id": 3, "title": "Not out", "monitored": true, "isAvailable": false },
            { "id": 4, "title": "Just added", "monitored": true, "isAvailable": true, "added": "2026-12-26T11:00:00Z" },
            { "id": 5, "title": "Downloading", "monitored": true, "isAvailable": true, "added": "2026-12-01T00:00:00Z" },
        ]))
        .unwrap();
        raw.radarr_queue.data = serde_json::from_value(json!([{ "id": 9, "movieId": 5 }])).unwrap();
        raw.sonarr.data.items = serde_json::from_value(json!([{
            "id": 7, "title": "A Show", "monitored": true, "added": "2026-01-01T00:00:00Z",
            "seasons": [
                { "seasonNumber": 1, "monitored": true, "statistics": { "episodeCount": 8, "episodeFileCount": 8 } },
                { "seasonNumber": 2, "monitored": true, "statistics": { "episodeCount": 5, "episodeFileCount": 3 } },
                { "seasonNumber": 3, "monitored": false, "statistics": { "episodeCount": 5, "episodeFileCount": 3 } },
            ]
        }]))
        .unwrap();
        let found = missing(&raw, now());
        let found: Vec<_> = found
            .iter()
            .map(|m| (m.title.as_str(), m.subtitle.as_str(), m.count))
            .collect();
        assert_eq!(found, [("Out", "", 1), ("A Show", "Season 2", 2)]);
    }

    #[test]
    fn formats() {
        assert_eq!(episodes([4, 1, 2, 2].into_iter()), "E01–E02, E04");
        assert_eq!(time_left("1.02:03:04"), Some(SignedDuration::from_secs(93_784)));
        assert_eq!(time_left("00:00:09.5"), Some(SignedDuration::from_secs(9)));
        assert_eq!(time_left("00:00:00"), None);
        assert_eq!(time_left("soon"), None);
    }
}
