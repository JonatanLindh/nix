//! What the films and shows take up, and who last watched them: for deciding
//! what can go.

use std::collections::{BTreeMap, HashMap, HashSet};

use jiff::Timestamp;

use crate::{
    downloads::season_name,
    raw::{
        Raw,
        arr::MediaFile,
        jellyfin::{self, Item},
    },
};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Storage {
    pub titles: Vec<Title>,
    /// Who watched what is from before, or not known at all
    pub is_watching_stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Show,
    Film,
}

/// A film or a show, with at least one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Title {
    pub kind: Kind,
    /// Sonarr's or Radarr's
    pub id: i64,
    pub title: String,
    pub year: Option<i64>,
    pub held: Held,
    /// Those with files; none for a film
    pub seasons: Vec<Season>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Season {
    pub number: i64,
    pub name: String,
    pub held: Held,
}

/// What there is of something.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub size: i64,
    pub files: i64,
    /// "WEBDL-2160p DV HDR10"; empty if it can't be told
    pub quality: String,
    /// When the newest file came: also a better copy of an older one
    pub updated: Option<Timestamp>,
    pub watched: Watched,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Watched {
    /// Jellyfin didn't say
    Unknown,
    /// Jellyfin doesn't have it, or not by the same id
    NotFound,
    Never,
    /// By whom and when they last did, the latest first; never empty
    By(Vec<(String, Timestamp)>),
}

impl Watched {
    pub fn last(&self) -> Option<Timestamp> {
        match self {
            Self::By(people) => people.first().map(|(_, at)| *at),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Size,
    /// Never watched first, and then the longest ago
    Watched,
    /// The oldest first
    Downloaded,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Only {
    #[default]
    All,
    Shows,
    Films,
    NeverWatched,
}

impl Storage {
    pub fn size_of(&self, kind: Kind) -> i64 {
        self.titles.iter().filter(|t| t.kind == kind).map(|t| t.held.size).sum()
    }

    pub fn list(&self, only: Only, sort: Sort) -> Vec<&Title> {
        let mut titles: Vec<_> = self
            .titles
            .iter()
            .filter(|t| match only {
                Only::All => true,
                Only::Shows => t.kind == Kind::Show,
                Only::Films => t.kind == Kind::Film,
                Only::NeverWatched => t.held.watched == Watched::Never,
            })
            .collect();
        // They come sorted by size, which then decides between equals
        match sort {
            Sort::Size => {}
            Sort::Watched => titles.sort_by_key(|t| match &t.held.watched {
                Watched::Never => (0, None),
                Watched::By(_) => (1, t.held.watched.last()),
                Watched::NotFound | Watched::Unknown => (2, None),
            }),
            Sort::Downloaded => titles.sort_by_key(|t| (t.held.updated.is_none(), t.held.updated)),
        }
        titles
    }
}

/// Who watched what, by where it is in Jellyfin.
struct Watching<'a> {
    known: bool,
    /// Jellyfin's ids, by kind and by the id Sonarr or Radarr has too
    ids: HashMap<(Kind, &'static str, String), HashSet<&'a str>>,
    /// By a film's id, or a show's id and a season
    plays: HashMap<(&'a str, Option<i64>), BTreeMap<&'a str, Timestamp>>,
}

impl<'a> Watching<'a> {
    fn new(raw: &'a Raw) -> Self {
        let answer = &raw.watching;
        let mut ids: HashMap<_, HashSet<&str>> = HashMap::new();
        for item in &answer.data.library {
            let kind = if item.kind == "Series" { Kind::Show } else { Kind::Film };
            for name in ["tvdb", "tmdb"] {
                let mut found = item.provider_ids.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name));
                if let Some((_, id)) = found.next() {
                    ids.entry((kind, name, id.clone()))
                        .or_default()
                        .insert(item.id.as_str());
                }
            }
        }
        let mut plays: HashMap<_, BTreeMap<&str, Timestamp>> = HashMap::new();
        for (user, items) in &answer.data.people {
            for item in items {
                let (Some(key), Some(at)) = (key(item), played(item)) else {
                    continue;
                };
                let last = plays.entry(key).or_default().entry(user.as_str()).or_insert(at);
                *last = at.max(*last);
            }
        }
        Self {
            known: answer.asked && !answer.data.library.is_empty(),
            ids,
            plays,
        }
    }

    /// `season` is none for a film.
    fn of(&self, kind: Kind, theirs: [(&'static str, Option<i64>); 2], season: Option<i64>) -> Watched {
        if !self.known {
            return Watched::Unknown;
        }
        let found = theirs.into_iter().find_map(|(name, id)| {
            let id = id.filter(|id| *id > 0)?;
            self.ids.get(&(kind, name, id.to_string()))
        });
        let Some(items) = found else {
            return Watched::NotFound;
        };
        let plays = items.iter().filter_map(|id| self.plays.get(&(*id, season))).flatten();
        latest(plays.map(|(user, at)| (user.to_string(), *at)))
    }
}

fn key(item: &Item) -> Option<(&str, Option<i64>)> {
    match item.kind.as_str() {
        "Movie" => Some((&item.id, None)),
        "Episode" => Some((item.series_id.as_deref()?, Some(item.parent_index_number?))),
        _ => None,
    }
}

fn played(item: &Item) -> Option<Timestamp> {
    let jellyfin::UserData { last_played_date } = item.user_data.as_ref()?;
    *last_played_date
}

fn latest(plays: impl Iterator<Item = (String, Timestamp)>) -> Watched {
    let mut people: BTreeMap<String, Timestamp> = BTreeMap::new();
    for (user, at) in plays {
        let last = people.entry(user).or_insert(at);
        *last = at.max(*last);
    }
    let mut people: Vec<_> = people.into_iter().collect();
    people.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
    if people.is_empty() {
        Watched::Never
    } else {
        Watched::By(people)
    }
}

/// The quality most of it is in, by size.
fn quality<'a>(files: impl Iterator<Item = &'a MediaFile>) -> String {
    let mut sizes: BTreeMap<String, i64> = BTreeMap::new();
    for file in files {
        let name = file.quality.as_ref().and_then(|q| q.quality.name.as_deref());
        let range = file
            .media_info
            .as_ref()
            .and_then(|m| m.video_dynamic_range_type.as_deref());
        let words: Vec<_> = [name, range].into_iter().flatten().filter(|w| !w.is_empty()).collect();
        if !words.is_empty() {
            *sizes.entry(words.join(" ")).or_default() += file.size;
        }
    }
    let most = sizes.into_iter().max_by_key(|(_, size)| *size);
    most.map(|(name, _)| name).unwrap_or_default()
}

pub fn storage(raw: &Raw) -> Storage {
    let watching = Watching::new(raw);
    let shows = raw.sonarr.data.items.iter().map(|series| {
        let files = raw.sonarr_files.get(&series.id).map(Vec::as_slice).unwrap_or_default();
        let ids = [("tvdb", series.tvdb_id), ("tmdb", series.tmdb_id)];
        let mut seasons: Vec<_> = series
            .seasons
            .iter()
            .filter(|s| s.statistics.episode_file_count > 0)
            .map(|season| {
                let number = season.season_number;
                let files = || files.iter().filter(|f| f.season_number == Some(number));
                Season {
                    number,
                    name: season_name(number),
                    held: Held {
                        size: season.statistics.size_on_disk,
                        files: season.statistics.episode_file_count,
                        quality: quality(files()),
                        updated: files().filter_map(|f| f.date_added).max(),
                        watched: watching.of(Kind::Show, ids, Some(number)),
                    },
                }
            })
            .collect();
        // Specials last
        seasons.sort_by_key(|s| (s.number == 0, s.number));
        let held = |s: &Season| s.held.clone();
        let people = seasons.iter().filter_map(|s| match &s.held.watched {
            Watched::By(people) => Some(people.clone()),
            _ => None,
        });
        // Whether it's known at all is the same for each
        let watched = match seasons.first().map(held).map(|h| h.watched) {
            Some(watched @ (Watched::Unknown | Watched::NotFound)) => watched,
            _ => latest(people.flatten()),
        };
        Title {
            kind: Kind::Show,
            id: series.id,
            title: series.title.clone(),
            year: series.year,
            held: Held {
                size: seasons.iter().map(|s| s.held.size).sum(),
                files: seasons.iter().map(|s| s.held.files).sum(),
                quality: quality(files.iter()),
                updated: seasons.iter().filter_map(|s| s.held.updated).max(),
                watched,
            },
            seasons,
        }
    });
    let films = raw.radarr.data.items.iter().filter_map(|movie| {
        let file = movie.movie_file.as_ref().filter(|_| movie.has_file)?;
        Some(Title {
            kind: Kind::Film,
            id: movie.id,
            title: movie.title.clone(),
            year: movie.year,
            held: Held {
                size: file.size,
                files: 1,
                quality: quality([file].into_iter()),
                updated: file.date_added,
                watched: watching.of(Kind::Film, [("tmdb", movie.tmdb_id), ("tvdb", None)], None),
            },
            seasons: Vec::new(),
        })
    });
    let mut titles: Vec<_> = shows.chain(films).filter(|t| t.held.files > 0).collect();
    titles.sort_by(|a, b| b.held.size.cmp(&a.held.size).then_with(|| a.title.cmp(&b.title)));
    Storage {
        titles,
        is_watching_stale: raw.watching.used && raw.watching.error.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn file(season: i64, size: i64, added: &str, range: &str) -> Value {
        json!({
            "id": 1, "seasonNumber": season, "size": size, "dateAdded": added,
            "quality": { "quality": { "name": "WEBDL-2160p" } },
            "mediaInfo": { "videoDynamicRangeType": range },
        })
    }

    fn episode(series: &str, season: i64, at: &str) -> Value {
        json!({ "Id": "e", "Type": "Episode", "SeriesId": series, "ParentIndexNumber": season,
                "UserData": { "LastPlayedDate": at } })
    }

    fn raw() -> Raw {
        let mut raw = Raw::default();
        let season = |n: i64, files: i64, size: i64| json!({ "seasonNumber": n, "statistics": { "episodeFileCount": files, "sizeOnDisk": size } });
        raw.sonarr.data.items = serde_json::from_value(json!([
            { "id": 1, "title": "A Show", "tvdbId": 11, "tmdbId": 5,
              "seasons": [season(0, 1, 1), season(1, 2, 30), season(2, 1, 20), season(3, 0, 0)] },
            { "id": 2, "title": "Nothing Yet", "tvdbId": 12, "seasons": [season(1, 0, 0)] },
        ]))
        .unwrap();
        let files = json!([
            file(1, 10, "2026-12-01T00:00:00Z", ""),
            file(1, 20, "2026-12-03T00:00:00Z", "DV HDR10"),
            file(2, 20, "2026-12-02T00:00:00Z", ""),
        ]);
        raw.sonarr_files.insert(1, serde_json::from_value(files).unwrap());
        raw.radarr.data.items = serde_json::from_value(json!([
            // The same number as the show's: they aren't the same thing
            { "id": 1, "title": "A Film", "tmdbId": 5, "hasFile": true,
              "movieFile": file(0, 40, "2026-11-01T00:00:00Z", "") },
            { "id": 2, "title": "Elsewhere", "tmdbId": 6, "hasFile": true,
              "movieFile": file(0, 45, "2026-12-20T00:00:00Z", "") },
            { "id": 3, "title": "Wanted", "tmdbId": 7, "hasFile": false },
        ]))
        .unwrap();
        raw.watching.used = true;
        raw.watching.update(Ok(crate::raw::Watching {
            library: serde_json::from_value(json!([
                { "Id": "show", "Type": "Series", "ProviderIds": { "Tvdb": "11" } },
                { "Id": "film", "Type": "Movie", "ProviderIds": { "Tmdb": "5" } },
            ]))
            .unwrap(),
            people: vec![
                (
                    "Mum".into(),
                    serde_json::from_value(json!([
                        episode("show", 1, "2026-12-10T00:00:00Z"),
                        episode("show", 1, "2026-12-12T00:00:00Z"),
                    ]))
                    .unwrap(),
                ),
                (
                    "Ada".into(),
                    serde_json::from_value(json!([
                        episode("show", 1, "2026-12-14T00:00:00Z"),
                        episode("another", 1, "2026-12-20T00:00:00Z"),
                    ]))
                    .unwrap(),
                ),
            ],
        }));
        raw
    }

    #[test]
    fn by_title_and_season() {
        let storage = storage(&raw());
        let titles: Vec<_> = storage.titles.iter().map(|t| (t.title.as_str(), t.held.size)).collect();
        assert_eq!(titles, [("A Show", 51), ("Elsewhere", 45), ("A Film", 40)]);
        assert_eq!(storage.size_of(Kind::Film), 85);

        let show = &storage.titles[0];
        let people = vec![
            ("Ada".to_owned(), at("2026-12-14T00:00:00Z")),
            ("Mum".to_owned(), at("2026-12-12T00:00:00Z")),
        ];
        assert_eq!(show.held.watched, Watched::By(people.clone()));
        assert_eq!(show.held.updated, Some(at("2026-12-03T00:00:00Z")));
        let seasons: Vec<_> = show.seasons.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(seasons, ["Season 1", "Season 2", "Specials"]);
        assert_eq!(show.seasons[0].held.quality, "WEBDL-2160p DV HDR10");
        assert_eq!(show.seasons[0].held.watched, Watched::By(people));
        assert_eq!(show.seasons[1].held.watched, Watched::Never);
    }

    #[test]
    fn never_only_if_it_is_known() {
        let watched = |raw: &Raw| {
            let storage = storage(raw);
            let of = |name: &str| {
                storage
                    .titles
                    .iter()
                    .find(|t| t.title == name)
                    .unwrap()
                    .held
                    .watched
                    .clone()
            };
            [of("A Film"), of("Elsewhere")]
        };
        let mut raw = raw();
        assert_eq!(watched(&raw), [Watched::Never, Watched::NotFound]);
        // What was known before still is
        raw.watching.update(Err("can't be reached".into()));
        assert_eq!(watched(&raw), [Watched::Never, Watched::NotFound]);
        assert!(storage(&raw).is_watching_stale);

        raw.watching = Default::default();
        assert_eq!(watched(&raw), [Watched::Unknown, Watched::Unknown]);
        raw.watching.update(Err("can't be reached".into()));
        assert_eq!(watched(&raw), [Watched::Unknown, Watched::Unknown]);
        assert!(storage(&raw).list(Only::NeverWatched, Sort::Size).is_empty());
    }

    #[test]
    fn sorted_and_filtered() {
        let storage = storage(&raw());
        let titles = |only, sort| -> Vec<_> { storage.list(only, sort).iter().map(|t| t.title.as_str()).collect() };
        assert_eq!(titles(Only::All, Sort::Watched), ["A Film", "A Show", "Elsewhere"]);
        assert_eq!(titles(Only::All, Sort::Downloaded), ["A Film", "A Show", "Elsewhere"]);
        assert_eq!(titles(Only::Films, Sort::Size), ["Elsewhere", "A Film"]);
        assert_eq!(titles(Only::Shows, Sort::Size), ["A Show"]);
        assert_eq!(titles(Only::NeverWatched, Sort::Size), ["A Film"]);
    }
}
