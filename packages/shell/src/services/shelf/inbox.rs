//! ~/AddToShelf: anything saved or moved into it goes on top of the shelf as the shelf's own
//! (temp), moved out into the results dir straight away, so the folder stays empty.
//!
//! A file counts once it's finished: closed after writing, or renamed in (how browsers and
//! most editors save). Hidden files and partial downloads (`.part`, `.crdownload`, ...) are
//! left alone until they're renamed to their real name. An empty file closing is skipped too:
//! Firefox makes one as a placeholder before renaming the download over it. A folder counts
//! when it's moved in; one made in place (mkdir, then filled, as copying one in does) waits
//! for [`sync`] (`shell msg shelf-sync`) or the next start, which take in everything left.
//!
//! [`shelve`] is also `shell msg shelf-move`: files from anywhere, moved in the same way.

use std::{
    ffi::OsStr,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use futures::StreamExt;
use inotify::{EventMask, Inotify, WatchMask};

use crate::services::shelf::{
    files::{in_dir, name, remove_path, results_dir, unique},
    store::Store,
    tools::exec,
};

/// The folder's name in $HOME.
const FOLDER: &str = "AddToShelf";

/// Names of files still being written, which get renamed when done.
const PARTIAL: &[&str] = &[
    ".part",
    ".crdownload",
    ".download",
    ".partial",
    ".tmp",
    ".swp",
];

pub async fn receive(store: Store) {
    if let Err(e) = run(&store).await {
        eprintln!("not watching ~/{FOLDER}: {e:#}");
    }
}

async fn run(store: &Store) -> anyhow::Result<()> {
    let dir = folder()?;
    std::fs::create_dir_all(&dir)?;
    let inotify = Inotify::init()?;
    inotify.watches().add(
        &dir,
        WatchMask::CLOSE_WRITE | WatchMask::MOVED_TO | WatchMask::DELETE_SELF,
    )?;
    let mut events = inotify.into_event_stream([0; 4096])?;
    // What was left while the shell wasn't running, after the watch so nothing slips between.
    let all = entries(&dir);
    shelve(store, &all).await;
    while let Some(event) = events.next().await {
        let event = event?;
        if event
            .mask
            .intersects(EventMask::DELETE_SELF | EventMask::IGNORED)
        {
            anyhow::bail!("the folder went away");
        }
        let paths = if event.mask.contains(EventMask::Q_OVERFLOW) {
            entries(&dir)
        } else {
            let Some(file) = event.name.as_deref().map(|n| dir.join(n)) else {
                continue;
            };
            let placeholder = event.mask.contains(EventMask::CLOSE_WRITE)
                && std::fs::symlink_metadata(&file).is_ok_and(|m| m.is_file() && m.len() == 0);
            if !ready(&file) || placeholder {
                continue;
            }
            vec![file]
        };
        shelve(store, &paths).await;
    }
    Ok(())
}

fn folder() -> anyhow::Result<PathBuf> {
    // A development copy watches its own, or it would take the running shell's arrivals.
    if super::files::testing() {
        return Ok(super::files::state_dir()?.join(FOLDER));
    }
    let home = std::env::var_os("HOME").ok_or_else(|| anyhow::anyhow!("HOME isn't set"))?;
    Ok(PathBuf::from(home).join(FOLDER))
}

/// Everything in `dir` that's ready to go.
fn entries(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| ready(p))
                .collect()
        })
        .unwrap_or_default()
}

/// Not hidden and not a partial download.
fn ready(file: &Path) -> bool {
    let n = file
        .file_name()
        .map(OsStr::to_string_lossy)
        .unwrap_or_default();
    let lower = n.to_lowercase();
    !n.is_empty() && !n.starts_with('.') && !PARTIAL.iter().any(|s| lower.ends_with(s))
}

/// Takes in everything waiting in ~/AddToShelf.
pub async fn sync(store: &Store) {
    match folder() {
        Ok(dir) => shelve(store, &entries(&dir)).await,
        Err(e) => eprintln!("can't sync ~/{FOLDER}: {e:#}"),
    }
}

/// Moves `paths` into the results dir and onto the top of the shelf. Ones already there just
/// go on top; ones that were on the shelf where they were are now there only as moved.
pub async fn shelve(store: &Store, paths: &[PathBuf]) {
    let dir = match results_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("can't move files onto the shelf: {e:#}");
            return;
        }
    };
    let mut moved = Vec::new();
    let mut originals = Vec::new();
    for from in paths {
        let from_str = from.to_string_lossy().into_owned();
        if in_dir(&from_str, &dir) {
            moved.push(from_str);
            continue;
        }
        // Moving it would take the shelf's own files along (~, ~/.local, ...).
        if dir.starts_with(from) {
            eprintln!(
                "won't move {} onto the shelf: it holds the shelf",
                from.display()
            );
            continue;
        }
        let to = unique(&dir, &name(from));
        match move_in(from, &to).await {
            Ok(true) => {
                moved.push(to.to_string_lossy().into_owned());
                originals.push(from_str);
            }
            // Gone already (a second event for the same file).
            Ok(false) => {}
            Err(e) => eprintln!("can't move {} onto the shelf: {e:#}", from.display()),
        }
    }
    // Not a result, so this only drops the item, before its watch would.
    let dropped = store.remove(&originals);
    if store.add_results(&moved) || dropped {
        super::items_changed(store, "moved");
    }
}

/// A rename, or a copy and delete when the results dir is on another disk. False if `from`
/// isn't there.
async fn move_in(from: &Path, to: &Path) -> anyhow::Result<bool> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) if e.kind() == ErrorKind::CrossesDevices => {
            let copied = exec(
                "cp",
                [
                    "-a".as_ref(),
                    "--reflink=auto".as_ref(),
                    "-T".as_ref(),
                    "--".as_ref(),
                    from.as_os_str(),
                    to.as_os_str(),
                ],
            )
            .await;
            if let Err(e) = copied {
                let _ = remove_path(to);
                return Err(e);
            }
            if let Err(e) = remove_path(from) {
                eprintln!(
                    "copied {} onto the shelf, but can't delete it: {e}",
                    from.display()
                );
            }
            Ok(true)
        }
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readiness() {
        assert!(ready(Path::new("/x/report.pdf")));
        assert!(ready(Path::new("/x/folder")));
        assert!(!ready(Path::new("/x/.goutputstream-ABC")));
        assert!(!ready(Path::new("/x/report.pdf.part")));
        assert!(!ready(Path::new("/x/video.mp4.crdownload")));
    }
}
