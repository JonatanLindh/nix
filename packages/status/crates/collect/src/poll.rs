//! Asking the services, each at its own pace.

use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use futures_util::{StreamExt, future::join_all};
use jiff::{SignedDuration, Timestamp};
use tokio::{
    sync::{Notify, watch},
    time::timeout,
};

use crate::{
    Snapshot,
    config::{Config, Removals},
    http::{Api, explain},
    posters::{Poster, PosterImage, Posters},
    raw::{Indexers, Library, Raw, Watching, arr, jellyfin, prowlarr, qbittorrent, seerr},
    remove::User,
    streams, system,
};

/// Downloads and streams, while someone is looking.
const FAST: Duration = Duration::from_secs(5);
/// Requests: whoever just made one comes to look for it.
const SOON: Duration = Duration::from_secs(15);
/// Libraries and health; and everything while nobody is.
const SLOW: Duration = Duration::from_secs(60);
/// Who watched what: a long list, and nobody waits for it.
const WATCHED: Duration = Duration::from_secs(10 * 60);
const RECENT: SignedDuration = SignedDuration::from_hours(24 * 14);
/// A transcode's log starts with its command; the rest is progress.
const LOG_START: usize = 512 * 1024;

/// Polls the services, for as long as the process runs.
#[derive(Clone)]
pub struct Collector {
    pub(crate) shared: Arc<Shared>,
}

/// The services that removing something changes.
pub(crate) struct Apis {
    pub seerr: Option<Api>,
    pub sonarr: Option<Api>,
    pub radarr: Option<Api>,
    pub qbittorrent: Option<Api>,
}

pub(crate) struct Shared {
    pub raw: Mutex<Raw>,
    pub apis: Apis,
    pub removals: Removals,
    /// What people asked to have deleted
    pub wishes: Option<PathBuf>,
    /// One at a time
    pub removing: tokio::sync::Mutex<()>,
    snapshot: watch::Sender<Arc<Snapshot>>,
    /// Someone started looking, or something was changed.
    pub watched: Notify,
    posters: Posters,
    jellyfin: Option<String>,
}

impl Collector {
    pub fn start(config: Config) -> Self {
        let arr = |e: &crate::config::Endpoint| Api::new(e, "x-api-key", "", "");
        let seerr = config.seerr.as_ref().map(arr);
        let sonarr = config.sonarr.as_ref().map(arr);
        let radarr = config.radarr.as_ref().map(arr);
        let prowlarr = config.prowlarr.as_ref().map(arr);
        let qbittorrent = config
            .qbittorrent
            .as_ref()
            .map(|e| Api::new(e, "authorization", "Bearer ", ""));
        let jellyfin = config
            .jellyfin
            .as_ref()
            .map(|e| Api::new(e, "authorization", "MediaBrowser Token=\"", "\""));

        let mut raw = Raw::default();
        raw.seerr.used = seerr.is_some();
        raw.sonarr.used = sonarr.is_some();
        raw.radarr.used = radarr.is_some();
        raw.sonarr_queue.used = sonarr.is_some();
        raw.radarr_queue.used = radarr.is_some();
        raw.prowlarr.used = prowlarr.is_some();
        raw.torrents.used = qbittorrent.is_some();
        raw.sessions.used = jellyfin.is_some();
        raw.watching.used = jellyfin.is_some();
        raw.system.used = true;

        let wishes = config.state.as_ref().map(|dir| dir.join("wishes.json"));
        raw.wishes = wishes.as_deref().map(crate::remove::read_wishes).unwrap_or_default();

        let shared = Arc::new(Shared {
            apis: Apis {
                seerr: seerr.clone(),
                sonarr: sonarr.clone(),
                radarr: radarr.clone(),
                qbittorrent: qbittorrent.clone(),
            },
            removals: config.removals,
            wishes,
            removing: tokio::sync::Mutex::new(()),
            snapshot: watch::Sender::new(Arc::new(Snapshot::build(&raw, Timestamp::now()))),
            raw: Mutex::new(raw),
            watched: Notify::new(),
            posters: Posters::new(sonarr.clone(), radarr.clone()),
            jellyfin: config.jellyfin.as_ref().map(|e| e.url.clone()),
        });

        if let Some(api) = seerr {
            every(&shared, SOON, move |shared| {
                let api = api.clone();
                async move {
                    let answer = requests(&api).await;
                    if let Ok(requests) = &answer {
                        details(&api, &shared, requests).await;
                    }
                    shared.update(|raw| raw.seerr.update(answer));
                }
            });
        }
        if let Some(api) = sonarr {
            let queue = api.clone();
            every(&shared, FAST, move |shared| {
                let api = queue.clone();
                async move {
                    let answer = queue_and_missing(&api, "&includeEpisode=true").await;
                    shared.update(|raw| {
                        let queue = answer.map(|(queue, missing)| {
                            raw.sonarr_missing = missing;
                            queue
                        });
                        raw.sonarr_queue.update(queue);
                    });
                }
            });
            let known = Arc::new(tokio::sync::Mutex::new(HashMap::new()));
            every(&shared, SLOW, move |shared| {
                let (api, known) = (api.clone(), known.clone());
                async move {
                    let answer = library(&api, "series", "&includeEpisode=true").await;
                    let files = match &answer {
                        Ok(library) => Some(files(&api, &library.items, &mut *known.lock().await).await),
                        Err(_) => None,
                    };
                    shared.update(|raw| {
                        raw.sonarr.update(answer);
                        raw.sonarr_files = files.unwrap_or_else(|| std::mem::take(&mut raw.sonarr_files));
                    });
                }
            });
        }
        if let Some(api) = radarr {
            let queue = api.clone();
            every(&shared, FAST, move |shared| {
                let api = queue.clone();
                async move {
                    let answer = queue_and_missing(&api, "").await;
                    shared.update(|raw| {
                        let queue = answer.map(|(queue, missing)| {
                            raw.radarr_missing = missing;
                            queue
                        });
                        raw.radarr_queue.update(queue);
                    });
                }
            });
            every(&shared, SLOW, move |shared| {
                let api = api.clone();
                async move {
                    let answer = library(&api, "movie", "").await;
                    shared.update(|raw| raw.radarr.update(answer));
                }
            });
        }
        if let Some(api) = prowlarr {
            every(&shared, SLOW, move |shared| {
                let api = api.clone();
                async move {
                    let answer = indexers(&api).await;
                    shared.update(|raw| raw.prowlarr.update(answer));
                }
            });
        }
        if let Some(api) = qbittorrent {
            every(&shared, FAST, move |shared| {
                let api = api.clone();
                async move {
                    let answer = api.get::<Vec<qbittorrent::Torrent>>("/api/v2/torrents/info").await;
                    shared.update(|raw| raw.torrents.update(answer));
                }
            });
        }
        if let Some(api) = jellyfin {
            let last = Arc::new(Mutex::new(None::<Instant>));
            let watching_api = api.clone();
            every(&shared, SLOW, move |shared| {
                let (api, last) = (watching_api.clone(), last.clone());
                async move {
                    if last.lock().unwrap().is_some_and(|at| at.elapsed() < WATCHED) {
                        return;
                    }
                    let answer = watching(&api).await;
                    // What failed is tried again sooner
                    *last.lock().unwrap() = answer.is_ok().then(Instant::now);
                    shared.update(|raw| raw.watching.update(answer));
                }
            });
            let logs = Arc::new(tokio::sync::Mutex::new(HashMap::new()));
            every(&shared, FAST, move |shared| {
                let (api, logs) = (api.clone(), logs.clone());
                async move {
                    let answer = api
                        .get::<Vec<jellyfin::Session>>("/Sessions?activeWithinSeconds=600")
                        .await;
                    let tonemaps = match &answer {
                        Ok(sessions) => tonemaps(&api, sessions, &mut *logs.lock().await).await,
                        Err(_) => HashMap::new(),
                    };
                    shared.update(|raw| {
                        raw.sessions.update(answer);
                        raw.tonemaps = tonemaps;
                    });
                }
            });
        }
        if config.removals == Removals::On {
            let collector = Self { shared: shared.clone() };
            every(&shared, SLOW, move |_| {
                let collector = collector.clone();
                async move { collector.sweep().await }
            });
        }
        let config = Arc::new(config);
        every(&shared, SLOW, move |shared| {
            let config = config.clone();
            async move {
                let answer = system::system(&config).await;
                shared.update(|raw| raw.system.update(answer));
            }
        });
        Self { shared }
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.shared.snapshot.borrow().clone()
    }

    /// The snapshot as it changes; the services are asked more often as long
    /// as someone has one of these.
    pub fn subscribe(&self) -> watch::Receiver<Arc<Snapshot>> {
        let first = self.shared.snapshot.receiver_count() == 0;
        let receiver = self.shared.snapshot.subscribe();
        if first {
            self.shared.watched.notify_waiters();
        }
        receiver
    }

    pub async fn poster(&self, poster: &Poster) -> Option<PosterImage> {
        self.shared.posters.get(poster).await
    }

    /// Whose Jellyfin name and password these are, if they're right. The
    /// session Jellyfin starts for it is ended again.
    pub async fn jellyfin_user(&self, name: &str, password: &str) -> Result<Option<User>, String> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Login {
            access_token: String,
            user: Account,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Account {
            id: String,
            name: String,
            policy: Policy,
        }
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Policy {
            is_administrator: bool,
        }
        const DEVICE: &str =
            "MediaBrowser Client=\"Status\", Device=\"Status page\", DeviceId=\"status-page\", Version=\"1\"";

        let base = self.shared.jellyfin.as_ref().ok_or("isn't set up")?;
        let client = crate::http::client(Default::default());
        let response = client
            .post(format!("{base}/Users/AuthenticateByName"))
            .header("authorization", DEVICE)
            .json(&serde_json::json!({ "Username": name, "Pw": password }))
            .send()
            .await
            .map_err(explain)?;
        if matches!(response.status().as_u16(), 400 | 401 | 403) {
            return Ok(None);
        }
        let login: Login = response
            .error_for_status()
            .map_err(explain)?
            .json()
            .await
            .map_err(explain)?;
        let _ = client
            .post(format!("{base}/Sessions/Logout"))
            .header("authorization", format!("{DEVICE}, Token=\"{}\"", login.access_token))
            .send()
            .await;
        Ok(Some(User {
            id: login.user.id,
            name: login.user.name,
            admin: login.user.policy.is_administrator,
        }))
    }
}

impl Shared {
    pub fn update(&self, change: impl FnOnce(&mut Raw)) {
        // The lock is held until it's sent, so an older one can't come after
        let mut raw = self.raw.lock().unwrap();
        change(&mut raw);
        let snapshot = Snapshot::build(&raw, Timestamp::now());
        self.snapshot.send_if_modified(|current| {
            let changed = **current != snapshot;
            if changed {
                *current = Arc::new(snapshot);
            }
            changed
        });
    }
}

/// Asks again and again: at `pace` while someone is looking, slowly
/// otherwise, and at once when someone starts to.
fn every<F>(shared: &Arc<Shared>, pace: Duration, ask: impl Fn(Arc<Shared>) -> F + Send + 'static)
where
    F: Future<Output = ()> + Send,
{
    let shared = shared.clone();
    tokio::spawn(async move {
        loop {
            // Before asking, not to miss someone who comes meanwhile
            let watched = shared.watched.notified();
            ask(shared.clone()).await;
            let looking = shared.snapshot.receiver_count() > 0;
            let _ = timeout(if looking { pace } else { SLOW }, watched).await;
        }
    });
}

async fn requests(api: &Api) -> Result<Vec<seerr::Request>, String> {
    let page: seerr::Page = api.get("/api/v1/request?take=100&sort=added").await?;
    Ok(page.results)
}

/// Titles and posters, which the requests don't have; asked for once each.
async fn details(api: &Api, shared: &Shared, requests: &[seerr::Request]) {
    let mut wanted: Vec<_> = {
        let raw = shared.raw.lock().unwrap();
        let ids = requests.iter().filter_map(|r| Some((r.kind.clone(), r.media.tmdb_id?)));
        ids.filter(|id| !raw.details.contains_key(id)).collect()
    };
    wanted.sort();
    wanted.dedup();
    // A few at a time: Seerr asks TMDB for each
    for some in wanted.chunks(8) {
        let found = join_all(some.iter().map(|(kind, id)| async move {
            let kind_path = if kind == "tv" { "tv" } else { "movie" };
            let details = api.get::<seerr::Details>(&format!("/api/v1/{kind_path}/{id}")).await;
            Some(((kind.clone(), *id), details.ok()?))
        }));
        let found = found.await;
        shared.raw.lock().unwrap().details.extend(found.into_iter().flatten());
    }
}

/// What's downloading, and then what's missing: in that order, so something
/// imported in between is in neither, rather than missing for a moment.
async fn queue_and_missing<T: serde::de::DeserializeOwned>(
    api: &Api,
    include: &str,
) -> Result<(Vec<arr::Queued>, Vec<T>), String> {
    let queue: arr::Page<_> = api.get(&format!("/api/v3/queue?pageSize=1000{include}")).await?;
    let missing: arr::Page<_> = api.get("/api/v3/wanted/missing?pageSize=1000&monitored=true").await?;
    Ok((queue.records, missing.records))
}

async fn library<T: serde::de::DeserializeOwned>(api: &Api, items: &str, include: &str) -> Result<Library<T>, String> {
    // To the second: it goes into the address as it is
    let since = (Timestamp::now() - RECENT).strftime("%Y-%m-%dT%H:%M:%SZ");
    let (items, imports, health) = tokio::join!(
        async { api.get(&format!("/api/v3/{items}")).await },
        // 3 is downloadFolderImported, in both
        async {
            api.get(&format!("/api/v3/history/since?date={since}&eventType=3{include}"))
                .await
        },
        api.get("/api/v3/health"),
    );
    Ok(Library {
        items: items?,
        imports: imports?,
        health: health?,
    })
}

/// Each show's files, asked for again when their number or size changed.
/// `known` keeps those of last time, with what they were of.
async fn files(
    api: &Api,
    series: &[arr::Series],
    known: &mut HashMap<i64, ((i64, i64), Vec<arr::MediaFile>)>,
) -> HashMap<i64, Vec<arr::MediaFile>> {
    let size = |s: &arr::Series| {
        let seasons = s.seasons.iter().map(|s| &s.statistics);
        seasons.fold((0, 0), |(files, size), s| {
            (files + s.episode_file_count, size + s.size_on_disk)
        })
    };
    known.retain(|id, _| series.iter().any(|s| s.id == *id));
    let changed = series
        .iter()
        .filter(|s| size(s).0 > 0 && known.get(&s.id).is_none_or(|k| k.0 != size(s)));
    let changed: Vec<_> = changed.collect();
    for some in changed.chunks(4) {
        let found = join_all(some.iter().map(|s| async move {
            let files = api.get(&format!("/api/v3/episodefile?seriesId={}", s.id)).await;
            Some((s.id, (size(s), files.ok()?)))
        }));
        known.extend(found.await.into_iter().flatten());
    }
    known.iter().map(|(id, (_, files))| (*id, files.clone())).collect()
}

async fn watching(api: &Api) -> Result<Watching, String> {
    // Films in a collection are otherwise hidden behind it
    const ITEMS: &str =
        "/Items?recursive=true&collapseBoxSetItems=false&enableImages=false&enableTotalRecordCount=false";
    let library: jellyfin::Items = api
        .get(&format!("{ITEMS}&includeItemTypes=Movie,Series&fields=ProviderIds"))
        .await?;
    let users: Vec<jellyfin::User> = api.get("/Users").await?;
    let mut people = Vec::new();
    for user in users {
        let mut items = Vec::new();
        // To the end, and what they're in the middle of
        for filter in ["IsPlayed", "IsResumable"] {
            let path = format!(
                "{ITEMS}&includeItemTypes=Movie,Episode&filters={filter}&userId={}",
                user.id
            );
            items.extend(api.get::<jellyfin::Items>(&path).await?.items);
        }
        people.push((user.name, items));
    }
    Ok(Watching {
        library: library.items,
        people,
    })
}

async fn indexers(api: &Api) -> Result<Indexers, String> {
    let (indexers, statuses, health) = tokio::join!(
        api.get::<Vec<prowlarr::Indexer>>("/api/v1/indexer"),
        api.get::<Vec<prowlarr::IndexerStatus>>("/api/v1/indexerstatus"),
        api.get("/api/v1/health"),
    );
    Ok(Indexers {
        indexers: indexers?,
        statuses: statuses?,
        health: health?,
    })
}

/// Which sessions are being tone mapped, from the logs of their transcodes.
/// `known` keeps what each log said: a transcode's command doesn't change,
/// and seeking or switching tracks starts a new one, with a new log.
async fn tonemaps(
    api: &Api,
    sessions: &[jellyfin::Session],
    known: &mut HashMap<String, bool>,
) -> HashMap<String, Option<bool>> {
    let wanted: Vec<_> = sessions.iter().filter(|s| streams::may_tonemap(s)).collect();
    if wanted.is_empty() {
        known.clear();
        return HashMap::new();
    }
    let mut logs: Vec<jellyfin::LogFile> = api.get("/System/Logs").await.unwrap_or_default();
    logs.sort_by_key(|l| std::cmp::Reverse(l.date_created));

    let mut found = HashMap::new();
    for session in &wanted {
        let source = session.play_state.media_source_id.as_deref().unwrap_or_default();
        // Two playing the same file: no telling whose log is whose
        let alone = wanted
            .iter()
            .filter(|s| s.play_state.media_source_id.as_deref() == Some(source))
            .count()
            == 1;
        let log = logs
            .iter()
            .find(|l| alone && !source.is_empty() && is_transcode_of(&l.name, source));
        let tonemapped = match log {
            None => None,
            Some(log) => match known.get(&log.name) {
                Some(known) => Some(*known),
                None => {
                    let start = log_start(api, &log.name).await.unwrap_or_default();
                    let tonemapped = streams::tonemaps(&start);
                    if let Some(tonemapped) = tonemapped {
                        known.insert(log.name.clone(), tonemapped);
                    }
                    tonemapped
                }
            },
        };
        found.insert(session.id.clone(), tonemapped);
    }
    found
}

/// "FFmpeg.Transcode-2026-12-26_12-00-00_<media source>_1a2b3c4d.log"
fn is_transcode_of(log: &str, source: &str) -> bool {
    let plain = |id: &str| id.replace('-', "").to_lowercase();
    let mut parts = log.rsplit('_').skip(1);
    log.starts_with("FFmpeg.Transcode-") && parts.next().is_some_and(|id| plain(id) == plain(source))
}

async fn log_start(api: &Api, name: &str) -> Option<String> {
    let request = api.request("/System/Logs/Log").query(&[("name", name)]);
    let response = request.send().await.ok()?.error_for_status().ok()?;
    let mut stream = response.bytes_stream();
    let mut start = Vec::new();
    while let Some(Ok(chunk)) = stream.next().await {
        start.extend_from_slice(&chunk);
        if start.len() >= LOG_START {
            break;
        }
    }
    Some(String::from_utf8_lossy(&start).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_belongs_to_its_file() {
        let log = "FFmpeg.Transcode-2026-12-26_12-00-00_0a1b2c3d4e5f60718293a4b5c6d7e8f9_1a2b3c4d.log";
        assert!(is_transcode_of(log, "0a1b2c3d4e5f60718293a4b5c6d7e8f9"));
        assert!(is_transcode_of(log, "0A1B2C3D-4E5F-6071-8293-A4B5C6D7E8F9"));
        assert!(!is_transcode_of(log, "ffffffffffffffffffffffffffffffff"));
        assert!(!is_transcode_of("log_20261226.log", "log"));
    }
}
