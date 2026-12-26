//! The family's page: what was asked for, and what's new.

use collect::{
    Part, Snapshot, Subject, User,
    raw::Service,
    requests::{Details, Progress, Recent, Removable, Request, Season, split_upcoming},
};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    icon::{IconData, icon},
    router::href,
    view::{View, attributes, class, component, view},
};

use super::{COLUMNS, Links, removal};
use crate::{
    icons,
    parts::{self, Tone, bar, card, empty},
    words,
};

#[component]
pub async fn requests_and_recent(
    cx: &Cx,
    snapshot: &Snapshot,
    user: Option<&User>,
    can_log_in: bool,
    now: Timestamp,
) -> Result<impl View> {
    let (upcoming, requests) = split_upcoming(&snapshot.requests);
    let under_way = requests.iter().filter(|r| !r.progress.is_done()).count();
    Ok(view! {
        <div class=(COLUMNS)>
            <div class="min-w-0 space-y-5">
                card(
                    symbol: icons::INBOX,
                    title: "Requests",
                    count: (under_way > 0).then_some(under_way),
                    if snapshot.is_stale(Service::Seerr) {
                        <p class="border-b border-line px-5 py-3 text-sm text-warn">
                            "New requests can't be seen right now. These are from before."
                        </p>
                    }
                    if can_log_in && user.is_none() {
                        <p class="border-b border-line px-5 py-3 text-sm text-muted">
                            <a
                                href=(href!(super::login::login))
                                class="text-ink underline decoration-line-strong underline-offset-4 hover:decoration-ink"
                            >
                                "Log in"
                            </a>
                            " to cancel or remove what you asked for."
                        </p>
                    }
                    if requests.is_empty() {
                        empty(
                            symbol: icons::INBOX,
                            text: "Nothing on its way. Request something and follow it here."
                        )
                    } else {
                        timeline(requests: requests, user: user, now: now)
                    }
                )
                if !upcoming.is_empty() {
                    card(
                        symbol: icons::CALENDAR_CLOCK,
                        title: "Not out yet",
                        count: Some(upcoming.len()),
                        timeline(requests: upcoming, user: user, now: now)
                    )
                }
            </div>
            card(
                symbol: icons::SPARKLES,
                title: "Recently added",
                if snapshot.recent.is_empty() {
                    empty(
                        symbol: icons::FILM,
                        text: "Nothing new in the last two weeks."
                    )
                } else {
                    <ul
                        class="grid grid-cols-3 gap-x-3 gap-y-4 p-4 sm:grid-cols-4 lg:grid-cols-3"
                    >
                        for recent in snapshot.recent.iter().take(9) {
                            recent_tile(recent: recent, now: now)
                        }
                    </ul>
                }
            )
        </div>
    })
}

#[component]
async fn timeline(cx: &Cx, requests: Vec<&Request>, user: Option<&User>, now: Timestamp) -> Result<impl View> {
    Ok(view! {
        <ol
            class="relative py-2 before:absolute before:inset-y-0 before:left-[33px] before:w-px before:bg-line-strong"
        >
            for request in requests {
                request_row(request: request, user: user, now: now)
            }
        </ol>
    })
}

#[component]
async fn request_row(cx: &Cx, request: &Request, user: Option<&User>, now: Timestamp) -> Result<impl View> {
    let user = user.filter(|user| user.may_remove(request.owner.as_deref()));
    let (symbol, tone, status) = status(&request.progress, now);
    let progress = match &request.progress {
        Progress::Downloading { progress, .. } => Some(*progress),
        _ => None,
    };
    let done = request.progress.is_done();
    let at = request.at.map(|at| words::ago(at, now)).unwrap_or_default();
    let asked = match &request.by {
        Some(by) => format!("{by} asked {at}"),
        None => format!("Asked {at}"),
    };
    // Some of it can be watched already
    let part = request.episodes.filter(|(here, out)| *here > 0 && here < out);
    Ok(view! {
        <li class="relative flex items-start gap-4 px-5 py-3">
            <span
                class=(class!(
                    "z-10 mt-4 grid size-7 shrink-0 place-items-center rounded-full border border-line-strong bg-panel",
                    tone.text(),
                ))
            >
                icon(data: symbol, size: 14)
            </span>
            parts::poster(of: request.poster.clone())
            <div class="min-w-0 grow">
                <h3 class="font-medium">
                    (&request.title)
                    " "
                    <span class="ml-1 inline-block font-normal text-muted">
                        (&request.subtitle)
                    </span>
                </h3>
                <p
                    class=(class!(
                        "mt-0.5",
                        if done && tone == Tone::Quiet {
                            "text-muted"
                        } else {
                            tone.text()
                        },
                    ))
                >
                    (status)
                </p>
                if let Some(progress) = progress {
                    <div class="mt-2 mb-1.5">
                        bar(part: progress, label: "Downloaded")
                    </div>
                }
                <p class="mt-0.5 text-sm text-muted">
                    (asked)
                    if let Some((here, out)) = part {
                        (format!(" · {here} of {out} episodes are here"))
                    }
                    if matches!(
                        request.progress,
                        Progress::Ready | Progress::UpToDate(_),
                    ) {
                        " · "
                        watch_link(title: &request.title)
                    }
                </p>
                remove_link(
                    user: user,
                    request: request.id,
                    part: Part::All,
                    removable: request.removable
                )
                if request.details != Details::None {
                    request_details(request: request, user: user, now: now)
                }
            </div>
        </li>
    })
}

#[component]
async fn request_details(cx: &Cx, request: &Request, user: Option<&User>, now: Timestamp) -> Result<impl View> {
    Ok(view! {
        <details id=(format!("request-{}", request.id)) class="mt-1.5 text-sm">
            <summary
                class="-ml-1 inline-flex items-center gap-1 rounded pr-2 text-muted hover:text-ink"
            >
                icon(
                    data: icons::CHEVRON_RIGHT,
                    size: 15,
                    attrs: attributes! { class="fold shrink-0" }
                )
                "Details"
            </summary>
            <div class="mt-2 space-y-3 border-l border-line-strong pl-3.5">
                match &request.details {
                    Details::Show(seasons) => {
                        for season in seasons {
                            <div>
                                <p class="font-medium">(&season.name)</p>
                                lines(lines: season_lines(season, now))
                                remove_link(
                                    user: user,
                                    request: request.id,
                                    part: Part::Season(season.number),
                                    removable: season.removable
                                )
                            </div>
                        }
                    }
                    Details::Film { cinemas, home, searched } => {
                        <div>
                            lines(lines: film_lines(*cinemas, *home, *searched, now))
                        </div>
                    }
                    Details::None => {

                    }
                }
            </div>
        </details>
    })
}

/// For whoever asked for it, and administrators.
#[component]
async fn remove_link(
    cx: &Cx,
    user: Option<&User>,
    request: i64,
    part: Part,
    removable: Removable,
) -> Result<impl View> {
    let text = user.and_then(|user| match removable {
        Removable::No => None,
        Removable::Cancel => Some("Cancel this"),
        Removable::Wished if !user.admin => Some("Asked to be deleted"),
        Removable::Delete if !user.admin => Some("I'm done with this"),
        Removable::Delete | Removable::Wished => Some("Delete this"),
    });
    Ok(view! {
        if let Some(text) = text {
            <p class="mt-1 text-sm">
                <a
                    href=(removal::address(Subject::Request(request), part))
                    class="text-muted underline decoration-line-strong underline-offset-4 hover:text-ink hover:decoration-ink"
                >
                    (text)
                </a>
            </p>
        }
    })
}

#[component]
async fn lines(cx: &Cx, lines: Vec<(Tone, String)>) -> Result<impl View> {
    Ok(view! {
        for (tone, line) in lines {
            <p class=(tone.text())>(line)</p>
        }
    })
}

fn searched(at: Option<Timestamp>, now: Timestamp) -> String {
    at.map(|at| format!(" (searched {})", words::ago(at, now)))
        .unwrap_or_default()
}

fn season_lines(season: &Season, now: Timestamp) -> Vec<(Tone, String)> {
    let mut lines = Vec::new();
    match (season.here, season.out) {
        (_, 0) => {}
        (1, 1) => lines.push((Tone::Ok, "The episode that's out is here".to_owned())),
        (here, out) if here == out && season.next.is_none() => {
            lines.push((Tone::Ok, format!("All {out} episodes are here")));
        }
        (here, out) if here == out => lines.push((Tone::Ok, format!("All {out} episodes that are out are here"))),
        (here, out) => lines.push((Tone::Quiet, format!("{here} of {out} episodes are here"))),
    }
    if let Some((episodes, progress)) = &season.coming {
        let (_, tone, text) = status(progress, now);
        lines.push((
            tone,
            format!("{episodes} · {text}").trim_start_matches(" · ").to_owned(),
        ));
    }
    if let Some(episodes) = &season.stuck {
        lines.push((Tone::Warn, format!("{episodes} · Stuck, and needs a hand")));
    }
    if let Some((episodes, at)) = &season.missing {
        lines.push((Tone::Warn, format!("{episodes} · Not found yet{}", searched(*at, now))));
    }
    if let Some(at) = season.next {
        let which = if season.out == 0 { "First" } else { "Next" };
        lines.push((Tone::Quiet, format!("{which} episode {}", words::date(at, now))));
    }
    if lines.is_empty() {
        lines.push((Tone::Quiet, "Nothing is out yet".to_owned()));
    }
    lines
}

fn film_lines(
    cinemas: Option<Timestamp>,
    home: Option<Timestamp>,
    last_search: Option<Timestamp>,
    now: Timestamp,
) -> Vec<(Tone, String)> {
    let on = |what: &str, at: Timestamp| {
        let when = words::date(at, now);
        (Tone::Quiet, format!("{what}: {when}"))
    };
    let mut lines: Vec<_> = [
        cinemas.map(|at| on("In cinemas", at)),
        Some(home.map_or_else(
            || (Tone::Quiet, "To stream or buy: no date yet".to_owned()),
            |at| on("To stream or buy", at),
        )),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(at) = last_search {
        lines.push((Tone::Quiet, format!("Last searched for {}", words::ago(at, now))));
    }
    lines
}

/// What the family is told; the reasons are for the admin pages.
fn status(progress: &Progress, now: Timestamp) -> (IconData, Tone, String) {
    match progress {
        Progress::WaitingForApproval => (icons::CLOCK, Tone::Quiet, "Waiting for approval".to_owned()),
        Progress::Declined => (icons::X, Tone::Quiet, "Not this time".to_owned()),
        Progress::Cancelled => (icons::X, Tone::Quiet, "Cancelled".to_owned()),
        Progress::NotOut => (icons::CALENDAR_CLOCK, Tone::Quiet, "Not out yet".to_owned()),
        Progress::InCinemas => (icons::CALENDAR_CLOCK, Tone::Quiet, "Only in cinemas so far".to_owned()),
        Progress::OutAtHome(at) => (
            icons::CALENDAR_CLOCK,
            Tone::Quiet,
            format!("Out to stream or buy {}", words::date(*at, now)),
        ),
        Progress::FirstEpisode(at) => (
            icons::CALENDAR_CLOCK,
            Tone::Quiet,
            format!("First episode {}", words::date(*at, now)),
        ),
        Progress::Searching => (icons::SEARCH, Tone::Accent, "Looking for it".to_owned()),
        Progress::NotFound(None) => (
            icons::SEARCH_X,
            Tone::Warn,
            "No good copy found yet. Still looking".to_owned(),
        ),
        Progress::NotFound(Some(1)) => (icons::SEARCH_X, Tone::Warn, "Couldn't find 1 episode yet".to_owned()),
        Progress::NotFound(Some(n)) => (icons::SEARCH_X, Tone::Warn, format!("Couldn't find {n} episodes yet")),
        Progress::Downloading { progress, eta } => {
            let left = eta.map(|eta| format!(", about {} left", words::duration(eta)));
            let text = format!("Downloading: {}{}", words::percent(*progress), left.unwrap_or_default());
            (icons::DOWNLOAD, Tone::Accent, text.replace("about less", "less"))
        }
        Progress::AlmostReady => (icons::PACKAGE_CHECK, Tone::Accent, "Almost ready".to_owned()),
        Progress::Stuck => (
            icons::TRIANGLE_ALERT,
            Tone::Warn,
            "It's stuck, and needs a hand".to_owned(),
        ),
        Progress::UpToDate(next) => {
            let next = next.map(|at| format!(". Next episode {}", words::date(at, now)));
            (
                icons::CALENDAR_CHECK,
                Tone::Ok,
                format!("Up to date{}", next.unwrap_or_default()),
            )
        }
        Progress::Ready => (icons::CHECK, Tone::Ok, "Ready to watch".to_owned()),
    }
}

/// To Jellyfin's search: it finds the film whatever its id there is.
#[component]
async fn watch_link(cx: &Cx, title: &str) -> Result<impl View> {
    let link = context::<Links>(cx).jellyfin.as_ref().map(|base| search(base, title));
    Ok(view! {
        if let Some(link) = link {
            <a
                href=(link)
                class="text-ink underline decoration-line-strong underline-offset-4 hover:decoration-ink"
            >
                "Watch it"
            </a>
        } else {
            "in the library"
        }
    })
}

fn search(jellyfin: &str, title: &str) -> String {
    let mut link = format!("{}/web/#/search?query=", jellyfin.trim_end_matches('/'));
    for byte in title.bytes() {
        if byte.is_ascii_alphanumeric() {
            link.push(byte as char);
        } else {
            link.push_str(&format!("%{byte:02X}"));
        }
    }
    link
}

#[component]
async fn recent_tile(cx: &Cx, recent: &Recent, now: Timestamp) -> Result<impl View> {
    let link = context::<Links>(cx)
        .jellyfin
        .as_ref()
        .map(|base| search(base, &recent.title));
    let tile = view! {
        parts::poster(of: Some(recent.target.poster()), large: true)
        <span
            class="mt-2 block truncate text-sm font-medium"
            title=(recent.title.clone())
        >
            (&recent.title)
        </span>
        <span class="block truncate text-xs text-muted" title=(recent.subtitle.clone())>
            (&recent.subtitle)
        </span>
        <span class="block text-xs text-faint">(words::ago(recent.at, now))</span>
    };
    Ok(view! {
        <li class="min-w-0">
            <a (attributes! { href=(link) }) class="block rounded-lg">(tile)</a>
        </li>
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_links() {
        assert_eq!(
            search("https://jellyfin.example/", "A Köld/B"),
            "https://jellyfin.example/web/#/search?query=A%20K%C3%B6ld%2FB"
        );
    }
}
