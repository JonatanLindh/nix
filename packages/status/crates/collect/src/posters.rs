//! Posters, fetched here so that nobody's browser needs a key or talks to
//! anyone else.

use std::{collections::HashMap, sync::Mutex};

use reqwest::Client;

use crate::http::{self, Api};

/// Enough for every poster on the pages at once, some 30 KB each.
const KEPT: usize = 300;
const TMDB: &str = "https://image.tmdb.org/t/p/w185";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Poster {
    Sonarr(i64),
    Radarr(i64),
    /// A file name on TMDB
    Tmdb(String),
}

impl Poster {
    /// From TMDB's "/abc.jpg": only a plain file name.
    pub fn tmdb(path: &str) -> Option<Self> {
        let name = path.strip_prefix('/').unwrap_or(path);
        let (stem, extension) = name.rsplit_once('.')?;
        let plain = !stem.is_empty() && stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        (plain && matches!(extension, "jpg" | "png")).then(|| Self::Tmdb(name.to_owned()))
    }

    /// Its last two path segments on the page: "sonarr/12".
    pub fn path(&self) -> (&'static str, String) {
        match self {
            Self::Sonarr(id) => ("sonarr", id.to_string()),
            Self::Radarr(id) => ("radarr", id.to_string()),
            Self::Tmdb(name) => ("tmdb", name.clone()),
        }
    }

    pub fn parse(kind: &str, id: &str) -> Option<Self> {
        match kind {
            "sonarr" => id.parse().ok().map(Self::Sonarr),
            "radarr" => id.parse().ok().map(Self::Radarr),
            "tmdb" => Self::tmdb(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct PosterImage {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
pub struct Posters {
    client: Client,
    sonarr: Option<Api>,
    radarr: Option<Api>,
    kept: Mutex<HashMap<Poster, PosterImage>>,
}

impl Posters {
    pub fn new(sonarr: Option<Api>, radarr: Option<Api>) -> Self {
        Self {
            client: http::client(Default::default()),
            sonarr,
            radarr,
            kept: Mutex::default(),
        }
    }

    pub async fn get(&self, poster: &Poster) -> Option<PosterImage> {
        if let Some(image) = self.kept.lock().unwrap().get(poster) {
            return Some(image.clone());
        }
        let cover = |api: &Option<Api>, id: &i64| {
            Some(
                api.as_ref()?
                    .request(&format!("/api/v3/mediacover/{id}/poster-250.jpg")),
            )
        };
        let request = match poster {
            Poster::Sonarr(id) => cover(&self.sonarr, id)?,
            Poster::Radarr(id) => cover(&self.radarr, id)?,
            Poster::Tmdb(name) => self.client.get(format!("{TMDB}/{name}")),
        };
        let response = request.send().await.ok()?.error_for_status().ok()?;
        let bytes = response.bytes().await.ok()?.to_vec();
        // Whatever it says it is, only ever serve it as a picture
        let content_type = match &bytes[..] {
            [0xff, 0xd8, ..] => "image/jpeg",
            [0x89, b'P', b'N', b'G', ..] => "image/png",
            [b'R', b'I', b'F', b'F', ..] => "image/webp",
            _ => return None,
        };
        let image = PosterImage { content_type, bytes };
        let mut kept = self.kept.lock().unwrap();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(poster.clone(), image.clone());
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_names() {
        assert_eq!(
            Poster::parse("tmdb", "aB_1-x.jpg"),
            Some(Poster::Tmdb("aB_1-x.jpg".into()))
        );
        for bad in ["../x.jpg", "a/b.jpg", "x.svg", ".jpg", "x", "x?y.jpg", "http://x.jpg"] {
            assert_eq!(Poster::parse("tmdb", bad), None, "{bad}");
        }
        assert_eq!(Poster::parse("sonarr", "1/../2"), None);
    }
}
