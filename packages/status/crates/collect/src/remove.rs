//! Removing what was asked for, for the people who may: [`crate::removal`]
//! works out what goes, and this does it.
//!
//! Everything is asked of the services anew first: what the pages show may be
//! a minute old. Each step can be done twice, so what failed halfway can be
//! tried again.

use std::{fs, path::Path, time::Duration};

use jiff::Timestamp;
use reqwest::Method;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{
    Collector, Removals,
    downloads::season_name,
    http::Api,
    raw::{
        Wish, arr,
        qbittorrent::Torrent,
        seerr::{self, Request},
    },
    removal::{self, Facts, Fate, Item, Kind, Leaving, Plan, Sweep},
    requests::{is_same_series, title},
    storage,
};

/// Whoever logged in, with their Jellyfin account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub admin: bool,
}

impl User {
    /// Seerr writes ids without dashes, Jellyfin has done both.
    pub fn is(&self, id: Option<&str>) -> bool {
        let plain = |id: &str| id.replace('-', "").to_lowercase();
        id.is_some_and(|id| !id.is_empty() && plain(id) == plain(&self.id))
    }

    pub fn may_remove(&self, owner: Option<&str>) -> bool {
        self.admin || self.is(owner)
    }
}

/// What to remove, or to remove a part of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// What someone asked for, by Seerr's id
    Request(i64),
    /// What's in the library, asked for or not, by Sonarr's or Radarr's id
    Title(storage::Kind, i64),
}

/// What of it: a season, or all there is of a film.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    All,
    Season(i64),
}

impl Part {
    /// As in the page's address.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "all" => Some(Self::All),
            number => number.parse().ok().filter(|n| *n >= 0).map(Self::Season),
        }
    }

    pub fn season(self) -> Option<i64> {
        match self {
            Self::All => None,
            Self::Season(number) => Some(number),
        }
    }
}

impl std::fmt::Display for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::All => f.write_str("all"),
            Self::Season(number) => number.fmt(f),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Only asked for: Sonarr and Radarr don't have it
    Asked,
    OnItsWay,
    Here,
}

/// What removing it would do.
#[derive(Debug, Clone)]
pub struct Proposal {
    pub subject: Subject,
    pub part: Part,
    pub title: String,
    /// "Season 2"; empty for a film
    pub subtitle: String,
    pub standing: Standing,
    pub plan: Plan,
    /// Some episodes of it aren't here, or aren't out
    pub is_partial: bool,
    /// Who asked for the same; not whoever's request it is
    pub others: Vec<String>,
    /// It was already asked to be deleted
    pub wished: bool,
}

/// What someone wants done with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want {
    Cancel,
    /// Ask for it to be deleted
    Ask,
    Delete,
    /// Turn that down
    Keep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Done {
    /// Only said what would go
    Listed,
    Removed,
    Asked,
    Kept,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    NotFound,
    NotAllowed,
    /// It isn't as it was when the page was opened
    Changed,
    Failed(String),
}

impl From<String> for Refusal {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

/// A show or a film as Sonarr or Radarr has it.
enum Entry {
    Series(Box<arr::Series>),
    Movie(Box<arr::Movie>),
}

impl Entry {
    fn title(&self) -> &str {
        match self {
            Self::Series(series) => &series.title,
            Self::Movie(movie) => &movie.title,
        }
    }

    fn is_asked_for_by(&self, request: &Request) -> bool {
        match self {
            Self::Series(series) => request.kind == "tv" && is_same_series(series, request),
            Self::Movie(movie) => request.kind != "tv" && is_same_movie(movie, request),
        }
    }
}

fn is_same_movie(movie: &arr::Movie, request: &Request) -> bool {
    movie.tmdb_id.is_some_and(|id| id > 0) && movie.tmdb_id == request.media.tmdb_id
}

/// Seerr's states of a request
const PENDING: i64 = 1;
const DECLINED: i64 = 3;

/// Where the show or film is, with all there is to know of it.
struct Found {
    app: &'static str,
    api: Api,
    id: i64,
    entry: Entry,
    facts: Facts,
}

struct Looked {
    title: String,
    /// Those this is part of, which go with the last of it
    requests: Vec<Request>,
    found: Option<Found>,
    /// Other requests for the show or film, declined ones aside
    others: Vec<Request>,
}

fn has_season(request: &Request, number: i64) -> bool {
    request.seasons.iter().any(|s| s.season_number == number)
}

pub(crate) fn used<'a>(api: &'a Option<Api>, name: &str) -> Result<&'a Api, String> {
    api.as_ref().ok_or_else(|| format!("{name} isn't set up"))
}

/// An error from the service it came from.
pub(crate) async fn ask<T: DeserializeOwned>(name: &str, api: &Api, path: &str) -> Result<T, String> {
    api.get(path).await.map_err(|e| format!("{name} {e}"))
}

impl Collector {
    pub fn removals(&self) -> Removals {
        self.shared.removals
    }

    /// What removing this would do, for whoever may.
    pub async fn propose(&self, user: &User, subject: Subject, part: Part) -> Result<Proposal, Refusal> {
        let looked = self.look(user, subject, part).await?;
        Ok(self.proposal(&looked, subject, part))
    }

    pub async fn remove(&self, user: &User, subject: Subject, part: Part, want: Want) -> Result<Done, Refusal> {
        let _one = self.shared.removing.lock().await;
        if want == Want::Keep {
            let (Subject::Request(request), true) = (subject, user.admin) else {
                return Err(Refusal::NotAllowed);
            };
            self.wish(|wishes| wishes.retain(|w| (w.request, w.season) != (request, part.season())))?;
            return Ok(Done::Kept);
        }
        let looked = self.look(user, subject, part).await?;
        let proposal = self.proposal(&looked, subject, part);
        match (want, proposal.standing) {
            (Want::Cancel, Standing::Asked | Standing::OnItsWay) | (Want::Ask | Want::Delete, Standing::Here) => {}
            _ => return Err(Refusal::Changed),
        }
        if want == Want::Ask {
            let Subject::Request(request) = subject else {
                return Err(Refusal::NotAllowed);
            };
            let wish = Wish {
                request,
                season: part.season(),
                by: user.name.clone(),
                at: Timestamp::now(),
            };
            self.wish(|wishes| {
                if !wishes
                    .iter()
                    .any(|w| (w.request, w.season) == (wish.request, wish.season))
                {
                    wishes.push(wish);
                }
            })?;
            return Ok(Done::Asked);
        }
        // Someone else still wants it, or it's tied to what stays
        let is_disputed = want == Want::Cancel && !proposal.others.is_empty();
        if want == Want::Delete && !user.admin || is_disputed || proposal.plan.entangled {
            return Err(Refusal::NotAllowed);
        }

        let only_list = self.shared.removals != Removals::On;
        describe(user, &proposal, want, only_list);
        if only_list {
            return Ok(Done::Listed);
        }
        let done = self.carry_out(&looked, &proposal).await;
        // What the pages show of it has changed, also if it failed halfway
        self.shared.watched.notify_waiters();
        if let Err(error) = &done {
            println!("removal: failed: {error}");
        }
        done?;
        let is_done = |w: &Wish| w.season == part.season() && looked.requests.iter().any(|r| r.id == w.request);
        self.wish(|wishes| wishes.retain(|w| !is_done(w)))?;
        Ok(Done::Removed)
    }

    async fn look(&self, user: &User, subject: Subject, part: Part) -> Result<Looked, Refusal> {
        if self.shared.removals == Removals::Off {
            return Err(Refusal::NotFound);
        }
        match subject {
            Subject::Request(id) => self.look_at_request(user, id, part).await,
            Subject::Title(..) if !user.admin => Err(Refusal::NotAllowed),
            Subject::Title(kind, id) => self.look_at_title(kind, id, part).await,
        }
    }

    async fn requests(&self) -> Result<Vec<Request>, Refusal> {
        let seerr = used(&self.shared.apis.seerr, "Seerr")?;
        let all: seerr::Page = ask("Seerr", seerr, "/api/v1/request?take=1000&sort=added").await?;
        Ok(all.results)
    }

    async fn look_at_request(&self, user: &User, id: i64, part: Part) -> Result<Looked, Refusal> {
        let all = self.requests().await?;
        let (mut this, others): (Vec<_>, Vec<_>) = all.into_iter().partition(|r| r.id == id);
        let request = this.pop().ok_or(Refusal::NotFound)?;
        let owner = request
            .requested_by
            .as_ref()
            .and_then(|u| u.jellyfin_user_id.as_deref());
        if !user.may_remove(owner) {
            return Err(Refusal::NotAllowed);
        }
        if request.status == DECLINED {
            return Err(Refusal::NotFound);
        }
        let others = others
            .into_iter()
            .filter(|r| r.kind == request.kind && r.media.tmdb_id == request.media.tmdb_id && r.status != DECLINED);
        let others = others.collect();
        let found = if request.status == PENDING {
            None
        } else if request.kind == "tv" {
            self.look_in_sonarr(|s| is_same_series(s, &request), request.created_at, part)
                .await?
        } else {
            self.look_in_radarr(|m| is_same_movie(m, &request), request.created_at)
                .await?
        };
        // By season if there are any to go by, and all of it if not
        let season = part.season();
        if found.is_some() && request.kind == "tv" {
            if !season.is_some_and(|n| has_season(&request, n)) {
                return Err(Refusal::NotFound);
            }
        } else if season.is_some() {
            return Err(Refusal::Changed);
        }
        Ok(Looked {
            title: title(&self.shared.raw.lock().unwrap(), &request),
            requests: vec![request],
            found,
            others,
        })
    }

    async fn look_at_title(&self, kind: storage::Kind, id: i64, part: Part) -> Result<Looked, Refusal> {
        let found = match (kind, part) {
            (storage::Kind::Show, Part::Season(_)) => self.look_in_sonarr(|s| s.id == id, None, part).await?,
            (storage::Kind::Film, Part::All) => self.look_in_radarr(|m| m.id == id, None).await?,
            _ => None,
        };
        let found = found.ok_or(Refusal::NotFound)?;
        let facts = &found.facts;
        if !facts.items.iter().any(|i| i.season == facts.season && i.file.is_some()) {
            return Err(Refusal::NotFound);
        }
        let mut all = if self.shared.apis.seerr.is_some() {
            self.requests().await?
        } else {
            Vec::new()
        };
        all.retain(|r| r.status != DECLINED && found.entry.is_asked_for_by(r));
        // One that's waiting for approval is for getting it again
        let (requests, others) = all
            .into_iter()
            .partition(|r| r.status != PENDING && part.season().is_none_or(|n| has_season(r, n)));
        Ok(Looked {
            title: found.entry.title().to_owned(),
            requests,
            found: Some(found),
            others,
        })
    }

    async fn look_in_sonarr(
        &self,
        is_it: impl Fn(&arr::Series) -> bool,
        asked: Option<Timestamp>,
        part: Part,
    ) -> Result<Option<Found>, Refusal> {
        const APP: &str = "Sonarr";
        let api = used(&self.shared.apis.sonarr, APP)?;
        let series: Vec<arr::Series> = ask(APP, api, "/api/v3/series").await?;
        let Some(series) = series.into_iter().find(is_it) else {
            return Ok(None);
        };
        let id = series.id;
        let (episodes, files, events) = tokio::try_join!(
            async { ask::<Vec<arr::Episode>>(APP, api, &format!("/api/v3/episode?seriesId={id}")).await },
            async { ask(APP, api, &format!("/api/v3/episodefile?seriesId={id}")).await },
            async { ask(APP, api, &format!("/api/v3/history/series?seriesId={id}")).await },
        )?;
        let facts = Facts {
            items: removal::items(&episodes, Timestamp::now()),
            season: part.season().unwrap_or_default(),
            files,
            events,
            ..self.look_at_downloads(APP, api, |q| q.series_id == Some(id)).await?
        };
        Ok(Some(Found {
            app: APP,
            api: api.clone(),
            id,
            entry: Entry::Series(Box::new(series)),
            facts: Facts { asked, ..facts },
        }))
    }

    async fn look_in_radarr(
        &self,
        is_it: impl Fn(&arr::Movie) -> bool,
        asked: Option<Timestamp>,
    ) -> Result<Option<Found>, Refusal> {
        const APP: &str = "Radarr";
        let api = used(&self.shared.apis.radarr, APP)?;
        let movies: Vec<arr::Movie> = ask(APP, api, "/api/v3/movie").await?;
        let Some(movie) = movies.into_iter().find(is_it) else {
            return Ok(None);
        };
        let id = movie.id;
        let (files, events) = tokio::try_join!(
            async { ask::<Vec<arr::MediaFile>>(APP, api, &format!("/api/v3/moviefile?movieId={id}")).await },
            async { ask(APP, api, &format!("/api/v3/history/movie?movieId={id}")).await },
        )?;
        let facts = self.look_at_downloads(APP, api, |q| q.movie_id == Some(id)).await?;
        let item = Item {
            id,
            season: 0,
            file: files.first().map(|f| f.id),
            due: true,
        };
        Ok(Some(Found {
            app: APP,
            api: api.clone(),
            id,
            entry: Entry::Movie(Box::new(movie)),
            facts: Facts {
                items: vec![item],
                files,
                events,
                asked,
                ..facts
            },
        }))
    }

    async fn look_at_downloads(
        &self,
        app: &str,
        api: &Api,
        is_mine: impl Fn(&arr::Queued) -> bool,
    ) -> Result<Facts, Refusal> {
        const QBITTORRENT: &str = "qBittorrent";
        let qbittorrent = self.shared.apis.qbittorrent.as_ref();
        let (queue, indexers, torrents) = tokio::try_join!(
            async { ask::<arr::Page<arr::Queued>>(app, api, "/api/v3/queue?pageSize=1000").await },
            async { ask::<Vec<arr::Indexer>>(app, api, "/api/v3/indexer").await },
            async {
                match qbittorrent {
                    Some(api) => ask::<Vec<Torrent>>(QBITTORRENT, api, "/api/v2/torrents/info").await,
                    None => Ok(Vec::new()),
                }
            },
        )?;
        Ok(Facts {
            queue: queue.records.into_iter().filter(is_mine).collect(),
            indexers: removal::indexers(&indexers),
            torrents,
            ..Facts::default()
        })
    }

    fn proposal(&self, looked: &Looked, subject: Subject, part: Part) -> Proposal {
        let is_title = matches!(subject, Subject::Title(..));
        let standing = match &looked.found {
            None => Standing::Asked,
            // Of the library, whatever is here goes
            Some(found) if is_title || removal::is_done(&found.facts) => Standing::Here,
            Some(_) => Standing::OnItsWay,
        };
        let kind = if standing == Standing::Here {
            Kind::Delete
        } else {
            Kind::Cancel
        };
        let name = |r: &Request| {
            let name = r.requested_by.as_ref().and_then(crate::requests::name);
            name.unwrap_or_else(|| "Someone".to_owned())
        };
        let same = |r: &&Request| looked.found.is_some() && part.season().is_none_or(|n| has_season(r, n));
        let askers = if is_title { &looked.requests } else { &looked.others };
        let raw = self.shared.raw.lock().unwrap();
        let mut wishes = raw.wishes.iter();
        Proposal {
            subject,
            part,
            title: looked.title.clone(),
            subtitle: part.season().map(season_name).unwrap_or_default(),
            standing,
            plan: looked
                .found
                .as_ref()
                .map(|f| removal::plan(&f.facts, kind))
                .unwrap_or_default(),
            is_partial: looked.found.as_ref().is_some_and(|f| {
                let mut items = f.facts.items.iter().filter(|i| i.season == f.facts.season);
                items.any(|i| i.file.is_none())
            }),
            others: askers.iter().filter(same).map(name).collect(),
            wished: wishes.any(|w| Subject::Request(w.request) == subject && w.season == part.season()),
        }
    }

    async fn carry_out(&self, looked: &Looked, proposal: &Proposal) -> Result<(), String> {
        let forget_requests = async |is_over: &(dyn Fn(&Request) -> bool + Sync)| {
            for request in looked.requests.iter().filter(|r| is_over(r)) {
                let seerr = used(&self.shared.apis.seerr, "Seerr")?;
                let path = format!("/api/v1/request/{}", request.id);
                let deleted = seerr.send(Method::DELETE, &path, None).await;
                deleted.map_err(|e| format!("Seerr {e}"))?;
            }
            Ok(())
        };
        let Some(found) = &looked.found else {
            return forget_requests(&|_| true).await;
        };
        let Found {
            app, api, id, facts, ..
        } = found;
        let plan = &proposal.plan;
        let change = async |method: Method, path: String, body: Option<Value>| {
            let sent = api.send(method, &path, body.as_ref()).await;
            sent.map_err(|e| format!("{app} {e}"))
        };

        // First that it's no longer wanted, not to have it fetched again
        let season = proposal.part.season();
        let mut others_wanted = false;
        let mut left = Vec::new();
        if let Some(number) = season {
            let mut series: Value = ask(app, api, &format!("/api/v3/series/{id}")).await?;
            for season in series["seasons"].as_array_mut().into_iter().flatten() {
                if season["seasonNumber"] == number {
                    season["monitored"] = json!(false);
                } else if season["monitored"] == true {
                    others_wanted = true;
                    left.extend(season["seasonNumber"].as_i64());
                }
            }
            change(Method::PUT, format!("/api/v3/series/{id}"), Some(series)).await?;
            let episodes: Vec<_> = facts
                .items
                .iter()
                .filter(|i| i.season == number)
                .map(|i| i.id)
                .collect();
            let body = json!({ "episodeIds": episodes, "monitored": false });
            change(Method::PUT, "/api/v3/episode/monitor".to_owned(), Some(body)).await?;
        } else {
            let body = json!({ "movieIds": [id], "monitored": false });
            change(Method::PUT, "/api/v3/movie/editor".to_owned(), Some(body)).await?;
        }

        // Forgotten, it isn't imported when it finishes after all
        for (ids, from_client) in [(&plan.forget, false), (&plan.remove, true)] {
            if !ids.is_empty() {
                let path =
                    format!("/api/v3/queue/bulk?removeFromClient={from_client}&blocklist=false&skipRedownload=true");
                change(Method::DELETE, path, Some(json!({ "ids": ids }))).await?;
            }
        }
        for torrent in &plan.torrents {
            self.let_go(torrent).await.map_err(|e| format!("qBittorrent {e}"))?;
        }

        let stays = |item: &Item| item.file.is_some_and(|f| !plan.files.contains(&f));
        let Some(number) = season else {
            change(
                Method::DELETE,
                format!("/api/v3/movie/{id}?deleteFiles=true&addImportExclusion=false"),
                None,
            )
            .await?;
            return forget_requests(&|_| true).await;
        };
        if !plan.files.is_empty() {
            let body = json!({ "episodeFileIds": plan.files });
            change(Method::DELETE, "/api/v3/episodefile/bulk".to_owned(), Some(body)).await?;
        }
        // The show itself only if it was here for this alone
        let is_empty = !facts.items.iter().any(stays);
        if is_empty && !others_wanted && looked.others.is_empty() {
            change(Method::DELETE, format!("/api/v3/series/{id}?deleteFiles=true"), None).await?;
        }
        // Seerr can't take a season out of a request: it goes with the last
        left.extend(facts.items.iter().filter(|i| stays(i)).map(|i| i.season));
        forget_requests(&|request| {
            let seasons = request.seasons.iter().map(|s| s.season_number);
            !seasons
                .filter(|n| *n != number || plan.kept > 0)
                .any(|n| left.contains(&n))
        })
        .await
    }

    pub(crate) async fn let_go(&self, torrent: &Leaving) -> Result<(), String> {
        let Some(api) = &self.shared.apis.qbittorrent else {
            return Ok(());
        };
        let hash = torrent.hash.as_str();
        let seed = async |minutes| {
            let tag = removal::tag(minutes);
            api.form("/api/v2/torrents/addTags", &[("hashes", hash), ("tags", &tag)])
                .await
        };
        match torrent.fate {
            Fate::Remove => delete(api, hash).await,
            Fate::RemoveIfBarely(minutes) => {
                // Marked first: whatever goes wrong here, it seeds
                seed(Some(minutes)).await?;
                api.form("/api/v2/torrents/stop", &[("hashes", hash)]).await?;
                tokio::time::sleep(Duration::from_secs(2)).await;
                let now: Vec<Torrent> = api.get(&format!("/api/v2/torrents/info?hashes={hash}")).await?;
                match now.first() {
                    None => Ok(()),
                    Some(torrent) if removal::is_barely(torrent) => delete(api, hash).await,
                    Some(_) => api.form("/api/v2/torrents/start", &[("hashes", hash)]).await,
                }
            }
            Fate::Seed(minutes) => seed(minutes).await,
            Fate::Shared | Fate::Unknown => Ok(()),
        }
    }

    /// Removes the marked torrents that have seeded enough.
    pub(crate) async fn sweep(&self) {
        let Some(api) = &self.shared.apis.qbittorrent else {
            return;
        };
        let _one = self.shared.removing.lock().await;
        let Ok(torrents) = api.get::<Vec<Torrent>>("/api/v2/torrents/info").await else {
            return;
        };
        for torrent in &torrents {
            let Some(sweep) = removal::sweep(torrent) else { continue };
            {
                // Asked for again since, and about to be imported
                let raw = self.shared.raw.lock().unwrap();
                let queues = [&raw.sonarr_queue, &raw.radarr_queue];
                let is_known = queues.iter().all(|q| !q.used_but_unknown());
                let mut queued = queues
                    .iter()
                    .flat_map(|q| &q.data)
                    .filter_map(|q| q.download_id.as_deref());
                if !is_known || queued.any(|id| id.eq_ignore_ascii_case(&torrent.hash)) {
                    continue;
                }
            }
            let done = match sweep {
                Sweep::Remove => delete(api, &torrent.hash).await,
                Sweep::Start => api.form("/api/v2/torrents/start", &[("hashes", &torrent.hash)]).await,
            };
            let what = if sweep == Sweep::Remove {
                "removed, having seeded"
            } else {
                "started again, to seed"
            };
            match done {
                Ok(()) => println!("removal: {what}: {}", torrent.name),
                Err(error) => println!("removal: {}: qBittorrent {error}", torrent.name),
            }
        }
    }

    fn wish(&self, change: impl FnOnce(&mut Vec<Wish>)) -> Result<(), String> {
        let mut wishes = self.shared.raw.lock().unwrap().wishes.clone();
        change(&mut wishes);
        if let Some(path) = &self.shared.wishes {
            write_whole(path, &wishes).map_err(|e| format!("This page can't save it: {e}"))?;
        }
        self.shared.update(|raw| raw.wishes = wishes);
        Ok(())
    }
}

async fn delete(api: &Api, hash: &str) -> Result<(), String> {
    api.form("/api/v2/torrents/delete", &[("hashes", hash), ("deleteFiles", "true")])
        .await
}

pub(crate) fn read_wishes(path: &Path) -> Vec<Wish> {
    let Ok(text) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        eprintln!("status: {}: {error}", path.display());
        Vec::new()
    })
}

/// As JSON: all of it, or the file stays as it was.
pub fn write_whole<T: Serialize>(path: &Path, what: &T) -> std::io::Result<()> {
    let new = path.with_extension("new");
    fs::write(&new, serde_json::to_vec_pretty(what)?)?;
    fs::rename(new, path)
}

/// For the log: who removed what.
fn describe(user: &User, proposal: &Proposal, want: Want, only_list: bool) {
    let Proposal {
        title, subtitle, plan, ..
    } = proposal;
    let how = if only_list {
        " (only listed, nothing is changed)"
    } else {
        ""
    };
    println!(
        "removal{how}: {} wants to {want:?} {title} {subtitle} ({:?})",
        user.name, proposal.subject
    );
    println!(
        "removal{how}: files to delete: {:?}; {} from before stay; queue entries to forget: {:?}, to remove: {:?}",
        plan.files, plan.kept, plan.forget, plan.remove
    );
    for torrent in &plan.torrents {
        println!(
            "removal{how}: torrent {:?}: {} ({})",
            torrent.fate, torrent.name, torrent.hash
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_their_own() {
        let user = |admin| User {
            id: "0A1B2C3D-4E5F-6071-8293-A4B5C6D7E8F9".into(),
            name: "Ada".into(),
            admin,
        };
        assert!(user(false).may_remove(Some("0a1b2c3d4e5f60718293a4b5c6d7e8f9")));
        assert!(!user(false).may_remove(Some("ffffffffffffffffffffffffffffffff")));
        assert!(!user(false).may_remove(Some("")));
        // One that isn't from Jellyfin
        assert!(!user(false).may_remove(None));
        assert!(user(true).may_remove(None));
    }

    #[test]
    fn parts() {
        assert_eq!(Part::parse("all"), Some(Part::All));
        assert_eq!(Part::parse("2"), Some(Part::Season(2)));
        assert_eq!(Part::parse("-1"), None);
        assert_eq!(Part::parse("x"), None);
        assert_eq!(Part::Season(2).to_string(), "2");
    }
}
