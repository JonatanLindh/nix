//! Removing what was asked for: what goes, what stays, and what has to seed
//! first. [`plan`] decides and changes nothing; `Remover` (remove.rs) does it.
//!
//! A private tracker wants its torrents seeded for days once more than a
//! little of one is downloaded. Which those are is Sonarr's and Radarr's
//! setting: an indexer with a seeding time of its own. When it can't be told
//! where a torrent came from, it's left alone.

use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;

use crate::raw::{
    arr::{Episode, Event, Indexer, MediaFile, Queued},
    qbittorrent::Torrent,
};

/// Private trackers let go of what's under a tenth downloaded; this leaves
/// some room for what arrives while it's being stopped.
const BARELY: f64 = 0.08;
/// The tag of torrents that go once they've seeded, in qBittorrent, followed
/// by the minutes if the tracker asks for some.
const TAG: &str = "status-remove";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Of what's still on its way: also what already arrived of it
    Cancel,
    /// Of what's all here
    Delete,
}

/// An episode, or a film.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub id: i64,
    pub season: i64,
    pub file: Option<i64>,
    /// It's out, and wanted or here
    pub due: bool,
}

/// All there is to know about a show or a film before removing any of it.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Of the whole show
    pub items: Vec<Item>,
    /// What to remove; 0 for a film
    pub season: i64,
    pub files: Vec<MediaFile>,
    /// Of the whole show
    pub events: Vec<Event>,
    pub queue: Vec<Queued>,
    pub torrents: Vec<Torrent>,
    /// Minutes to seed, by indexer; none if it doesn't ask for any
    pub indexers: HashMap<String, Option<i64>>,
    pub asked: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fate {
    Remove,
    /// Private, with little of it downloaded: stopped, looked at again, and
    /// then removed or seeded for this many minutes
    RemoveIfBarely(i64),
    /// Finishes and seeds, by its own limits or for this many minutes
    Seed(Option<i64>),
    /// Other episodes that stay came with it
    Shared,
    /// Nobody knows where it's from
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Leaving {
    pub hash: String,
    pub name: String,
    pub size: i64,
    pub fate: Fate,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Ids of the files to delete
    pub files: Vec<i64>,
    /// Files from before it was asked for, which stay
    pub kept: usize,
    pub torrents: Vec<Leaving>,
    /// Queue entries Sonarr or Radarr should forget, without touching the
    /// download client
    pub forget: Vec<i64>,
    /// And those to remove from the download client too (not qBittorrent's)
    pub remove: Vec<i64>,
    /// Bytes that come free at once, and when the last torrent has seeded
    pub now: i64,
    pub later: i64,
    /// It can't be done: a download on its way is also of another season
    pub entangled: bool,
}

/// Everything that's out is here.
pub fn is_done(facts: &Facts) -> bool {
    let mut due = facts
        .items
        .iter()
        .filter(|i| i.season == facts.season && i.due)
        .peekable();
    due.peek().is_some() && due.all(|i| i.file.is_some())
}

/// Minutes each indexer wants its torrents seeded.
pub fn indexers(indexers: &[Indexer]) -> HashMap<String, Option<i64>> {
    let minutes = |i: &Indexer| {
        let of = |name: &str| i.fields.iter().find(|f| f.name == name)?.value.as_i64();
        let single = of("seedCriteria.seedTime");
        // A pack may have to seed for longer; which one a torrent is doesn't matter then
        single.max(of("seedCriteria.seasonPackSeedTime")).filter(|m| *m > 0)
    };
    indexers.iter().map(|i| (i.name.clone(), minutes(i))).collect()
}

/// How much of it was downloaded, wherever it is now.
fn downloaded(torrent: &Torrent) -> f64 {
    let bytes = if torrent.size > 0 {
        torrent.downloaded as f64 / torrent.size as f64
    } else {
        // No size yet: nothing was downloaded but what it is
        0.0
    };
    bytes.max(torrent.progress)
}

pub fn is_barely(torrent: &Torrent) -> bool {
    downloaded(torrent) < BARELY
}

/// What becomes of a torrent nothing needs any more, by how long its indexer
/// wants it seeded; none if it can't be told which that is.
pub fn fate(torrent: &Torrent, source: Option<Option<i64>>) -> Fate {
    let finished = torrent.progress >= 1.0;
    let stopped = matches!(torrent.state.as_str(), "stoppedUP" | "pausedUP");
    match source {
        None => Fate::Unknown,
        // Stopped by its limits
        Some(None) if finished && !stopped => Fate::Seed(None),
        Some(None) => Fate::Remove,
        Some(Some(minutes)) if torrent.seeding_time >= minutes * 60 => Fate::Remove,
        Some(Some(minutes)) if is_barely(torrent) => Fate::RemoveIfBarely(minutes),
        Some(minutes) => Fate::Seed(minutes),
    }
}

pub fn plan(facts: &Facts, kind: Kind) -> Plan {
    let imported = |e: &&Event| e.event_type == "downloadFolderImported";
    let gone = |e: &&Event| matches!(e.event_type.as_str(), "episodeFileDeleted" | "movieFileDeleted");
    // A film's events are all its own
    let is_of = |e: &Event, item: &Item| e.episode_id.is_none_or(|id| id == item.id);

    let was_here = |item: &Item| {
        let Some(asked) = facts.asked else { return true };
        let file = facts.files.iter().find(|f| Some(f.id) == item.file);
        let added_before = file.is_none_or(|f| f.date_added.is_none_or(|at| at < asked));
        // Or a better copy came since, in place of one that was here
        let before = facts
            .events
            .iter()
            .filter(|e| is_of(e, item) && e.date.is_some_and(|at| at < asked));
        let last = before.filter(|e| imported(e) || gone(e)).max_by_key(|e| (e.date, e.id));
        added_before || last.is_some_and(|e| imported(&e))
    };

    let (mine, others): (Vec<_>, Vec<_>) = facts.items.iter().partition(|i| i.season == facts.season);
    let (kept, going): (Vec<&Item>, Vec<&Item>) = mine
        .into_iter()
        .partition(|i| kind == Kind::Cancel && i.file.is_some() && was_here(i));
    let staying: Vec<_> = others.into_iter().chain(kept.iter().copied()).collect();

    // One file may hold two episodes
    let held: HashSet<_> = staying.iter().filter_map(|i| i.file).collect();
    let files: BTreeSet<i64> = going
        .iter()
        .filter_map(|i| i.file)
        .filter(|f| !held.contains(f))
        .collect();

    let id = |id: &Option<String>| id.as_ref().map(|id| id.to_uppercase());
    let queued_for = |q: &Queued, item: &Item| match q.episode_id {
        Some(id) => id == item.id,
        None => q.season_number.unwrap_or_default() == item.season,
    };
    let queue: Vec<_> = facts
        .queue
        .iter()
        .filter(|q| going.iter().any(|i| queued_for(q, i)))
        .collect();
    let downloads: BTreeSet<_> = {
        let events = facts.events.iter().filter(|e| e.event_type == "grabbed" || imported(e));
        let events = events.filter(|e| going.iter().any(|i| is_of(e, i)));
        events
            .map(|e| id(&e.download_id))
            .chain(queue.iter().map(|q| id(&q.download_id)))
            .flatten()
            .collect()
    };

    let mut plan = Plan {
        kept: kept.len(),
        ..Plan::default()
    };
    // Where the files that stay came from
    let is_needed = |hash: &String| {
        let here = staying.iter().filter(|i| i.file.is_some());
        let mut came = here.flat_map(|i| facts.events.iter().filter(|e| is_of(e, i) && imported(e)));
        came.any(|e| id(&e.download_id).as_ref() == Some(hash))
    };
    let source = |hash: &String| {
        let events = facts
            .events
            .iter()
            .filter(|e| id(&e.download_id).as_ref() == Some(hash));
        let queue = facts.queue.iter().filter(|q| id(&q.download_id).as_ref() == Some(hash));
        let mut names = events
            .filter_map(|e| e.data.indexer.as_ref())
            .chain(queue.filter_map(|q| q.indexer.as_ref()));
        names.find_map(|name| facts.indexers.get(name)).copied()
    };

    let mut seeding = HashSet::new();
    for hash in &downloads {
        let of_others = facts.queue.iter().any(|q| {
            id(&q.download_id).as_ref() == Some(hash) && staying.iter().any(|i| i.file.is_none() && queued_for(q, i))
        });
        if of_others && queue.iter().any(|q| id(&q.download_id).as_ref() == Some(hash)) {
            plan.entangled = true;
        }
        let Some(torrent) = facts.torrents.iter().find(|t| t.hash.eq_ignore_ascii_case(hash)) else {
            continue;
        };
        let finished = torrent.progress >= 1.0;
        let fate = match source(hash) {
            _ if of_others || is_needed(hash) => Fate::Shared,
            source => fate(torrent, source),
        };
        match fate {
            Fate::Remove | Fate::RemoveIfBarely(_) => {
                if !finished {
                    plan.now += torrent.downloaded.min(torrent.size);
                }
            }
            Fate::Seed(_) => {
                plan.later += torrent.size;
                seeding.insert(hash.clone());
            }
            Fate::Shared | Fate::Unknown => {
                seeding.insert(hash.clone());
            }
        }
        plan.torrents.push(Leaving {
            hash: torrent.hash.clone(),
            name: torrent.name.clone(),
            size: torrent.size,
            fate,
        });
    }

    // A file is a hardlink to its torrent's: it frees nothing before that's gone
    for file in &files {
        let mut items = going.iter().filter(|i| i.file == Some(*file));
        let is_held = items.any(|i| {
            let events = facts.events.iter().filter(|e| is_of(e, i) && imported(e));
            let last = events.max_by_key(|e| (e.date, e.id));
            last.and_then(|e| id(&e.download_id))
                .is_some_and(|hash| seeding.contains(&hash))
        });
        if !is_held {
            plan.now += facts.files.iter().find(|f| f.id == *file).map_or(0, |f| f.size);
        }
    }
    plan.files = files.into_iter().collect();

    for entry in queue {
        let hash = id(&entry.download_id);
        let in_qbittorrent = plan.torrents.iter().any(|t| Some(t.hash.to_uppercase()) == hash);
        let is_public = hash.as_ref().is_none_or(|hash| source(hash) == Some(None));
        if in_qbittorrent || !is_public {
            plan.forget.push(entry.id);
        } else {
            plan.remove.push(entry.id);
        }
    }
    plan
}

/// The tag for a torrent that goes once it has seeded.
pub fn tag(minutes: Option<i64>) -> String {
    match minutes {
        Some(minutes) => format!("{TAG}-{minutes}"),
        None => TAG.to_owned(),
    }
}

/// Whether it goes once it has seeded, and the minutes it has to.
fn tagged(torrent: &Torrent) -> Option<Option<i64>> {
    // The longest, should there be two
    let tags = torrent.tags.split(',').filter_map(|t| t.trim().strip_prefix(TAG));
    let minutes = tags.filter_map(|rest| match rest.strip_prefix('-') {
        Some(minutes) => minutes.parse().ok().map(Some),
        None => rest.is_empty().then_some(None),
    });
    minutes.max()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sweep {
    Remove,
    /// It was stopped before it was done
    Start,
}

/// What to do with a tagged torrent now, if anything.
pub fn sweep(torrent: &Torrent) -> Option<Sweep> {
    let minutes = tagged(torrent)?;
    let state = torrent.state.as_str();
    let finished = torrent.progress >= 1.0;
    match minutes {
        None => (finished && matches!(state, "stoppedUP" | "pausedUP")).then_some(Sweep::Remove),
        Some(minutes) if finished && torrent.seeding_time >= minutes * 60 => Some(Sweep::Remove),
        Some(_) if state.starts_with("stopped") || state.starts_with("paused") => Some(Sweep::Start),
        Some(_) => None,
    }
}

/// A torrent on its way out, for the page.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub name: String,
    pub size: i64,
    pub finished: bool,
    /// When it has seeded enough, if that can be told
    pub until: Option<Timestamp>,
}

pub fn outgoing(torrents: &[Torrent], now: Timestamp) -> Vec<Outgoing> {
    let mut outgoing: Vec<_> = torrents
        .iter()
        .filter_map(|torrent| {
            let minutes = tagged(torrent)?;
            let finished = torrent.progress >= 1.0;
            let until = minutes.filter(|_| finished).and_then(|minutes| {
                let left = (minutes * 60 - torrent.seeding_time).max(0);
                // To the hour, not to change with every answer
                Timestamp::from_second((now.as_second() + left) / 3600 * 3600).ok()
            });
            Some(Outgoing {
                name: torrent.name.clone(),
                size: torrent.size,
                finished,
                until,
            })
        })
        .collect();
    outgoing.sort_by(|a, b| (a.until, &a.name).cmp(&(b.until, &b.name)));
    outgoing
}

/// Episodes as items; which are out by now.
pub fn items(episodes: &[Episode], now: Timestamp) -> Vec<Item> {
    episodes
        .iter()
        .map(|e| {
            let file = (e.episode_file_id > 0).then_some(e.episode_file_id);
            Item {
                id: e.id,
                season: e.season_number,
                file,
                due: file.is_some() || e.monitored && e.air_date_utc.is_some_and(|at| at <= now),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const GB: i64 = 1_000_000_000;
    const PRIVATE: Option<i64> = Some(20160);

    fn torrent(hash: &str, progress: f64, state: &str) -> Torrent {
        Torrent {
            hash: hash.to_lowercase(),
            state: state.into(),
            size: 10 * GB,
            progress,
            downloaded: (progress * 10.0 * GB as f64) as i64,
            ..Torrent::default()
        }
    }

    fn event(kind: &str, episode: i64, hash: &str, indexer: Option<&str>, date: &str) -> Event {
        serde_json::from_value(json!({
            "id": episode, "eventType": kind, "episodeId": episode, "downloadId": hash, "date": date,
            "data": { "indexer": indexer }
        }))
        .unwrap()
    }

    fn queued(id: i64, episode: i64, hash: &str, indexer: &str) -> Queued {
        serde_json::from_value(json!({ "id": id, "episodeId": episode, "downloadId": hash, "indexer": indexer }))
            .unwrap()
    }

    fn item(id: i64, season: i64, file: Option<i64>) -> Item {
        Item {
            id,
            season,
            file,
            due: true,
        }
    }

    /// Season 1 is here, from S1; of season 2, the first episode is here
    /// (from E1) and the second on its way (E2).
    fn facts(indexer: &str, second: Torrent) -> Facts {
        let file = |id: i64| MediaFile {
            id,
            size: 9 * GB,
            date_added: "2026-12-26T12:00:00Z".parse().ok(),
            ..MediaFile::default()
        };
        let grab = |episode, hash| event("grabbed", episode, hash, Some(indexer), "2026-12-26T11:00:00Z");
        let import = |episode, hash| event("downloadFolderImported", episode, hash, None, "2026-12-26T12:00:00Z");
        Facts {
            items: vec![item(11, 1, Some(101)), item(21, 2, Some(201)), item(22, 2, None)],
            season: 2,
            files: vec![file(101), file(201)],
            events: vec![
                grab(11, "S1"),
                import(11, "S1"),
                grab(21, "E1"),
                import(21, "E1"),
                grab(22, "E2"),
            ],
            queue: vec![queued(5, 22, "E2", indexer)],
            torrents: vec![torrent("S1", 1.0, "uploading"), torrent("E1", 1.0, "uploading"), second],
            indexers: [("Public".to_owned(), None), ("Private".to_owned(), PRIVATE)].into(),
            asked: "2026-12-26T10:00:00Z".parse().ok(),
        }
    }

    fn fates(plan: &Plan) -> Vec<(&str, Fate)> {
        plan.torrents.iter().map(|t| (t.hash.as_str(), t.fate)).collect()
    }

    #[test]
    fn cancelling_a_season_leaves_the_others() {
        let facts = facts("Public", torrent("E2", 0.4, "downloading"));
        assert!(!is_done(&facts));
        let plan = plan(&facts, Kind::Cancel);
        assert_eq!(plan.files, [201]);
        assert_eq!(fates(&plan), [("e1", Fate::Seed(None)), ("e2", Fate::Remove)]);
        assert_eq!((plan.forget.as_slice(), plan.remove.as_slice()), (&[5][..], &[][..]));
        // The file that's here is held by its torrent
        assert_eq!((plan.now, plan.later), (4 * GB, 10 * GB));
        assert!(!plan.entangled);
    }

    #[test]
    fn a_private_torrent_is_never_a_hit_and_run() {
        let fate = |progress| {
            let plan = plan(&facts("Private", torrent("E2", progress, "downloading")), Kind::Cancel);
            assert_eq!(plan.torrents[0].fate, Fate::Seed(PRIVATE));
            plan.torrents[1].fate
        };
        assert_eq!(fate(0.0), Fate::RemoveIfBarely(20160));
        assert_eq!(fate(0.079), Fate::RemoveIfBarely(20160));
        assert_eq!(fate(0.08), Fate::Seed(PRIVATE));
        assert_eq!(fate(0.5), Fate::Seed(PRIVATE));

        // Checked again from the start: what was downloaded counts
        let mut again = torrent("E2", 0.0, "checkingDL");
        again.downloaded = 5 * GB;
        let again = plan(&facts("Private", again), Kind::Cancel);
        assert_eq!(again.torrents[1].fate, Fate::Seed(PRIVATE));

        // It did its time
        let mut done = facts("Private", torrent("E2", 0.0, "downloading"));
        done.torrents[1].seeding_time = 20160 * 60;
        assert_eq!(plan(&done, Kind::Cancel).torrents[0].fate, Fate::Remove);
    }

    #[test]
    fn whatever_the_source_is_unknown_is_left_alone() {
        let plan = plan(&facts("Gone since", torrent("E2", 0.5, "downloading")), Kind::Cancel);
        assert_eq!(fates(&plan), [("e1", Fate::Unknown), ("e2", Fate::Unknown)]);
        assert_eq!((plan.now, plan.later), (0, 0));
        // Without a torrent in sight either: not removed from the client
        let mut facts = facts("Gone since", torrent("E2", 0.5, "downloading"));
        facts.torrents.clear();
        let plan = super::plan(&facts, Kind::Cancel);
        assert_eq!((plan.forget.as_slice(), plan.remove.as_slice()), (&[5][..], &[][..]));
    }

    #[test]
    fn another_client_removes_its_own() {
        let mut facts = facts("Public", torrent("E2", 0.5, "downloading"));
        facts.torrents.clear();
        let plan = plan(&facts, Kind::Cancel);
        assert_eq!((plan.forget.as_slice(), plan.remove.as_slice()), (&[][..], &[5][..]));
    }

    #[test]
    fn a_pack_with_a_season_that_stays() {
        // Season 1 came from the same torrent as the first episode
        let mut facts = facts("Public", torrent("E2", 0.5, "downloading"));
        for event in &mut facts.events {
            if event.download_id.as_deref() == Some("S1") {
                event.download_id = Some("E1".into());
            }
        }
        let shared = plan(&facts, Kind::Cancel);
        assert_eq!(fates(&shared)[0], ("e1", Fate::Shared));
        assert_eq!(shared.files, [201]);
        assert!(!shared.entangled);

        // Still on its way, for both: Sonarr can't be told to import half
        facts.items.push(item(12, 1, None));
        facts.queue.push(queued(6, 12, "E2", "Public"));
        let entangled = plan(&facts, Kind::Cancel);
        assert!(entangled.entangled);
        assert_eq!(fates(&entangled)[1], ("e2", Fate::Shared));
    }

    #[test]
    fn what_was_here_before_stays() {
        let mut facts = facts("Public", torrent("E2", 0.5, "downloading"));
        facts.files[1].date_added = "2026-12-01T00:00:00Z".parse().ok();
        let before = plan(&facts, Kind::Cancel);
        assert_eq!((before.files.len(), before.kept), (0, 1));
        assert_eq!(fates(&before), [("e2", Fate::Remove)]);

        // A better copy came since: there'd be none left
        facts.files[1].date_added = "2026-12-26T12:00:00Z".parse().ok();
        facts
            .events
            .push(event("downloadFolderImported", 21, "OLD", None, "2026-11-01T00:00:00Z"));
        assert_eq!(plan(&facts, Kind::Cancel).kept, 1);
        // But not if that one was deleted before it was asked for again
        facts
            .events
            .push(event("episodeFileDeleted", 21, "", None, "2026-11-20T00:00:00Z"));
        assert_eq!(plan(&facts, Kind::Cancel).kept, 0);
    }

    #[test]
    fn deleting_takes_all_of_it() {
        let mut facts = facts("Public", torrent("E2", 0.5, "downloading"));
        facts.season = 1;
        facts.files[0].date_added = "2026-12-01T00:00:00Z".parse().ok();
        facts.torrents[0].state = "stoppedUP".into();
        assert!(is_done(&facts));
        let plan = plan(&facts, Kind::Delete);
        assert_eq!(plan.files, [101]);
        assert_eq!(fates(&plan), [("s1", Fate::Remove)]);
        assert_eq!((plan.now, plan.later), (9 * GB, 0));
        assert!(plan.forget.is_empty() && plan.remove.is_empty());
    }

    #[test]
    fn a_film() {
        let facts = Facts {
            items: vec![item(3, 0, None)],
            events: vec![Event {
                episode_id: None,
                ..event("grabbed", 0, "F", Some("Private"), "2026-12-26T11:00:00Z")
            }],
            queue: vec![serde_json::from_value(json!({ "id": 8, "movieId": 3, "downloadId": "F" })).unwrap()],
            torrents: vec![torrent("F", 0.2, "downloading")],
            indexers: [("Private".to_owned(), PRIVATE)].into(),
            ..Facts::default()
        };
        let plan = plan(&facts, Kind::Cancel);
        assert_eq!(fates(&plan), [("f", Fate::Seed(PRIVATE))]);
        assert_eq!(plan.forget, [8]);
    }

    #[test]
    fn sweeping() {
        let tagged = |tags: &str, progress, state: &str, minutes: i64| {
            let torrent = Torrent {
                tags: tags.into(),
                seeding_time: minutes * 60,
                ..torrent("A", progress, state)
            };
            sweep(&torrent)
        };
        // Not ours
        assert_eq!(tagged("", 1.0, "stoppedUP", 99999), None);
        assert_eq!(tagged("status-remover, other", 1.0, "stoppedUP", 99999), None);
        assert_eq!(tagged("status-remove", 1.0, "uploading", 99999), None);
        assert_eq!(tagged("other, status-remove", 1.0, "stoppedUP", 1), Some(Sweep::Remove));
        let private = tag(PRIVATE);
        assert_eq!(tagged(&private, 0.5, "downloading", 0), None);
        assert_eq!(tagged(&private, 1.0, "stalledUP", 20159), None);
        assert_eq!(tagged(&private, 1.0, "stalledUP", 20160), Some(Sweep::Remove));
        assert_eq!(tagged(&private, 1.0, "stoppedUP", 1440), Some(Sweep::Start));
        assert_eq!(tagged(&private, 0.5, "stoppedDL", 0), Some(Sweep::Start));
        // The private one's time counts
        assert_eq!(
            tagged(&format!("status-remove, {private}"), 1.0, "stoppedUP", 1440),
            Some(Sweep::Start)
        );
    }

    #[test]
    fn seeding_times_from_the_indexers() {
        let all: Vec<Indexer> = serde_json::from_value(json!([
            { "name": "Private", "fields": [{ "name": "seedCriteria.seedTime", "value": 20160 }, { "name": "baseUrl", "value": "x" }] },
            { "name": "Public", "fields": [{ "name": "seedCriteria.seedTime" }, { "name": "seedCriteria.seasonPackSeedTime", "value": null }] },
        ]))
        .unwrap();
        let all = indexers(&all);
        assert_eq!((all["Private"], all["Public"]), (PRIVATE, None));
    }
}
