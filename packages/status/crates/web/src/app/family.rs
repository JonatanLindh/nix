//! The family's page: what was asked for, and what's new.

use collect::{
    Snapshot,
    raw::Service,
    requests::{Progress, Recent, Request},
};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::{Cx, context},
    icon::{IconData, icon},
    view::{View, attributes, class, component, view},
};

use super::{COLUMNS, Links};
use crate::{
    icons,
    parts::{self, Tone, bar, card, empty},
    words,
};

#[component]
pub async fn requests_and_recent(cx: &Cx, snapshot: &Snapshot, now: Timestamp) -> Result<impl View> {
    let requests = &snapshot.requests;
    let under_way = requests.iter().filter(|r| !r.progress.is_done()).count();
    Ok(view! {
        <div class=(COLUMNS)>
            card(
                symbol: icons::INBOX,
                title: "Requests",
                count: (under_way > 0).then_some(under_way),
                if snapshot.is_stale(Service::Seerr) {
                    <p class="border-b border-line px-5 py-3 text-sm text-warn">
                        "New requests can't be seen right now. These are from before."
                    </p>
                }
                if requests.is_empty() {
                    empty(
                        symbol: icons::INBOX,
                        text: "Nothing on its way. Request something and follow it here."
                    )
                } else {
                    <ol
                        class="relative py-2 before:absolute before:inset-y-0 before:left-[33px] before:w-px before:bg-line-strong"
                    >
                        for request in requests {
                            request_row(request: request, now: now)
                        }
                    </ol>
                }
            )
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
async fn request_row(cx: &Cx, request: &Request, now: Timestamp) -> Result<impl View> {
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
            </div>
        </li>
    })
}

/// What the family is told; the reasons are for the admin pages.
fn status(progress: &Progress, now: Timestamp) -> (IconData, Tone, String) {
    match progress {
        Progress::WaitingForApproval => (icons::CLOCK, Tone::Quiet, "Waiting for approval".to_owned()),
        Progress::Declined => (icons::X, Tone::Quiet, "Not this time".to_owned()),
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
        Progress::NotFound => (
            icons::SEARCH_X,
            Tone::Warn,
            "No good copy found yet. Still looking".to_owned(),
        ),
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
