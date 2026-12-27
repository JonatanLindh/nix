//! Every download with its releases, and what's wanted but wasn't found.

use collect::{
    Snapshot,
    downloads::{Download, File, Missing, Stage},
    removal::Outgoing,
};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::Cx,
    icon::{IconData, icon},
    router::page,
    view::{View, attributes, class, component, view},
};

use super::{Section, live_section};
use crate::app::choose;
use crate::{
    auth, icons,
    parts::{BUTTON, Tone, bar, empty, fold, heading},
    words,
};

#[page]
pub async fn downloads(cx: &Cx) -> Result<impl View> {
    auth::require_admin(cx).await?;
    Ok(view! { live_section(section: Section::Downloads) })
}

fn look(download: &Download) -> (IconData, Tone) {
    if download.problem().is_some() {
        return (icons::TRIANGLE_ALERT, Tone::Warn);
    }
    match download.stage {
        Stage::Queued => (icons::CLOCK, Tone::Quiet),
        Stage::Paused => (icons::PAUSE, Tone::Quiet),
        Stage::Downloading => (icons::DOWNLOAD, Tone::Accent),
        Stage::Importing => (icons::PACKAGE_CHECK, Tone::Ok),
    }
}

fn stage(stage: Stage) -> &'static str {
    match stage {
        Stage::Queued => "Queued",
        Stage::Paused => "Paused",
        Stage::Downloading => "Downloading",
        Stage::Importing => "Importing",
    }
}

fn download_state(download: &Download) -> String {
    match (download.stage, download.problem()) {
        (Stage::Importing, Some(_)) => "Stuck".to_owned(),
        _ => state(download.stage, download.progress, download.speed, download.eta),
    }
}

/// "62% · 23 MB/s · 29 min", or its stage
fn state(state: Stage, progress: f64, speed: i64, eta: Option<jiff::SignedDuration>) -> String {
    if state != Stage::Downloading {
        return stage(state).to_owned();
    }
    let speed = (speed > 0).then(|| format!("{}/s", words::bytes(speed as u64)));
    let parts = [Some(words::percent(progress)), speed, eta.map(words::duration)];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// For the overview.
#[component]
pub async fn summary_row(cx: &Cx, download: &Download) -> Result<impl View> {
    let (symbol, tone) = look(download);
    Ok(view! {
        <li>
            <div class="mb-1.5 flex items-center gap-2.5">
                icon(
                    data: symbol,
                    size: 15,
                    attrs: attributes! { class=(class!("shrink-0", tone.text())) }
                )
                <span class="min-w-0 grow truncate">
                    (&download.title)
                    <span class="ml-2 text-muted">(&download.subtitle)</span>
                </span>
                <span class="shrink-0 text-sm text-muted tabular-nums">
                    (download_state(download))
                </span>
            </div>
            bar(part: download.progress, label: "Downloaded", tone: tone)
        </li>
    })
}

#[component]
pub async fn content(cx: &Cx, snapshot: &Snapshot, now: Timestamp) -> Result<impl View> {
    Ok(view! {
        if snapshot.downloads.is_empty() {
            empty(symbol: icons::DOWNLOAD, text: "Nothing is downloading.")
        } else {
            <div class="space-y-2.5 p-3 sm:p-4">
                for download in &snapshot.downloads {
                    download_row(download: download)
                }
            </div>
        }
        if !snapshot.missing.is_empty() {
            <section class="border-t border-line p-5">
                missing_list(snapshot: snapshot, now: now, most: 50)
            </section>
        }
        if !snapshot.outgoing.is_empty() {
            <section class="border-t border-line p-5">
                heading(
                    symbol: icons::TRASH,
                    title: "Removed, but still seeding",
                    count: Some(snapshot.outgoing.len())
                )
                <ul class="space-y-3">
                    for torrent in &snapshot.outgoing {
                        outgoing_row(torrent: torrent, now: now)
                    }
                </ul>
            </section>
        }
    })
}

#[component]
async fn outgoing_row(cx: &Cx, torrent: &Outgoing, now: Timestamp) -> Result<impl View> {
    let until = match (torrent.finished, torrent.until) {
        (false, _) => "Finishes downloading first".to_owned(),
        (true, Some(at)) => format!("Until {}", words::date(at, now)),
        (true, None) => "Until it has seeded enough".to_owned(),
    };
    Ok(view! {
        <li>
            <p class="font-mono text-[13px] break-all">(&torrent.name)</p>
            <p class="text-sm text-muted">
                (format!("{until} · {}", words::bytes(torrent.size.max(0) as u64)))
            </p>
        </li>
    })
}

#[component]
async fn download_row(cx: &Cx, download: &Download) -> Result<impl View> {
    let (symbol, tone) = look(download);
    Ok(view! {
        fold(
            id: format!("download-{}", download.target.key()),
            symbol: symbol,
            tone: tone,
            title: download.title.clone(),
            note: download.subtitle.clone(),
            aside: download_state(download),
            <ul class="space-y-4">
                for file in &download.files {
                    file_row(file: file)
                }
            </ul>
        )
    })
}

#[component]
async fn file_row(cx: &Cx, file: &File) -> Result<impl View> {
    let seeders = file.seeders.map(|(connected, known)| match known {
        Some(known) => format!("{connected} of {known} seeders"),
        None => format!("{connected} seeders"),
    });
    let from = [&file.client, &file.indexer]
        .into_iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>()
        .join(", from ");
    let facts = [
        Some(state(file.stage, file.progress, file.speed, file.eta)),
        Some(words::bytes(file.size.max(0) as u64)),
        file.quality.clone(),
        seeders,
        Some(from).filter(|f| !f.is_empty()),
    ];
    Ok(view! {
        <li>
            <p class="font-mono text-[13px] break-all">
                if !file.episodes.is_empty() {
                    <span class="mr-2 text-accent-text">(&file.episodes)</span>
                }
                (&file.release)
            </p>
            <div class="my-2">
                bar(
                    part: file.progress,
                    label: "Downloaded",
                    tone: if file.problem.is_some() { Tone::Warn } else { Tone::Accent }
                )
            </div>
            <p class="text-sm text-muted">
                (facts.into_iter().flatten().collect::<Vec<_>>().join(" · "))
            </p>
            if let Some(problem) = &file.problem {
                <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2">
                    <p class="min-w-0 text-sm break-words text-warn">(problem)</p>
                    if let Some(choice) = &file.choice {
                        <a href=(choose::address(choice.app, &choice.download)) class=(BUTTON)>
                            "Compare and choose"
                        </a>
                    }
                </div>
            }
        </li>
    })
}

/// The first `most` of what's missing; for the overview too.
#[component]
pub async fn missing_list(cx: &Cx, snapshot: &Snapshot, now: Timestamp, most: usize) -> Result<impl View> {
    Ok(view! {
        heading(
            symbol: icons::SEARCH_X,
            title: "Wanted, but not found",
            count: Some(snapshot.missing.len())
        )
        <ul class="space-y-2">
            for missing in snapshot.missing.iter().take(most) {
                missing_row(missing: missing, now: now)
            }
        </ul>
        <p class="mt-3 text-sm text-muted">
            "New releases are picked up by themselves. To search again, or see what was turned down, open it in Sonarr or Radarr."
        </p>
    })
}

#[component]
async fn missing_row(cx: &Cx, missing: &Missing, now: Timestamp) -> Result<impl View> {
    let which = [missing.subtitle.as_str(), &missing.episodes];
    let which: Vec<_> = which.into_iter().filter(|w| !w.is_empty()).collect();
    let when = match (missing.searched, missing.since) {
        (Some(at), _) => format!("searched {}", words::ago(at, now)),
        (None, Some(since)) => format!("for {}", words::duration(now.duration_since(since))),
        (None, None) => String::new(),
    };
    Ok(view! {
        <li class="flex justify-between gap-3">
            <span class="min-w-0">
                (&missing.title)
                <span class="ml-2 text-muted">(which.join(" · "))</span>
            </span>
            <span class="shrink-0 text-sm text-muted">(when)</span>
        </li>
    })
}
