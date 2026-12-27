//! What's downloading, one row per film or season, and what's wanted but
//! wasn't found.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use crate::{
    choose::{App, is_no_upgrade},
    posters::Poster,
    raw::{Raw, arr::Queued, qbittorrent::Torrent},
};

/// A download that hasn't moved for this long is stuck, not just slow.
const STALLED: SignedDuration = SignedDuration::from_mins(10);
/// How long to look for something before saying it can't be found.
pub const SEARCHING: SignedDuration = SignedDuration::from_hours(24);
/// What a search found is in the queue by now.
const GRABBED: SignedDuration = SignedDuration::from_mins(5);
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

/// Which download there's a choice about: see [`crate::choose`].
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub app: App,
    pub download: String,
}

/// One release being downloaded.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub release: String,
    /// "E03", "E01–E08"; empty for a film
    pub episodes: String,
    pub episode_numbers: Vec<i64>,
    pub stage: Stage,
    pub problem: Option<String>,
    /// It's here, but what was here before is preferred: someone may choose
    pub choice: Option<Choice>,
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
    /// "E01–E03, E05"; empty for a film
    pub episodes: String,
    /// How many episodes that is; 1 for a film
    pub count: usize,
    /// When it came out, or was added if that was later
    pub since: Option<Timestamp>,
    /// When it was last searched for, since it came out
    pub searched: Option<Timestamp>,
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
    let numbers = entries.iter().filter_map(|e| Some(e.episode.as_ref()?.episode_number));
    let episode_numbers: Vec<_> = numbers.collect();
    File {
        release: first.title.clone().unwrap_or_default(),
        episodes: episodes(episode_numbers.iter().copied()),
        episode_numbers,
        stage,
        problem: problem(entries, torrent, stage, now),
        choice: choice(entries),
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

/// Only of one episode or film: of a pack, some may be better and some not.
fn choice(entries: &[&Queued]) -> Option<Choice> {
    let [entry] = entries else { return None };
    let mut reasons = entry.status_messages.iter().flat_map(|m| &m.messages).peekable();
    reasons.peek()?;
    if entry.tracked_download_state != "importBlocked" || !reasons.all(|r| is_no_upgrade(r)) {
        return None;
    }
    let app = if entry.movie_id.is_some() {
        App::Radarr
    } else {
        App::Sonarr
    };
    let download = entry.download_id.clone()?;
    Some(Choice { app, download })
}

fn problem(entries: &[&Queued], torrent: Option<&Torrent>, stage: Stage, now: Timestamp) -> Option<String> {
    let first = entries[0];
    match first.tracked_download_state.as_str() {
        "failed" | "failedPending" => return Some(because("The download failed", entries)),
        "importBlocked" if let Some(choice) = choice(entries) => {
            let app = choice.app.name();
            return Some(format!("{app} prefers the copy that's already here"));
        }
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

/// Wanted and out, with nothing downloading: as soon as a search came up
/// empty, or after a day if there was none.
pub fn missing(raw: &Raw, now: Timestamp) -> Vec<Missing> {
    let not_found = |out: Option<Timestamp>, searched: Option<Timestamp>| {
        searched.is_some_and(|at| now.duration_since(at) >= GRABBED)
            || out.is_none_or(|at| now.duration_since(at) >= SEARCHING)
    };
    // Searches from before it was out don't count
    let since_out = |out: Option<Timestamp>, searched: Option<Timestamp>| searched.filter(|at| Some(*at) >= out);

    let queue = &raw.radarr_queue.data;
    let movies = raw.radarr_missing.iter().filter_map(|movie| {
        let out = released(movie);
        let searched = since_out(out, movie.last_search_time);
        let since = out.max(movie.added);
        let queued = queue.iter().any(|q| q.movie_id == Some(movie.id));
        let year = movie.year.filter(|y| *y > 0);
        (movie.is_available && !queued && not_found(since, searched)).then(|| Missing {
            target: Target::Movie(movie.id),
            title: movie.title.clone(),
            subtitle: year.map(|y| y.to_string()).unwrap_or_default(),
            episodes: String::new(),
            count: 1,
            since,
            searched,
        })
    });

    let queue = &raw.sonarr_queue.data;
    let mut seasons: BTreeMap<Target, Vec<_>> = BTreeMap::new();
    for episode in &raw.sonarr_missing {
        let series = raw.sonarr.data.items.iter().find(|s| s.id == episode.series_id);
        let searched = since_out(episode.air_date_utc, episode.last_search_time);
        let since = episode.air_date_utc.max(series.and_then(|s| s.added));
        let queued = queue.iter().any(|q| {
            let number = q.episode.as_ref().map(|e| e.episode_number);
            q.series_id == Some(episode.series_id)
                && season(q) == episode.season_number
                && number.is_none_or(|n| n == episode.episode_number)
        });
        if !queued && not_found(since, searched) {
            let target = Target::Season(episode.series_id, episode.season_number);
            let missing = seasons.entry(target).or_default();
            missing.push((episode.episode_number, since, searched));
        }
    }
    let seasons = seasons.into_iter().map(|(target, missing)| {
        let (title, subtitle) = names(raw, target);
        Missing {
            target,
            title: title.unwrap_or_default(),
            subtitle,
            episodes: episodes(missing.iter().map(|(number, ..)| *number)),
            count: missing.len(),
            since: missing.iter().filter_map(|(_, since, _)| *since).max(),
            searched: missing.iter().filter_map(|(.., searched)| *searched).max(),
        }
    });

    let mut missing: Vec<_> = movies.chain(seasons).collect();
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
    fn a_choice_only_when_it_is_no_upgrade() {
        const LOWER: &str = "Not a Custom Format upgrade for existing episode file(s). New: [A] (1) do not …";
        let blocked = |messages: &[&str], episodes: std::ops::Range<i64>| {
            let entries = episodes.map(|n| {
                let mut entry = pack_entry(n, n);
                entry["trackedDownloadState"] = json!("importBlocked");
                entry["statusMessages"] =
                    json!([{ "title": "Not all of it", "messages": [] }, { "messages": messages }]);
                entry
            });
            let raw = raw(entries.collect(), json!([]));
            downloads(&raw, now())[0].files[0].clone()
        };
        let file = blocked(&[LOWER], 1..2);
        let choice = Choice {
            app: App::Sonarr,
            download: "ABC".into(),
        };
        assert_eq!(file.choice, Some(choice));
        assert_eq!(
            file.problem.as_deref(),
            Some("Sonarr prefers the copy that's already here")
        );
        assert_eq!(blocked(&[LOWER, "Sample"], 1..2).choice, None);
        assert_eq!(blocked(&[], 1..2).choice, None);
        assert_eq!(blocked(&[LOWER], 1..4).choice, None);
    }

    #[test]
    fn unknown_downloads_are_left_out() {
        let raw = raw(json!([{ "id": 1, "title": "whatever" }]), json!([]));
        assert!(downloads(&raw, now()).is_empty());
    }

    #[test]
    fn missing_films() {
        let mut raw = raw(json!([]), json!([]));
        let film = |id: i64, title: &str, more: serde_json::Value| {
            let mut film = json!({ "id": id, "title": title, "isAvailable": true, "added": "2026-12-26T10:00:00Z" });
            film.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            film
        };
        raw.radarr_missing = serde_json::from_value(json!([
            film(1, "Added long ago", json!({ "added": "2026-12-01T00:00:00Z" })),
            film(2, "Searched for", json!({ "lastSearchTime": "2026-12-26T10:01:00Z" })),
            film(3, "Being searched for", json!({})),
            film(
                4,
                "Just searched for",
                json!({ "lastSearchTime": "2026-12-26T11:59:00Z" })
            ),
            film(
                5,
                "Not out",
                json!({ "isAvailable": false, "added": "2026-12-01T00:00:00Z" })
            ),
            film(6, "Downloading", json!({ "added": "2026-12-01T00:00:00Z" })),
            film(
                7,
                "Searched for too early",
                json!({
                    "lastSearchTime": "2026-12-20T00:00:00Z", "digitalRelease": "2026-12-26T00:00:00Z"
                })
            ),
        ]))
        .unwrap();
        raw.radarr_queue.data = serde_json::from_value(json!([{ "id": 9, "movieId": 6 }])).unwrap();
        let found = missing(&raw, now());
        let found: Vec<_> = found.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(found, ["Searched for", "Added long ago"]);
    }

    #[test]
    fn missing_episodes_of_a_season_that_is_downloading() {
        // Added two hours ago; the search found only some of it
        let mut raw = raw(json!([pack_entry(1, 4), pack_entry(2, 7)]), json!([]));
        raw.sonarr.data.items[0].added = "2026-12-26T10:00:00Z".parse().ok();
        let episode = |number: i64| {
            json!({ "seriesId": 7, "seasonNumber": 2, "episodeNumber": number,
                "airDateUtc": "2012-04-02T01:00:00Z", "lastSearchTime": "2026-12-26T10:02:00Z" })
        };
        raw.sonarr_missing = serde_json::from_value((1..=8).map(episode).collect()).unwrap();
        let found = missing(&raw, now());
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].title.as_str(), found[0].subtitle.as_str()),
            ("A Show", "Season 2")
        );
        assert_eq!(found[0].episodes, "E01–E03, E05–E06, E08");
        assert_eq!(found[0].searched, "2026-12-26T10:02:00Z".parse().ok());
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
