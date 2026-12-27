//! A download that Sonarr or Radarr won't import because it prefers what's
//! already here: what's in the two files, and going with either.
//!
//! It scores releases by their names, so it can be wrong about which is
//! better; and a repack is fetched whatever its score, but not imported.
//!
//! As in [`crate::remove`], everything is asked anew before it's done.

use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};

use crate::{
    Collector, Refusal, Removals, User,
    downloads::{Target, names},
    http::Api,
    media::{self, Media},
    raw::{
        arr::{self, Importable, Queued, StoredFile},
        qbittorrent::Torrent,
    },
    removal::{self, Leaving},
    remove::{ask, used},
};

/// How long to wait for an import: a hardlink, unless it has to be copied.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    Sonarr,
    Radarr,
}

impl App {
    /// As in the page's address.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "sonarr" => Some(Self::Sonarr),
            "radarr" => Some(Self::Radarr),
            _ => None,
        }
    }

    pub fn path(self) -> &'static str {
        match self {
            Self::Sonarr => "sonarr",
            Self::Radarr => "radarr",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Sonarr => "Sonarr",
            Self::Radarr => "Radarr",
        }
    }
}

/// One of the two.
#[derive(Debug, Clone, PartialEq)]
pub struct Copy {
    /// The file's name
    pub name: String,
    pub size: i64,
    pub score: Option<i64>,
    pub media: Option<Media>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub app: App,
    pub download: String,
    pub title: String,
    /// "Season 1 E02", or a film's year
    pub subtitle: String,
    /// What it was made in, in English: "Japanese"
    pub language: Option<String>,
    /// The id of the file that's here, to tell if it's still the same
    pub current: i64,
    pub here: Copy,
    pub new: Copy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    New,
    /// What's here, and never this release again
    Here,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chosen {
    Replaced,
    /// It's still at it
    Replacing,
    Kept,
}

/// Why an import was refused, if only for what's here being better.
pub fn is_no_upgrade(reason: &str) -> bool {
    const REASONS: [&str; 3] = [
        "Not an upgrade for existing",
        "Not a quality revision upgrade for existing",
        "Not a Custom Format upgrade for existing",
    ];
    REASONS.iter().any(|r| reason.trim_start().starts_with(r))
}

struct Looked<'a> {
    app: App,
    api: &'a Api,
    entry: Queued,
    new: Importable,
    here: StoredFile,
}

impl Collector {
    pub async fn compare(&self, user: &User, app: App, download: &str) -> Result<Comparison, Refusal> {
        let looked = self.look_at_both(user, app, download).await?;
        let (here, new) = tokio::join!(media::read(&looked.here.path), media::read(&looked.new.path));
        let copy = |path: &str, size, score, media| Copy {
            name: path.rsplit('/').next().unwrap_or_default().to_owned(),
            size,
            score,
            media,
        };
        let (title, subtitle) = self.name(&looked);
        Ok(Comparison {
            app,
            download: download.to_owned(),
            title,
            subtitle,
            language: looked.language(),
            current: looked.here.id,
            here: copy(
                &looked.here.path,
                looked.here.size,
                looked.here.custom_format_score,
                here,
            ),
            new: copy(&looked.new.path, looked.new.size, looked.new.custom_format_score, new),
        })
    }

    /// `current` is the file that was compared with.
    pub async fn choose(
        &self,
        user: &User,
        app: App,
        download: &str,
        current: i64,
        pick: Pick,
    ) -> Result<Chosen, Refusal> {
        let _one = self.shared.removing.lock().await;
        let looked = self.look_at_both(user, app, download).await?;
        if looked.here.id != current {
            return Err(Refusal::Changed);
        }
        let (title, subtitle) = self.name(&looked);
        println!(
            "choice: {} picks {pick:?} for {title} {subtitle}: here {}, new {}",
            user.name, looked.here.path, looked.new.path
        );
        let done = match pick {
            Pick::New => looked.import().await,
            Pick::Here => self.turn_down(&looked).await,
        };
        // What the pages show of it has changed, also if it failed halfway
        self.shared.watched.notify_waiters();
        if let Err(error) = &done {
            println!("choice: failed: {error}");
        }
        Ok(done?)
    }

    fn name(&self, looked: &Looked) -> (String, String) {
        let entry = &looked.entry;
        let raw = self.shared.raw.lock().unwrap();
        let target = match (entry.movie_id, entry.series_id) {
            (Some(movie), _) => Target::Movie(movie),
            (_, series) => Target::Season(series.unwrap_or_default(), entry.season_number.unwrap_or_default()),
        };
        let (title, mut subtitle) = names(&raw, target);
        if !looked.new.episodes.is_empty() {
            let numbers = looked.new.episodes.iter().map(|e| e.episode_number);
            subtitle = format!("{subtitle} {}", crate::downloads::episodes(numbers));
        }
        (title.or(entry.title.clone()).unwrap_or_default(), subtitle)
    }

    async fn look_at_both(&self, user: &User, app: App, download: &str) -> Result<Looked<'_>, Refusal> {
        if !user.admin {
            return Err(Refusal::NotAllowed);
        }
        let apis = &self.shared.apis;
        let name = app.name();
        let api = match app {
            App::Sonarr => used(&apis.sonarr, name)?,
            App::Radarr => used(&apis.radarr, name)?,
        };
        let queue: arr::Page<Queued> = ask(name, api, "/api/v3/queue?pageSize=1000&includeEpisode=true").await?;
        let mut entries = queue
            .records
            .into_iter()
            .filter(|q| q.download_id.as_deref() == Some(download));
        let entry = entries.next().ok_or(Refusal::NotFound)?;
        // An id is letters and digits; this one is in an address next
        if entries.next().is_some() || !download.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(Refusal::NotFound);
        }
        let path = format!("/api/v3/manualimport?downloadId={download}&filterExistingFiles=true");
        let files: Vec<Importable> = ask(name, api, &path).await?;
        let new = the_one(files).ok_or(Refusal::Changed)?;
        let here = match app {
            App::Sonarr => {
                let mut ids: Vec<_> = new.episodes.iter().map(|e| e.episode_file_id).collect();
                ids.dedup();
                let [id] = ids[..] else {
                    return Err(Refusal::Changed);
                };
                // 0 without one: then there's nothing to choose between
                if id == 0 {
                    return Err(Refusal::Changed);
                }
                ask::<StoredFile>(name, api, &format!("/api/v3/episodefile/{id}")).await?
            }
            App::Radarr => {
                let id = new.movie.as_ref().map(|m| m.id).unwrap_or_default();
                let path = format!("/api/v3/moviefile?movieId={id}");
                let files: Vec<StoredFile> = ask(name, api, &path).await?;
                files.into_iter().next().ok_or(Refusal::Changed)?
            }
        };
        Ok(Looked {
            app,
            api,
            entry,
            new,
            here,
        })
    }

    async fn turn_down(&self, looked: &Looked<'_>) -> Result<Chosen, String> {
        let Looked { app, api, entry, .. } = looked;
        let hash = entry.download_id.clone().unwrap_or_default();
        // How it goes on seeding, before the queue forgets where it's from
        let leaving = match (&self.shared.apis.qbittorrent, self.shared.removals) {
            // Only then is what's marked removed later
            (Some(qbittorrent), Removals::On) => {
                let indexers: Vec<arr::Indexer> = ask(app.name(), api, "/api/v3/indexer").await?;
                let source = entry
                    .indexer
                    .as_ref()
                    .and_then(|name| removal::indexers(&indexers).get(name).copied());
                let torrents: Vec<Torrent> = ask("qBittorrent", qbittorrent, "/api/v2/torrents/info").await?;
                torrents
                    .iter()
                    .find(|t| t.hash.eq_ignore_ascii_case(&hash))
                    .map(|torrent| Leaving {
                        hash: torrent.hash.clone(),
                        name: torrent.name.clone(),
                        size: torrent.size,
                        fate: removal::fate(torrent, source),
                    })
            }
            _ => None,
        };
        // Blocklisted, not to be fetched again at the next look; and without
        // looking for another, since there's one here
        let path = format!(
            "/api/v3/queue/{}?removeFromClient=false&blocklist=true&skipRedownload=true",
            entry.id
        );
        let sent = api.send(Method::DELETE, &path, None).await;
        sent.map_err(|e| format!("{} {e}", app.name()))?;
        if let Some(leaving) = leaving {
            self.let_go(&leaving).await.map_err(|e| format!("qBittorrent {e}"))?;
        }
        Ok(Chosen::Kept)
    }
}

/// The file there's a choice about, if it's the only one and nothing else is
/// wrong with it.
fn the_one(files: Vec<Importable>) -> Option<Importable> {
    let [file] = <[_; 1]>::try_from(files).ok()?;
    let is_choice = !file.rejections.is_empty() && file.rejections.iter().all(|r| is_no_upgrade(&r.reason));
    is_choice.then_some(file)
}

/// What Sonarr's and Radarr's own page for it sends.
fn import_command(new: &Importable, download: &str) -> Value {
    let mut file = json!({
        "path": new.path,
        "folderName": new.folder_name,
        "quality": new.quality,
        "languages": new.languages,
        "releaseGroup": new.release_group,
        "indexerFlags": new.indexer_flags,
        "downloadId": download,
    });
    if let Some(movie) = &new.movie {
        file["movieId"] = json!(movie.id);
    }
    if let Some(series) = &new.series {
        file["seriesId"] = json!(series.id);
        file["episodeIds"] = new.episodes.iter().map(|e| e.id).collect();
        if let Some(kind) = &new.release_type {
            file["releaseType"] = kind.clone();
        }
    }
    json!({ "name": "ManualImport", "importMode": "auto", "files": [file] })
}

impl Looked<'_> {
    fn language(&self) -> Option<String> {
        let series = self.new.series.as_ref().and_then(|s| s.original_language.as_ref());
        let movie = self.new.movie.as_ref().and_then(|m| m.original_language.as_ref());
        series.or(movie)?.name.clone()
    }

    async fn import(&self) -> Result<Chosen, String> {
        let Self { app, api, .. } = self;
        let name = app.name();
        let download = self.entry.download_id.as_deref().unwrap_or_default();
        let command = import_command(&self.new, download);
        let sent = api.post::<arr::Command>("/api/v3/command", &command).await;
        let id = sent.map_err(|e| format!("{name} {e}"))?.id;

        let started = tokio::time::Instant::now();
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let command: arr::Command = ask(name, api, &format!("/api/v3/command/{id}")).await?;
            match command.status.as_str() {
                "completed" => break,
                "queued" | "started" if started.elapsed() < PATIENCE => {}
                "queued" | "started" => return Ok(Chosen::Replacing),
                _ => return Err(format!("{name} couldn't import it")),
            }
        }
        // It's "completed" too when it imported nothing
        if self.file_now().await? == Some(self.here.id) {
            return Err(format!("{name} didn't import it"));
        }
        Ok(Chosen::Replaced)
    }

    /// The id of the file that's here by now.
    async fn file_now(&self) -> Result<Option<i64>, String> {
        let Self { app, api, new, .. } = self;
        if let Some(movie) = &new.movie {
            let path = format!("/api/v3/moviefile?movieId={}", movie.id);
            let files: Vec<StoredFile> = ask(app.name(), api, &path).await?;
            return Ok(files.first().map(|f| f.id));
        }
        let Some(episode) = new.episodes.first() else {
            return Ok(None);
        };
        let path = format!("/api/v3/episode/{}", episode.id);
        let episode: arr::Episode = ask(app.name(), api, &path).await?;
        Ok(Some(episode.episode_file_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOWER: &str = "Not a Custom Format upgrade for existing episode file(s). New: [A] (1) do not improve on …";

    fn file(rejections: &[&str]) -> Importable {
        let rejections: Vec<_> = rejections
            .iter()
            .map(|r| json!({ "reason": r, "type": "permanent" }))
            .collect();
        serde_json::from_value(json!({
            "path": "/downloads/a.mkv", "folderName": "a", "size": 7, "releaseGroup": "GROUP", "indexerFlags": 1,
            "quality": { "quality": { "id": 18 }, "revision": { "version": 2 } }, "languages": [{ "id": 1 }],
            "releaseType": "singleEpisode", "series": { "id": 4 }, "episodes": [{ "id": 40106, "episodeFileId": 9 }],
            "rejections": rejections
        }))
        .unwrap()
    }

    #[test]
    fn only_what_is_no_upgrade() {
        assert!(the_one(vec![file(&[LOWER])]).is_some());
        assert!(
            the_one(vec![file(&[
                "Not an upgrade for existing movie file. Existing quality: …"
            ])])
            .is_some()
        );
        // Something else is wrong with it, or nothing is any more
        assert!(the_one(vec![file(&[LOWER, "Sample"])]).is_none());
        assert!(the_one(vec![file(&[])]).is_none());
        assert!(the_one(vec![file(&[LOWER]), file(&[LOWER])]).is_none());
        assert!(the_one(vec![]).is_none());
    }

    #[test]
    fn imports_it_as_it_was_understood() {
        let command = import_command(&file(&[LOWER]), "ABC");
        assert_eq!(command["name"], "ManualImport");
        assert_eq!(
            command["files"],
            json!([{
                "path": "/downloads/a.mkv", "folderName": "a", "releaseGroup": "GROUP", "indexerFlags": 1,
                "quality": { "quality": { "id": 18 }, "revision": { "version": 2 } }, "languages": [{ "id": 1 }],
                "releaseType": "singleEpisode", "seriesId": 4, "episodeIds": [40106], "downloadId": "ABC"
            }])
        );
    }
}
