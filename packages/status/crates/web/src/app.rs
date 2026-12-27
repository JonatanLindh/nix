//! The routes: `/` for everyone, `/admin` behind a login.

use std::time::Duration;

use collect::{
    Collector, Poster, Removals,
    storage::{Only, Sort},
};
use jiff::Timestamp;
use topcoat::{
    Result,
    asset::{AssetBundle, RouterBuilderAssetExt, asset},
    context::{Cx, context},
    cookie::CookieLayer,
    font::{Font, font},
    icon::icon,
    router::{
        Router, RouterBuilderDiscoverExt, Slot, error::RouterErrorExt, href, layout, module_router, page, path_param,
        route,
    },
    runtime::{RuntimeLayer, connected},
    view::{View, class, component, emit, live, view},
};

use crate::{
    auth::{self, Failures, Sessions},
    icons,
    parts::{BUTTON, BUTTON_MAIN},
};

pub mod admin;
mod choose;
mod family;
pub mod login;
pub mod removal;

const INTER: Font = font! {
    "Inter",
    @font-face {
        src: url(asset!("assets/fonts/inter.woff2")) format("woff2");
        font-weight: 100 900;
        font-display: swap;
    }
};

const PLEX_MONO: Font = font! {
    "IBM Plex Mono",
    @font-face {
        src: url(asset!("assets/fonts/plex-mono-regular.woff2")) format("woff2");
        font-weight: 400;
        font-display: swap;
    }
    @font-face {
        src: url(asset!("assets/fonts/plex-mono-medium.woff2")) format("woff2");
        font-weight: 500;
        font-display: swap;
    }
};

/// Where people go from here, from the environment.
#[derive(Clone, Default)]
pub struct Links {
    pub jellyfin: Option<String>,
    pub seerr: Option<String>,
}

pub fn router(collector: Collector) -> Router {
    let link = |name| std::env::var(name).ok().filter(|l| !l.is_empty());
    module_router!()
        .discover()
        .with(collector)
        .with(Sessions::load(std::env::var_os("STATE_DIRECTORY").map(Into::into)))
        .with(Failures::default())
        .with(Links {
            jellyfin: link("STATUS_JELLYFIN_LINK"),
            seerr: link("STATUS_SEERR_LINK"),
        })
        .assets(AssetBundle::load().unwrap())
        .layer(CookieLayer::new())
        .layer(RuntimeLayer::new())
        .build()
}

#[layout]
async fn document(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let links = context::<Links>(cx).clone();
    let user = auth::user(cx).await?;
    Ok(view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8">
                <meta name="viewport" content="width=device-width, initial-scale=1">
                <meta name="color-scheme" content="dark light">
                <meta name="robots" content="noindex">
                <title>"Status"</title>
                <link rel="icon" type="image/svg+xml" href=(asset!("assets/icon.svg"))>
                topcoat::font::link(font: INTER)
                topcoat::font::link(font: PLEX_MONO)
                <link rel="stylesheet" href=(topcoat::tailwind::stylesheet!())>
                <script type="module" src=(asset!("assets/app.js"))></script>
                topcoat::runtime::script()
                topcoat::dev::script()
            </head>
            <body>
                <header class="border-b border-line bg-panel">
                    <div class="mx-auto flex h-14 max-w-6xl items-center gap-3 px-4">
                        <a
                            href=(href!(home))
                            class="flex items-center gap-2.5 text-[17px] font-semibold tracking-tight"
                        >
                            icon(data: icons::CLAPPERBOARD, size: 21)
                            "Status"
                        </a>
                        <nav class="ml-auto flex items-center gap-2">
                            if let Some(user) = user {
                                <form
                                    method="post"
                                    action=(href!(login::log_out))
                                    class="flex"
                                >
                                    <button
                                        class=(BUTTON)
                                        title=(format!("Log out {}", user.name))
                                    >
                                        icon(data: icons::LOG_OUT, size: 15, label: "Log out")
                                    </button>
                                </form>
                            } else {
                                <a
                                    href=(href!(login::login))
                                    class=(BUTTON)
                                    title="Log in"
                                >
                                    icon(data: icons::LOG_IN, size: 15)
                                    <span class="max-sm:sr-only">"Log in"</span>
                                </a>
                            }
                            if let Some(jellyfin) = links.jellyfin {
                                <a href=(jellyfin) class=(BUTTON)>
                                    icon(data: icons::PLAY, size: 15)
                                    "Watch"
                                </a>
                            }
                            if let Some(seerr) = links.seerr {
                                <a href=(seerr) class=(BUTTON_MAIN)>
                                    icon(data: icons::PLUS, size: 16)
                                    "Request"
                                </a>
                            }
                        </nav>
                    </div>
                </header>
                <p
                    id="late"
                    hidden=""
                    role="status"
                    class="border-b border-line bg-raised px-4 py-2 text-center text-sm text-warn"
                >
                    "Can't reach the server: this may be out of date."
                </p>
                <main class="mx-auto max-w-6xl px-4 pt-8 pb-16">(slot)</main>
            </body>
        </html>
    })
}

#[page]
async fn home(cx: &Cx) -> Result<impl View> {
    Ok(view! {
        live_section(section: Section::Family)
        <footer class="mt-10 text-center text-sm">
            <a href=(href!(admin::overview)) class="text-faint hover:text-ink">
                "For whoever looks after the server"
            </a>
        </footer>
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Section {
    Family,
    Overview,
    Streams,
    Downloads,
    Storage(Only, Sort),
    Health,
}

/// A page's content, kept up to date: rendered again when something changed,
/// and now and then for the "5 min ago"s.
#[component]
pub async fn live_section(cx: &Cx, section: Section) -> Result<impl View> {
    Ok(live! {
        let collector = context::<Collector>(cx);
        let mut changes = connected(cx).then(|| collector.subscribe());
        loop {
            // Logged out, or the session ran out, with the page still open
            if section != Section::Family && !auth::is_admin(cx).await? {
                break emit! {
                    <p class="py-10 text-center text-muted">"Logged out."</p>
                };
            }
            let user = if collector.removals() == Removals::Off {
                None
            } else {
                auth::user(cx).await?
            };
            let now = Timestamp::now();
            let snapshot = match &mut changes {
                Some(changes) => changes.borrow_and_update().clone(),
                None => collector.snapshot(),
            };
            let token = emit! {
                <div data-live="">
                    match section {
                        _ if !snapshot.ready => {
                            <p class="py-10 text-center text-muted">
                                "Asking the server…"
                            </p>
                        }
                        Section::Family => family::requests_and_recent(
                            snapshot: &snapshot,
                            user: user.as_ref(),
                            can_log_in: collector.removals() != Removals::Off,
                            now: now
                        ),
                        Section::Overview => admin::overview_content(
                            snapshot: &snapshot,
                            now: now
                        ),
                        Section::Streams => admin::streams::content(snapshot: &snapshot),
                        Section::Downloads => admin::downloads::content(
                            snapshot: &snapshot,
                            now: now
                        ),
                        Section::Storage(only, sort) => admin::storage::content(
                            snapshot: &snapshot,
                            only: only,
                            sort: sort,
                            can_remove: collector.removals() != Removals::Off,
                            now: now
                        ),
                        Section::Health => admin::health::content(snapshot: &snapshot),
                    }
                </div>
            }?;
            let Some(changes) = &mut changes else {
                break Ok(token)
            };
            let _ = tokio::time::timeout(Duration::from_secs(30), changes.changed()).await;
        }
    })
}

path_param!(kind);
path_param!(id);

/// Only the pictures the pages show: a service and a number, or a plain file
/// name on TMDB.
#[route(GET "/poster/{kind}/{id}")]
async fn poster(cx: &Cx) -> Result<([(&'static str, &'static str); 3], Vec<u8>)> {
    let poster = Poster::parse(kind(cx), id(cx)).ok_or_not_found()?;
    let image = context::<Collector>(cx).poster(&poster).await.ok_or_not_found()?;
    let headers = [
        ("content-type", image.content_type),
        ("cache-control", "public, max-age=86400"),
        ("x-content-type-options", "nosniff"),
    ];
    Ok((headers, image.bytes))
}

/// The columns of a page: a wide one and a narrow one, or one on a phone.
pub const COLUMNS: &str = "grid items-start gap-5 lg:grid-cols-[minmax(0,1fr)_22rem]";

/// A tab of the admin pages.
#[component]
pub async fn tab(
    cx: &Cx,
    href: &'static str,
    symbol: topcoat::icon::IconData,
    title: &'static str,
    open: bool,
) -> Result<impl View> {
    Ok(view! {
        <a
            href=(href)
            if open {
                aria-current="page"
            }
            class=(class!(
                "flex shrink-0 items-center gap-2.5 rounded-t-lg px-4 py-2",
                if open {
                    "tab-open"
                } else {
                    "border border-b-0 border-transparent text-muted hover:text-ink"
                },
            ))
        >
            icon(data: symbol, size: 16)
            (title)
        </a>
    })
}
