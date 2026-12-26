//! What takes up the disk, and who last watched it.

use collect::{
    Part, Snapshot, Subject,
    storage::{Held, Kind, Only, Sort, Title, Watched},
};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::Cx,
    icon::icon,
    router::{page, query_params},
    view::{View, attributes, class, component, view},
};

use super::{Section, live_section, removal};
use crate::{
    auth, icons,
    parts::{BUTTON, bar, free},
    words,
};

pub const PAGE: &str = "/admin/storage";

const ONLY: [(Only, &str, &str); 4] = [
    (Only::All, "", "Everything"),
    (Only::Shows, "shows", "Shows"),
    (Only::Films, "films", "Films"),
    (Only::NeverWatched, "never", "Never watched"),
];
const SORT: [(Sort, &str, &str); 3] = [
    (Sort::Size, "", "Largest"),
    (Sort::Watched, "watched", "Longest unwatched"),
    (Sort::Downloaded, "downloaded", "Oldest"),
];

#[query_params(error = bad_request)]
struct Query {
    only: Option<String>,
    sort: Option<String>,
}

fn address(only: Only, sort: Sort) -> String {
    let only = ONLY.iter().find(|o| o.0 == only).map(|o| ("only", o.1));
    let sort = SORT.iter().find(|s| s.0 == sort).map(|s| ("sort", s.1));
    let query = [only, sort]
        .into_iter()
        .flatten()
        .filter(|(_, value)| !value.is_empty());
    let query: Vec<_> = query.map(|(name, value)| format!("{name}={value}")).collect();
    if query.is_empty() {
        PAGE.to_owned()
    } else {
        format!("{PAGE}?{}", query.join("&"))
    }
}

#[page]
pub async fn storage(cx: &Cx) -> Result<impl View> {
    auth::require_admin(cx).await?;
    let query = query_params::<Query>(cx)?;
    let only = ONLY.iter().find(|o| Some(o.1) == query.only.as_deref());
    let sort = SORT.iter().find(|s| Some(s.1) == query.sort.as_deref());
    let section = Section::Storage(
        only.map(|o| o.0).unwrap_or_default(),
        sort.map(|s| s.0).unwrap_or_default(),
    );
    Ok(view! { live_section(section: section) })
}

fn size(bytes: i64) -> String {
    words::bytes(bytes.max(0) as u64)
}

fn watched(held: &Held, now: Timestamp) -> String {
    match &held.watched {
        Watched::Unknown => "No telling who watched it".to_owned(),
        Watched::NotFound => "Not found in Jellyfin".to_owned(),
        Watched::Never => "Never watched".to_owned(),
        Watched::By(people) => match people.first() {
            Some((name, at)) => format!("Watched {} by {name}", words::ago(*at, now)),
            None => String::new(),
        },
    }
}

/// "Watched 3 days ago by Mum · downloaded 12 Nov"
fn history(held: &Held, now: Timestamp) -> String {
    let mut text = watched(held, now);
    if let Some(at) = held.updated {
        text += &format!(" · downloaded {}", words::ago(at, now));
    }
    text
}

#[component]
pub async fn content(
    cx: &Cx,
    snapshot: &Snapshot,
    only: Only,
    sort: Sort,
    can_remove: bool,
    now: Timestamp,
) -> Result<impl View> {
    let stored = &snapshot.storage;
    let titles = stored.list(only, sort);
    let largest = stored.titles.first().map_or(1, |t| t.held.size.max(1));
    let total: i64 = titles.iter().map(|t| t.held.size).sum();
    let mut disks = snapshot.health.disks.iter();
    let disk = disks.find(|(_, disk)| disk.name == "media").map(|(_, disk)| free(disk));
    let summary = [
        Some(format!("Shows {}", size(stored.size_of(Kind::Show)))),
        Some(format!("Films {}", size(stored.size_of(Kind::Film)))),
        disk,
    ];
    let summary: Vec<_> = summary.into_iter().flatten().collect();
    Ok(view! {
        <div class="space-y-4 border-b border-line p-5">
            <p class="tabular-nums">(summary.join(" · "))</p>
            if stored.is_watching_stale {
                <p class="text-sm text-warn">
                    "Jellyfin can't say who watched what right now. This may be from before."
                </p>
            }
            <div class="flex flex-wrap gap-x-6 gap-y-3">
                <nav aria-label="Show" class="flex flex-wrap gap-1">
                    for (which, _, name) in ONLY {
                        choice(
                            address: address(which, sort),
                            name: name,
                            chosen: which == only
                        )
                    }
                </nav>
                <nav aria-label="Sort by" class="flex flex-wrap gap-1 sm:ml-auto">
                    for (by, _, name) in SORT {
                        choice(
                            address: address(only, by),
                            name: name,
                            chosen: by == sort
                        )
                    }
                </nav>
            </div>
        </div>
        if titles.is_empty() {
            <p class="p-5 text-muted">"Nothing like that is here."</p>
        } else {
            <div class="divide-y divide-line">
                for title in &titles {
                    title_row(
                        title: title,
                        part: title.held.size as f64 / largest as f64,
                        can_remove: can_remove,
                        now: now
                    )
                }
            </div>
            <p
                class="border-t border-line px-5 py-3 text-right text-sm text-muted tabular-nums"
            >
                (format!(
                    "{} {}, {}",
                    titles.len(),
                    if titles.len() == 1 { "title" } else { "titles" },
                    size(total),
                ))
            </p>
        }
    })
}

#[component]
async fn choice(cx: &Cx, address: String, name: &'static str, chosen: bool) -> Result<impl View> {
    Ok(view! {
        <a
            href=(address)
            if chosen {
                aria-current="true"
            }
            class=(class!(
                "rounded-md px-2.5 py-1 text-sm",
                if chosen { "bg-raised text-ink" } else { "text-muted hover:text-ink" },
            ))
        >
            (name)
        </a>
    })
}

#[component]
async fn title_row(cx: &Cx, title: &Title, part: f64, can_remove: bool, now: Timestamp) -> Result<impl View> {
    let held = &title.held;
    let (kind, symbol) = match title.kind {
        Kind::Show => ("show", icons::TV),
        Kind::Film => ("film", icons::FILM),
    };
    let subject = Subject::Title(title.kind, title.id);
    let everyone = match &held.watched {
        Watched::By(people) if people.len() > 1 => {
            let people = people
                .iter()
                .map(|(name, at)| format!("{name} {}", words::ago(*at, now)));
            Some(people.collect::<Vec<_>>().join(", "))
        }
        _ => None,
    };
    Ok(view! {
        <details id=(format!("stored-{kind}-{}", title.id))>
            <summary class="flex items-center gap-4 px-5 py-3 hover:bg-raised">
                icon(
                    data: symbol,
                    size: 16,
                    attrs: attributes! { class="shrink-0 text-muted" }
                )
                <div class="min-w-0 grow">
                    <p>
                        (&title.title)
                        if let Some(year) = title.year {
                            <span class="ml-2 text-muted">(year.to_string())</span>
                        }
                    </p>
                    <p class="text-sm text-muted">(history(held, now))</p>
                </div>
                <div class="w-20 shrink-0 space-y-1.5 text-right tabular-nums sm:w-32">
                    <p>(size(held.size))</p>
                    bar(part: part, label: "Next to the largest")
                </div>
                icon(
                    data: icons::CHEVRON_RIGHT,
                    size: 16,
                    attrs: attributes! { class="fold shrink-0 text-muted" }
                )
            </summary>
            <div class="space-y-3 px-5 pb-4 sm:pl-13">
                if let Some(everyone) = everyone {
                    <p class="text-sm text-muted">
                        (format!("Last watched: {everyone}"))
                    </p>
                }
                if title.kind == Kind::Film {
                    part_row(
                        name: "The film",
                        held: held,
                        address: can_remove.then(|| removal::address(subject, Part::All))
                    )
                }
                for season in &title.seasons {
                    part_row(
                        name: season.name.clone(),
                        held: &season.held,
                        address: can_remove.then(
                            || {
                                removal::address(subject, Part::Season(season.number))
                            },
                        ),
                        now: Some(now)
                    )
                }
            </div>
        </details>
    })
}

#[component]
async fn part_row(
    cx: &Cx,
    #[into] name: String,
    held: &Held,
    address: Option<String>,
    /// To say when it was watched too
    #[default]
    now: Option<Timestamp>,
) -> Result<impl View> {
    let episodes = match held.files {
        1 => "1 file".to_owned(),
        n => format!("{n} files"),
    };
    let facts = [size(held.size), episodes, held.quality.clone()];
    let facts: Vec<_> = facts.into_iter().filter(|f| !f.is_empty()).collect();
    Ok(view! {
        <div class="flex items-center justify-between gap-3">
            <div class="min-w-0">
                <p>
                    (&name)
                    <span class="ml-2 text-sm text-muted tabular-nums">
                        (facts.join(" · "))
                    </span>
                </p>
                if let Some(now) = now {
                    <p class="text-sm text-muted">(history(held, now))</p>
                }
            </div>
            if let Some(address) = address {
                <a
                    href=(address)
                    aria-label=(format!("Delete {name}"))
                    class=(class!(BUTTON, "shrink-0"))
                >
                    icon(data: icons::TRASH, size: 15)
                    <span class="max-sm:sr-only">"Delete"</span>
                </a>
            }
        </div>
    })
}
