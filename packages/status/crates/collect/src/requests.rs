//! What people asked for and how it's going, in the family's words.

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use crate::{
    Part,
    downloads::{self, Download, File, Missing, SEARCHING, Stage, Target},
    posters::Poster,
    raw::{Raw, arr, seerr},
};

/// How long a request that's done, or was turned down, stays on the page.
const DONE: SignedDuration = SignedDuration::from_hours(24 * 14);

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: i64,
    pub title: String,
    /// "2024", "Season 2", "Seasons 1–3"
    pub subtitle: String,
    pub by: Option<String>,
    pub at: Option<Timestamp>,
    pub poster: Option<Poster>,
    pub progress: Progress,
    /// Of a show: episodes that are here, of those that are out
    pub episodes: Option<(i64, i64)>,
    pub details: Details,
    /// Whoever asked: their id in Jellyfin
    pub owner: Option<String>,
    /// All of it at once; a show's seasons have their own
    pub removable: Removable,
}

/// What may be done to be rid of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removable {
    No,
    /// It's on its way, or only asked for
    Cancel,
    /// It's here
    Delete,
    /// Someone asked for that
    Wished,
}

/// Something someone asked to have deleted.
#[derive(Debug, Clone, PartialEq)]
pub struct Wished {
    pub request: i64,
    pub part: Part,
    pub title: String,
    pub subtitle: String,
    pub by: String,
    pub at: Timestamp,
}

/// What there's more to say of a request.
#[derive(Debug, Clone, PartialEq)]
pub enum Details {
    None,
    /// Of a film that's neither here nor downloading
    Film {
        cinemas: Option<Timestamp>,
        /// To stream or buy
        home: Option<Timestamp>,
        searched: Option<Timestamp>,
    },
    /// The seasons asked for
    Show(Vec<Season>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Season {
    pub number: i64,
    pub removable: Removable,
    pub name: String,
    /// Episodes that are here, of those that are out
    pub here: i64,
    pub out: i64,
    /// "E04–E08", and how it's going with them
    pub coming: Option<(String, Progress)>,
    pub stuck: Option<String>,
    /// "E01–E03", and when they were last searched for
    pub missing: Option<(String, Option<Timestamp>)>,
    pub next: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    WaitingForApproval,
    Declined,
    /// Removed again before all of it was here
    Cancelled,
    /// Not out yet, and no telling when
    NotOut,
    /// A film that's in cinemas, with no date for when it can be had at home
    InCinemas,
    /// When a film can be streamed or bought
    OutAtHome(Timestamp),
    /// When a show, or the seasons asked for, starts
    FirstEpisode(Timestamp),
    Searching,
    /// Searched for and not found, or out for a day or more; that many
    /// episodes of it, if some of it is here
    NotFound(Option<usize>),
    Downloading {
        progress: f64,
        eta: Option<SignedDuration>,
    },
    /// Downloaded; being moved into the library
    AlmostReady,
    /// Someone has to look at it
    Stuck,
    /// Everything that's out is here, and there's more to come
    UpToDate(Option<Timestamp>),
    Ready,
}

impl Progress {
    pub fn is_done(&self) -> bool {
        matches!(self, Self::Ready | Self::UpToDate(_) | Self::Declined | Self::Cancelled)
    }
}

/// Splits off what isn't out yet, the soonest first.
pub fn split_upcoming(requests: &[Request]) -> (Vec<&Request>, Vec<&Request>) {
    let (mut upcoming, others): (Vec<_>, Vec<_>) = requests.iter().partition(|r| {
        matches!(
            r.progress,
            Progress::NotOut | Progress::InCinemas | Progress::OutAtHome(_) | Progress::FirstEpisode(_)
        )
    });
    // Without a date, what's in cinemas is closest, and then what gets there first
    upcoming.sort_by_key(|r| {
        let cinemas = match r.details {
            Details::Film { cinemas, .. } => cinemas,
            _ => None,
        };
        match r.progress {
            Progress::OutAtHome(at) | Progress::FirstEpisode(at) => (0, Some(at)),
            Progress::InCinemas => (1, cinemas),
            _ if cinemas.is_some() => (2, cinemas),
            _ => (3, None),
        }
    });
    (upcoming, others)
}

/// A film or a season's episodes that were just added to the library.
#[derive(Debug, Clone, PartialEq)]
pub struct Recent {
    pub target: Target,
    pub title: String,
    pub subtitle: String,
    pub at: Timestamp,
}

pub fn requests(raw: &Raw, now: Timestamp) -> Vec<Request> {
    let downloads = downloads::downloads(raw, now);
    let missing = downloads::missing(raw, now);
    let mut requests: Vec<_> = raw
        .seerr
        .data
        .iter()
        .filter_map(|request| {
            let progress_and_episodes = match request.status {
                1 => (Progress::WaitingForApproval, None),
                3 => (Progress::Declined, None),
                _ if request.kind == "tv" => show(raw, request, &downloads, &missing, now),
                _ => (movie(raw, request, &downloads, &missing, now), None),
            };
            let (progress, episodes) = progress_and_episodes;
            let changed = request
                .media
                .media_added_at
                .max(request.updated_at)
                .max(request.created_at);
            if progress.is_done() && changed.is_none_or(|at| now.duration_since(at) > DONE) {
                return None;
            }
            let details = request
                .media
                .tmdb_id
                .and_then(|id| raw.details.get(&(request.kind.clone(), id)))
                .cloned()
                .unwrap_or_default();
            Some(Request {
                id: request.id,
                title: title(raw, request),
                subtitle: if request.kind == "tv" {
                    let numbers = || request.seasons.iter().map(|s| s.season_number);
                    let left = seasons(numbers().filter(|n| !is_cancelled(raw, request, *n)));
                    if left.is_empty() { seasons(numbers()) } else { left }
                } else {
                    let date = details.release_date.unwrap_or_default();
                    date.split('-').next().unwrap_or_default().to_owned()
                },
                by: request.requested_by.as_ref().and_then(name),
                owner: request.requested_by.as_ref().and_then(|u| u.jellyfin_user_id.clone()),
                removable: removable(raw, request, &progress),
                at: request.created_at,
                poster: library_poster(raw, request).or_else(|| Poster::tmdb(details.poster_path.as_deref()?)),
                details: details_of(raw, request, &progress, &downloads, &missing, now),
                progress,
                episodes,
            })
        })
        .collect();
    // What's under way first, then the newest
    requests.sort_by(|a, b| {
        (a.progress.is_done(), std::cmp::Reverse(a.at)).cmp(&(b.progress.is_done(), std::cmp::Reverse(b.at)))
    });
    requests
}

/// Sonarr's or Radarr's own, once they have it.
fn library_poster(raw: &Raw, request: &seerr::Request) -> Option<Poster> {
    if request.kind == "tv" {
        find_series(raw, request).map(|s| Poster::Sonarr(s.id))
    } else {
        find_movie(raw, request).map(|m| Poster::Radarr(m.id))
    }
}

fn find_movie<'a>(raw: &'a Raw, request: &seerr::Request) -> Option<&'a arr::Movie> {
    let id = request.media.tmdb_id?;
    raw.radarr.data.items.iter().find(|m| m.tmdb_id == Some(id))
}

pub(crate) fn title(raw: &Raw, request: &seerr::Request) -> String {
    let details = request
        .media
        .tmdb_id
        .and_then(|id| raw.details.get(&(request.kind.clone(), id)));
    let title = details.and_then(|d| d.title.clone());
    title.unwrap_or_else(|| "Something new".to_owned())
}

/// All of it at once: a film, or a show Sonarr doesn't have.
fn removable(raw: &Raw, request: &seerr::Request, progress: &Progress) -> Removable {
    if matches!(progress, Progress::Declined | Progress::Cancelled) {
        return Removable::No;
    }
    if *progress == Progress::WaitingForApproval {
        return Removable::Cancel;
    }
    let is_known = if request.kind == "tv" {
        if find_series(raw, request).is_some() {
            return Removable::No;
        }
        false
    } else {
        find_movie(raw, request).is_some()
    };
    match progress {
        // From elsewhere: Radarr can't delete it
        Progress::Ready if !is_known => Removable::No,
        Progress::Ready if is_wished(raw, request, None) => Removable::Wished,
        Progress::Ready => Removable::Delete,
        _ => Removable::Cancel,
    }
}

fn is_wished(raw: &Raw, request: &seerr::Request, season: Option<i64>) -> bool {
    raw.wishes.iter().any(|w| (w.request, w.season) == (request.id, season))
}

/// A season that isn't wanted any more, with nothing of it here.
fn is_cancelled(raw: &Raw, request: &seerr::Request, number: i64) -> bool {
    let season = find_series(raw, request).and_then(|s| s.seasons.iter().find(|s| s.season_number == number));
    season.is_some_and(|s| !s.monitored && s.statistics.episode_file_count == 0)
}

/// What people asked to have deleted, of what's still there.
pub fn wishes(raw: &Raw) -> Vec<Wished> {
    let wishes = raw.wishes.iter().filter_map(|wish| {
        let request = raw.seerr.data.iter().find(|r| r.id == wish.request)?;
        if wish.season.is_some_and(|n| is_cancelled(raw, request, n)) {
            return None;
        }
        Some(Wished {
            request: wish.request,
            part: wish.season.map_or(Part::All, Part::Season),
            title: title(raw, request),
            subtitle: wish.season.map(downloads::season_name).unwrap_or_default(),
            by: wish.by.clone(),
            at: wish.at,
        })
    });
    wishes.collect()
}

pub(crate) fn is_same_series(series: &arr::Series, request: &seerr::Request) -> bool {
    let media = &request.media;
    let same = |ours: Option<i64>, theirs: Option<i64>| ours.is_some_and(|id| id > 0) && ours == theirs;
    same(series.tvdb_id, media.tvdb_id) || same(series.tmdb_id, media.tmdb_id)
}

fn find_series<'a>(raw: &'a Raw, request: &seerr::Request) -> Option<&'a arr::Series> {
    raw.sonarr.data.items.iter().find(|s| is_same_series(s, request))
}

/// Seerr falls back to the e-mail address, which isn't for everyone to see.
pub(crate) fn name(user: &seerr::User) -> Option<String> {
    let name = user.display_name.as_deref()?.trim();
    let name = name.split('@').next().unwrap_or_default();
    (!name.is_empty()).then(|| name.to_owned())
}

/// Seerr's own word that it's there: also for what came from elsewhere.
fn available(request: &seerr::Request) -> bool {
    let status = if request.is_4k {
        request.media.status_4k
    } else {
        request.media.status
    };
    status == 5
}

fn details_of(
    raw: &Raw,
    request: &seerr::Request,
    progress: &Progress,
    all: &[Download],
    missing: &[Missing],
    now: Timestamp,
) -> Details {
    if matches!(
        progress,
        Progress::WaitingForApproval | Progress::Declined | Progress::Cancelled
    ) {
        return Details::None;
    }
    if request.kind != "tv" {
        // Once it's downloading, its dates don't matter
        let waiting = matches!(
            progress,
            Progress::NotOut
                | Progress::InCinemas
                | Progress::OutAtHome(_)
                | Progress::Searching
                | Progress::NotFound(_)
        );
        return match find_movie(raw, request) {
            Some(movie) if waiting => Details::Film {
                cinemas: movie.in_cinemas,
                home: downloads::released(movie),
                searched: movie.last_search_time,
            },
            _ => Details::None,
        };
    }
    let Some(series) = find_series(raw, request) else {
        return Details::None;
    };
    let wanted =
        |number: i64| request.seasons.iter().any(|s| s.season_number == number) && !is_cancelled(raw, request, number);
    let mut seasons: Vec<_> = series.seasons.iter().filter(|s| wanted(s.season_number)).collect();
    // Specials (0) last
    seasons.sort_by_key(|s| (s.season_number == 0, s.season_number));
    let seasons = seasons.into_iter().map(|season| {
        let target = Target::Season(series.id, season.season_number);
        let files = all.iter().filter(|d| d.target == target).flat_map(|d| &d.files);
        let (stuck, fine): (Vec<_>, Vec<_>) = files.partition(|f| f.problem.is_some());
        let names = |files: &[&File]| {
            let numbers = files.iter().flat_map(|f| &f.episode_numbers);
            downloads::episodes(numbers.copied())
        };
        let (stuck, coming) = (names(&stuck), (names(&fine), downloading(fine.into_iter())));
        let missing = missing.iter().find(|m| m.target == target);
        let stats = &season.statistics;
        let number = season.season_number;
        Season {
            number,
            removable: if stats.episode_count == 0 || stats.episode_file_count < stats.episode_count {
                Removable::Cancel
            } else if is_wished(raw, request, Some(number)) {
                Removable::Wished
            } else {
                Removable::Delete
            },
            name: downloads::season_name(season.season_number),
            here: stats.episode_file_count.min(stats.episode_count),
            out: stats.episode_count,
            coming: coming.1.map(|progress| (coming.0, progress)),
            stuck: (!stuck.is_empty()).then_some(stuck),
            missing: missing.map(|m| (m.episodes.clone(), m.searched)),
            next: stats.next_airing.filter(|at| *at > now),
        }
    });
    Details::Show(seasons.collect())
}

fn movie(raw: &Raw, request: &seerr::Request, all: &[Download], missing: &[Missing], now: Timestamp) -> Progress {
    let Some(movie) = find_movie(raw, request) else {
        return if available(request) {
            Progress::Ready
        } else {
            searching(request.created_at, now)
        };
    };
    if let Some(progress) = downloading(
        all.iter()
            .filter(|d| d.target == Target::Movie(movie.id))
            .flat_map(|d| &d.files),
    ) {
        // An upgrade of what's already here isn't news
        if !movie.has_file {
            return progress;
        }
    }
    if movie.has_file || available(request) {
        Progress::Ready
    } else if !movie.is_available {
        match downloads::released(movie).filter(|at| *at > now) {
            Some(at) => Progress::OutAtHome(at),
            None if movie.in_cinemas.is_some_and(|at| at <= now) => Progress::InCinemas,
            None => Progress::NotOut,
        }
    } else if missing.iter().any(|m| m.target == Target::Movie(movie.id)) {
        Progress::NotFound(None)
    } else {
        searching(request.created_at.max(downloads::released(movie)), now)
    }
}

fn show(
    raw: &Raw,
    request: &seerr::Request,
    all: &[Download],
    missing: &[Missing],
    now: Timestamp,
) -> (Progress, Option<(i64, i64)>) {
    let Some(series) = find_series(raw, request) else {
        let progress = if available(request) {
            Progress::Ready
        } else {
            searching(request.created_at, now)
        };
        return (progress, None);
    };
    let asked = |number: i64| request.seasons.iter().any(|s| s.season_number == number);
    let wanted = |number: i64| asked(number) && !is_cancelled(raw, request, number);
    let seasons: Vec<_> = series.seasons.iter().filter(|s| wanted(s.season_number)).collect();
    if seasons.is_empty() && series.seasons.iter().any(|s| asked(s.season_number)) {
        return (Progress::Cancelled, None);
    }
    let sum =
        |of: fn(&crate::raw::arr::SeasonStatistics) -> i64| seasons.iter().map(|s| of(&s.statistics)).sum::<i64>();
    let out = sum(|s| s.episode_count);
    let here = sum(|s| s.episode_file_count).min(out);
    let to_come = sum(|s| s.total_episode_count) > out;
    let next = seasons
        .iter()
        .filter_map(|s| s.statistics.next_airing)
        .filter(|at| *at > now)
        .min();
    let aired = seasons.iter().filter_map(|s| s.statistics.previous_airing).max();
    let episodes = (out > 0).then_some((here, out));

    let ours = |target: Target| matches!(target, Target::Season(id, s) if id == series.id && wanted(s));
    let mine = all.iter().filter(|d| ours(d.target)).flat_map(|d| &d.files);
    let not_found: usize = missing.iter().filter(|m| ours(m.target)).map(|m| m.count).sum();
    let progress = if out > 0 && here >= out {
        if to_come && next.is_some() {
            Progress::UpToDate(next)
        } else {
            Progress::Ready
        }
    } else if let Some(progress) = downloading(mine) {
        progress
    } else if out == 0 {
        // Nothing aired, or Sonarr is still reading up on it
        if next.is_some() || to_come && aired.is_none() {
            next.map_or(Progress::NotOut, Progress::FirstEpisode)
        } else {
            searching(request.created_at, now)
        }
    } else if not_found > 0 {
        Progress::NotFound((here > 0).then_some(not_found))
    } else {
        searching(request.created_at.max(aired), now)
    };
    (progress, episodes)
}

fn searching(since: Option<Timestamp>, now: Timestamp) -> Progress {
    match since {
        Some(since) if now.duration_since(since) >= SEARCHING => Progress::NotFound(None),
        _ => Progress::Searching,
    }
}

/// How the downloads for one request are going, all together.
fn downloading<'a>(files: impl Iterator<Item = &'a File>) -> Option<Progress> {
    let files: Vec<&File> = files.collect();
    if files.is_empty() {
        return None;
    }
    let (stuck, fine): (Vec<&File>, Vec<&File>) = files.iter().partition(|f| f.problem.is_some());
    // Some of it still moving is progress, whatever the rest does
    if fine.is_empty() && !stuck.is_empty() {
        return Some(Progress::Stuck);
    }
    if fine.iter().all(|f| f.stage == Stage::Importing) {
        return Some(Progress::AlmostReady);
    }
    let size: i64 = files.iter().map(|f| f.size).sum();
    let done: f64 = files.iter().map(|f| f.progress * f.size as f64).sum();
    let left = fine.iter().filter(|f| f.stage < Stage::Importing).map(|f| f.eta);
    Some(Progress::Downloading {
        progress: if size > 0 { done / size as f64 } else { 0.0 },
        eta: if stuck.is_empty() {
            left.collect::<Option<Vec<_>>>().and_then(|e| e.into_iter().max())
        } else {
            None
        },
    })
}

/// "Season 2", "Seasons 1–3", "Seasons 1, 4"
fn seasons(numbers: impl Iterator<Item = i64>) -> String {
    let mut numbers: Vec<_> = numbers.collect();
    numbers.sort_unstable();
    numbers.dedup();
    match numbers[..] {
        [] => String::new(),
        [one] => downloads::season_name(one),
        [first, .., last] if last - first + 1 == numbers.len() as i64 => format!("Seasons {first}–{last}"),
        _ => {
            let numbers: Vec<_> = numbers.iter().map(i64::to_string).collect();
            format!("Seasons {}", numbers.join(", "))
        }
    }
}

pub fn recent(raw: &Raw) -> Vec<Recent> {
    let mut targets: BTreeMap<Target, (Timestamp, Vec<i64>)> = BTreeMap::new();
    for import in raw.sonarr.data.imports.iter().chain(&raw.radarr.data.imports) {
        let Some(at) = import.date else { continue };
        let target = match (import.movie_id, import.series_id, &import.episode) {
            (Some(movie), _, _) => Target::Movie(movie),
            (_, Some(series), Some(episode)) => Target::Season(series, episode.season_number),
            _ => continue,
        };
        let (latest, episodes) = targets.entry(target).or_insert((at, Vec::new()));
        *latest = at.max(*latest);
        episodes.extend(import.episode.as_ref().map(|e| e.episode_number));
    }
    let mut recent: Vec<_> = targets
        .into_iter()
        .filter_map(|(target, (at, episodes))| {
            // Deleted since, if there's no title
            let (title, subtitle) = downloads::names(raw, target);
            let episodes = downloads::episodes(episodes.into_iter());
            Some(Recent {
                target,
                title: title?,
                subtitle: if episodes.is_empty() {
                    subtitle
                } else {
                    format!("{subtitle} · {episodes}")
                },
                at,
            })
        })
        .collect();
    recent.sort_by_key(|r| std::cmp::Reverse(r.at));
    recent.truncate(12);
    recent
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn now() -> Timestamp {
        "2026-12-26T12:00:00Z".parse().unwrap()
    }

    fn movie_request(status: i64, media_status: i64) -> Value {
        json!({
            "id": 1, "type": "movie", "status": status, "createdAt": "2026-12-26T10:00:00Z",
            "media": { "tmdbId": 11, "status": media_status },
            "requestedBy": { "displayName": "someone@example.com" }
        })
    }

    fn raw(request: Value, movie: Value, queue: Value) -> Raw {
        let mut raw = Raw::default();
        raw.seerr.data = vec![serde_json::from_value(request).unwrap()];
        raw.radarr.data.items = serde_json::from_value(movie).unwrap();
        raw.radarr_queue.data = serde_json::from_value(queue).unwrap();
        raw.details.insert(
            ("movie".into(), 11),
            serde_json::from_value(json!({ "title": "A Film", "releaseDate": "2024-05-01", "posterPath": "/abc.jpg" }))
                .unwrap(),
        );
        raw
    }

    fn one(raw: &Raw) -> Request {
        requests(raw, now()).remove(0)
    }

    #[test]
    fn a_film_from_request_to_ready() {
        let film = |more: Value| {
            let mut film = json!({ "id": 5, "title": "A Film", "tmdbId": 11, "monitored": true, "isAvailable": true });
            film.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            json!([film])
        };
        let queue = |state: &str| json!([{ "id": 1, "movieId": 5, "size": 100.0, "sizeleft": 25.0, "timeleft": "00:10:00", "trackedDownloadState": state, "status": "downloading" }]);

        let waiting = one(&raw(movie_request(1, 2), json!([]), json!([])));
        assert_eq!(waiting.progress, Progress::WaitingForApproval);
        assert_eq!((waiting.title.as_str(), waiting.subtitle.as_str()), ("A Film", "2024"));
        // Not the address
        assert_eq!(waiting.by.as_deref(), Some("someone"));

        let progress = |movie, queue| one(&raw(movie_request(2, 3), movie, queue)).progress;
        assert_eq!(progress(json!([]), json!([])), Progress::Searching);
        assert_eq!(progress(film(json!({})), json!([])), Progress::Searching);
        assert_eq!(
            progress(
                film(json!({ "isAvailable": false, "digitalRelease": "2027-02-01T00:00:00Z" })),
                json!([])
            ),
            Progress::OutAtHome("2027-02-01T00:00:00Z".parse().unwrap())
        );
        let in_cinemas = |at: &str| film(json!({ "isAvailable": false, "inCinemas": at }));
        assert_eq!(
            progress(in_cinemas("2026-12-18T00:00:00Z"), json!([])),
            Progress::InCinemas
        );
        assert_eq!(
            progress(in_cinemas("2027-05-07T00:00:00Z"), json!([])),
            Progress::NotOut
        );
        assert_eq!(
            progress(film(json!({})), queue("downloading")),
            Progress::Downloading {
                progress: 0.75,
                eta: Some(SignedDuration::from_mins(10))
            }
        );
        assert_eq!(progress(film(json!({})), queue("importing")), Progress::AlmostReady);
        assert_eq!(progress(film(json!({})), queue("importBlocked")), Progress::Stuck);
        assert_eq!(progress(film(json!({ "hasFile": true })), json!([])), Progress::Ready);
        // A better copy on its way changes nothing
        assert_eq!(
            progress(film(json!({ "hasFile": true })), queue("downloading")),
            Progress::Ready
        );
    }

    #[test]
    fn not_found_after_a_day() {
        let mut request = movie_request(2, 3);
        request["createdAt"] = json!("2026-12-20T10:00:00Z");
        let film = json!([{ "id": 5, "title": "A Film", "tmdbId": 11, "isAvailable": true }]);
        assert_eq!(
            one(&raw(request.clone(), film, json!([]))).progress,
            Progress::NotFound(None)
        );
        // But not when it only just came out
        let film = json!([{ "id": 5, "tmdbId": 11, "isAvailable": true, "digitalRelease": "2026-12-26T00:00:00Z" }]);
        assert_eq!(one(&raw(request, film, json!([]))).progress, Progress::Searching);
    }

    #[test]
    fn the_soonest_first() {
        let request = |id: i64, progress: Progress, cinemas: Option<&str>| {
            let mut request = one(&raw(movie_request(1, 2), json!([]), json!([])));
            (request.id, request.progress) = (id, progress);
            request.details = Details::Film {
                cinemas: cinemas.map(|at| at.parse().unwrap()),
                home: None,
                searched: None,
            };
            request
        };
        let at = |date: &str| date.parse().unwrap();
        let all = [
            request(1, Progress::NotOut, None),
            request(2, Progress::Searching, None),
            request(3, Progress::NotOut, Some("2027-05-07T00:00:00Z")),
            request(4, Progress::InCinemas, Some("2026-12-18T00:00:00Z")),
            request(5, Progress::OutAtHome(at("2027-02-01T00:00:00Z")), None),
            request(6, Progress::FirstEpisode(at("2026-12-28T00:00:00Z")), None),
            request(7, Progress::InCinemas, Some("2026-11-18T00:00:00Z")),
        ];
        let (upcoming, others) = split_upcoming(&all);
        let ids = |requests: &[&Request]| requests.iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(&upcoming), [6, 5, 7, 4, 3, 1]);
        assert_eq!(ids(&others), [2]);
    }

    #[test]
    fn done_ones_leave_after_a_while() {
        let mut request = movie_request(5, 5);
        assert_eq!(
            one(&raw(request.clone(), json!([]), json!([]))).progress,
            Progress::Ready
        );
        request["createdAt"] = json!("2026-10-01T10:00:00Z");
        assert!(requests(&raw(request, json!([]), json!([])), now()).is_empty());
    }

    fn show_progress(seasons: Value, queue: Value) -> (Progress, Option<(i64, i64)>) {
        let mut raw = Raw::default();
        raw.seerr.data = vec![
            serde_json::from_value(json!({
                "id": 1, "type": "tv", "status": 2, "createdAt": "2026-12-26T10:00:00Z",
                "seasons": [{ "seasonNumber": 1 }, { "seasonNumber": 2 }],
                "media": { "tmdbId": 11, "tvdbId": 22, "status": 3 }
            }))
            .unwrap(),
        ];
        raw.sonarr.data.items = serde_json::from_value(json!([{ "id": 7, "tvdbId": 22, "seasons": seasons }])).unwrap();
        raw.sonarr_queue.data = serde_json::from_value(queue).unwrap();
        let request = one(&raw);
        assert_eq!(request.subtitle, "Seasons 1–2");
        (request.progress, request.episodes)
    }

    fn season(number: i64, here: i64, out: i64, total: i64) -> Value {
        json!({ "seasonNumber": number, "monitored": true, "statistics": {
            "episodeFileCount": here, "episodeCount": out, "totalEpisodeCount": total,
            "nextAiring": if total > out { json!("2027-01-02T00:00:00Z") } else { Value::Null }
        } })
    }

    #[test]
    fn a_show_counts_the_seasons_asked_for() {
        // Season 3 is missing, but nobody asked for it
        let all = json!([season(1, 8, 8, 8), season(2, 6, 6, 6), season(3, 0, 6, 6)]);
        assert_eq!(show_progress(all, json!([])), (Progress::Ready, Some((14, 14))));

        let airing = json!([season(1, 8, 8, 8), season(2, 2, 2, 6)]);
        let next = "2027-01-02T00:00:00Z".parse().unwrap();
        assert_eq!(
            show_progress(airing, json!([])),
            (Progress::UpToDate(Some(next)), Some((10, 10)))
        );

        let unaired = json!([season(1, 0, 0, 8), season(2, 0, 0, 0)]);
        assert_eq!(show_progress(unaired, json!([])), (Progress::FirstEpisode(next), None));
    }

    #[test]
    fn a_cancelled_season_is_gone_from_the_request() {
        let mut cancelled = season(2, 0, 0, 10);
        cancelled["monitored"] = json!(false);
        let mut raw = Raw::default();
        raw.seerr.data = vec![
            serde_json::from_value(json!({
                "id": 1, "type": "tv", "status": 2, "createdAt": "2026-12-26T10:00:00Z",
                "seasons": [{ "seasonNumber": 1 }, { "seasonNumber": 2 }], "media": { "tvdbId": 22, "status": 3 },
                "requestedBy": { "displayName": "Ada", "jellyfinUserId": "abc" }
            }))
            .unwrap(),
        ];
        let mut series = json!([{ "id": 7, "tvdbId": 22, "seasons": [season(1, 8, 8, 8), cancelled.clone()] }]);
        raw.sonarr.data.items = serde_json::from_value(series.clone()).unwrap();
        raw.wishes = serde_json::from_value(json!([
            { "request": 1, "season": 1, "by": "Ada", "at": "2026-12-26T11:00:00Z" },
            { "request": 1, "season": 2, "by": "Ada", "at": "2026-12-26T11:00:00Z" },
            { "request": 9, "season": null, "by": "Ada", "at": "2026-12-26T11:00:00Z" },
        ]))
        .unwrap();
        let request = one(&raw);
        assert_eq!(
            (request.subtitle.as_str(), &request.progress),
            ("Season 1", &Progress::Ready)
        );
        assert_eq!(
            (request.owner.as_deref(), request.removable),
            (Some("abc"), Removable::No)
        );
        let Details::Show(seasons) = request.details else {
            panic!("a show has seasons")
        };
        assert_eq!((seasons.len(), seasons[0].removable), (1, Removable::Wished));
        // Only of what's still there
        assert_eq!(
            wishes(&raw).iter().map(|w| w.part).collect::<Vec<_>>(),
            [Part::Season(1)]
        );

        series[0]["seasons"] = json!([cancelled]);
        raw.sonarr.data.items = serde_json::from_value(series).unwrap();
        assert_eq!(one(&raw).progress, Progress::Cancelled);
    }

    #[test]
    fn a_show_is_downloading_while_any_of_it_moves() {
        let seasons = json!([season(1, 7, 8, 8), season(2, 6, 6, 6)]);
        let entry = |id: i64, state: &str| {
            json!({ "id": id, "seriesId": 7, "seasonNumber": 1, "downloadId": format!("D{id}"), "size": 100.0, "sizeleft": 50.0,
                "status": "downloading", "trackedDownloadState": state, "timeleft": "00:10:00" })
        };
        let both = json!([entry(1, "downloading"), entry(2, "importBlocked")]);
        let (progress, episodes) = show_progress(seasons.clone(), both);
        assert_eq!(
            progress,
            Progress::Downloading {
                progress: 0.75,
                eta: None
            }
        );
        assert_eq!(episodes, Some((13, 14)));
        assert_eq!(
            show_progress(seasons, json!([entry(2, "importBlocked")])).0,
            Progress::Stuck
        );
    }

    #[test]
    fn details_by_season() {
        let mut raw = Raw::default();
        raw.seerr.data = vec![
            serde_json::from_value(json!({
                "id": 1, "type": "tv", "status": 2, "createdAt": "2026-12-26T10:00:00Z",
                "seasons": [{ "seasonNumber": 1 }, { "seasonNumber": 2 }], "media": { "tvdbId": 22, "status": 3 }
            }))
            .unwrap(),
        ];
        raw.sonarr.data.items = serde_json::from_value(json!([{
            "id": 7, "tvdbId": 22, "added": "2026-12-26T10:00:00Z", "seasons": [season(2, 2, 10, 10), season(1, 10, 10, 10)]
        }]))
        .unwrap();
        let missing = [1, 2, 3, 5, 6, 8, 9, 10].map(|number| {
            json!({ "seriesId": 7, "seasonNumber": 2, "episodeNumber": number,
                "airDateUtc": "2012-04-02T01:00:00Z", "lastSearchTime": "2026-12-26T10:02:00Z" })
        });
        raw.sonarr_missing = serde_json::from_value(json!(missing)).unwrap();

        let request = one(&raw);
        // Two hours after it was asked for: no need to wait a day
        assert_eq!(request.progress, Progress::NotFound(Some(8)));
        let Details::Show(seasons) = request.details else {
            panic!("a show has seasons")
        };
        assert_eq!((seasons[0].name.as_str(), seasons[0].here), ("Season 1", 10));
        assert_eq!(seasons[0].missing, None);
        let (episodes, searched) = seasons[1].missing.clone().unwrap();
        assert_eq!(episodes, "E01–E03, E05–E06, E08–E10");
        assert_eq!(searched, "2026-12-26T10:02:00Z".parse().ok());

        let entry = |id: i64, episode: i64, state: &str| {
            json!({ "id": id, "seriesId": 7, "seasonNumber": 2, "episode": { "seasonNumber": 2, "episodeNumber": episode },
                "size": 100.0, "sizeleft": 50.0, "status": "downloading", "trackedDownloadState": state })
        };
        let queue = json!([
            entry(1, 1, "downloading"),
            entry(2, 2, "downloading"),
            entry(3, 3, "importBlocked")
        ]);
        raw.sonarr_queue.data = serde_json::from_value(queue).unwrap();
        let Details::Show(seasons) = one(&raw).details else {
            panic!("a show has seasons")
        };
        let (episodes, progress) = seasons[1].coming.clone().unwrap();
        assert_eq!(episodes, "E01–E02");
        assert!(matches!(progress, Progress::Downloading { .. }));
        assert_eq!(seasons[1].stuck.as_deref(), Some("E03"));
        assert_eq!(seasons[1].missing.as_ref().unwrap().0, "E05–E06, E08–E10");
    }

    #[test]
    fn recent_groups_a_seasons_episodes() {
        let mut raw = Raw::default();
        raw.sonarr.data.items = serde_json::from_value(json!([{ "id": 7, "title": "A Show" }])).unwrap();
        let import = |series: i64, episode: i64, date: &str| json!({ "seriesId": series, "date": date, "episode": { "seasonNumber": 1, "episodeNumber": episode } });
        raw.sonarr.data.imports = serde_json::from_value(json!([
            import(7, 2, "2026-12-26T10:00:00Z"),
            import(7, 1, "2026-12-26T09:00:00Z"),
            import(8, 1, "2026-12-26T09:00:00Z"),
        ]))
        .unwrap();
        let recent = recent(&raw);
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].subtitle, "Season 1 · E01–E02");
        assert_eq!(recent[0].at, "2026-12-26T10:00:00Z".parse().unwrap());
    }

    #[test]
    fn season_lists() {
        assert_eq!(seasons([2].into_iter()), "Season 2");
        assert_eq!(seasons([3, 1, 2].into_iter()), "Seasons 1–3");
        assert_eq!(seasons([1, 4].into_iter()), "Seasons 1, 4");
    }
}
