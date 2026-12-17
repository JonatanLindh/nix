//! File classification and where results go.

use std::{
    env,
    io::Read,
    path::{Component, Path, PathBuf},
};

use anyhow::Context;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image,
    Pdf,
    Video,
    Archive,
    Folder,
    /// An internet shortcut (`.url`), what phones send when sharing a link.
    Link,
    /// Plain text (`.txt`), e.g. a pasted note.
    Text,
    Other,
}

/// Compound archive suffixes, longest first so `.tar.gz` wins over `.gz`.
const ARCHIVE_SUFFIXES: &[&str] = &[
    ".tar.gz", ".tar.xz", ".tar.zst", ".tar.bz2", ".tgz", ".txz", ".zip", ".tar", ".7z", ".rar",
    ".gz", ".xz", ".zst", ".bz2",
];

pub fn kind_of(file: &str) -> Kind {
    if file.ends_with('/') || Path::new(file).is_dir() {
        return Kind::Folder;
    }
    let lower = file.to_lowercase();
    if ARCHIVE_SUFFIXES.iter().any(|s| lower.ends_with(s)) {
        return Kind::Archive;
    }
    match Path::new(&lower).extension().and_then(|e| e.to_str()) {
        Some(
            "png" | "jpg" | "jpeg" | "webp" | "avif" | "gif" | "heic" | "heif" | "tif" | "tiff"
            | "bmp",
        ) => Kind::Image,
        Some("pdf") => Kind::Pdf,
        Some("mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v") => Kind::Video,
        Some("url") => Kind::Link,
        Some("txt") => Kind::Text,
        _ => Kind::Other,
    }
}

/// The web address in an internet shortcut (`[InternetShortcut]` with a `URL=` line).
/// Only http(s): it gets opened, and a shortcut can name any scheme.
pub fn link_url(file: &Path) -> Option<String> {
    let mut text = String::new();
    // A shortcut is a few lines; don't read a big file that merely ends in .url.
    std::fs::File::open(file)
        .ok()?
        .take(16 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    parse_link(&text)
}

fn parse_link(text: &str) -> Option<String> {
    let mut in_section = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_section = line.eq_ignore_ascii_case("[InternetShortcut]");
        } else if in_section && let Some(url) = line.strip_prefix("URL=") {
            let lower = url.to_ascii_lowercase();
            return (lower.starts_with("https://") || lower.starts_with("http://"))
                .then(|| url.to_string());
        }
    }
    None
}

/// A URL as a short name: no scheme, `www.` or trailing slash.
pub fn link_name(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    rest.trim_end_matches('/').to_string()
}

/// File name without its extension (and without a compound archive suffix).
pub fn stem(file: &Path) -> String {
    let name = name(file);
    let lower = name.to_lowercase();
    if let Some(s) = ARCHIVE_SUFFIXES.iter().find(|s| lower.ends_with(*s)) {
        return name[..name.len() - s.len()].to_string();
    }
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name,
    }
}

pub fn ext(file: &Path) -> String {
    file.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_lowercase()
}

pub fn name(file: &Path) -> String {
    file.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// $XDG_STATE_HOME/shelf: the saved items and the results. A development copy run with
/// `SHELL_STATE_DIR` keeps its shelf there instead ([`testing`]).
pub fn state_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = env::var_os("SHELL_STATE_DIR") {
        return Ok(PathBuf::from(dir).join("shelf"));
    }
    let base = match env::var_os("XDG_STATE_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(env::var_os("HOME").context("HOME isn't set")?).join(".local/state"),
    };
    Ok(base.join("shelf"))
}

/// A development copy (`SHELL_STATE_DIR` set): it keeps to its own state and doesn't take
/// Taildrop deliveries, which would leave the running shell's shelf without them.
pub fn testing() -> bool {
    env::var_os("SHELL_STATE_DIR").is_some()
}

/// Where results live: the shelf's own files, deleted once they're taken off it
/// (`crate::services::shelf::store`). Keeping one means dragging it out somewhere.
pub fn results_dir() -> anyhow::Result<PathBuf> {
    let dir = results_path()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("Can't create {}", dir.display()))?;
    Ok(dir)
}

/// `results_dir` without creating it.
pub fn results_path() -> anyhow::Result<PathBuf> {
    Ok(state_dir()?.join("files"))
}

/// Whether `path` is directly in `dir`, with nothing (`..`) that could climb out of it.
pub fn in_dir(path: &str, dir: &Path) -> bool {
    let p = Path::new(path);
    p.components()
        .all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
        && p.parent() == Some(dir)
}

/// Deletes a file, or a folder with everything in it. A symlink is removed itself, never
/// what it points to.
pub fn remove_path(path: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    }
}

/// Scratch space for shares (zips sent by wormhole or served by funnel); gone on logout.
pub fn runtime_dir() -> anyhow::Result<PathBuf> {
    let base = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let dir = base.join("shelf");
    std::fs::create_dir_all(&dir).with_context(|| format!("Can't create {}", dir.display()))?;
    Ok(dir)
}

/// `dir/name`, or `dir/stem (2).ext` etc. if that's taken. Never overwrites.
pub fn unique(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|i| dir.join(numbered(name, i)))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// `stem (i).ext`, the name `unique` falls back to.
pub fn numbered(name: &str, i: usize) -> String {
    let (base, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    format!("{base} ({i}){ext}")
}

/// A short random lowercase token for share paths.
pub fn token() -> String {
    let mut bytes = [0u8; 8];
    // /dev/urandom can't really fail; fall back to the clock rather than erroring.
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_err()
    {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        bytes = (t as u64).to_le_bytes();
    }
    const ALPHABET: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    bytes
        .iter()
        .map(|b| ALPHABET[(*b as usize) % ALPHABET.len()] as char)
        .collect()
}

pub fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} kB", b / 1e3)
    }
}

pub fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("/x/a.JPG"), Kind::Image);
        assert_eq!(kind_of("/x/a.tar.gz"), Kind::Archive);
        assert_eq!(kind_of("/x/a.pdf"), Kind::Pdf);
        assert_eq!(kind_of("/x/a.mkv"), Kind::Video);
        assert_eq!(kind_of("/x/a.txt"), Kind::Text);
        assert_eq!(kind_of("/x/a.md"), Kind::Other);
        assert_eq!(kind_of("/x/dir/"), Kind::Folder);
        assert_eq!(kind_of("/x/43d7.url"), Kind::Link);
    }

    #[test]
    fn links() {
        let shortcut = "[InternetShortcut]\r\nURL=https://www.reddit.com/r/a/\r\n";
        let url = parse_link(shortcut).unwrap();
        assert_eq!(url, "https://www.reddit.com/r/a/");
        assert_eq!(link_name(&url), "reddit.com/r/a");
        assert_eq!(parse_link("[Other]\nURL=https://x.org"), None);
        assert_eq!(
            parse_link("[InternetShortcut]\nURL=file:///etc/passwd"),
            None
        );
    }

    #[test]
    fn stems() {
        assert_eq!(stem(Path::new("/x/a.b.png")), "a.b");
        assert_eq!(stem(Path::new("/x/src.tar.gz")), "src");
        assert_eq!(stem(Path::new("/x/.hidden")), ".hidden");
    }

    #[test]
    fn unique_names() {
        let dir = env::temp_dir().join(format!("shelf-test-{}", token()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique(&dir, "a.png"), dir.join("a.png"));
        std::fs::write(dir.join("a.png"), b"").unwrap();
        assert_eq!(unique(&dir, "a.png"), dir.join("a (2).png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
