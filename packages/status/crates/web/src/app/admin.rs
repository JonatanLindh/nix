//! The pages of whoever looks after the server, as tabs on one panel.

use collect::{Snapshot, health::Attention};
use jiff::Timestamp;
use topcoat::{
    Result,
    context::Cx,
    icon::icon,
    router::{
        Slot,
        error::{SeeOther, see_other},
        href, layout, page,
        request::uri,
        route,
    },
    view::{View, attributes, class, component, view},
};

use super::{Section, live_section, tab};
use crate::{
    auth, icons,
    parts::{BUTTON, Tone, bar, free, heading, level_icon},
};

pub mod downloads;
pub mod health;
pub mod streams;

#[layout]
async fn tabs(cx: &Cx, slot: Slot<'_>) -> Result<impl View> {
    let path = uri(cx).path().trim_end_matches('/').to_owned();
    Ok(view! {
        <div class="flex items-end gap-3">
            <nav
                aria-label="Admin"
                class="relative z-10 -mb-px flex min-w-0 grow gap-1 overflow-x-auto px-5 [scrollbar-width:none]"
            >
                tab(
                    href: "/admin",
                    symbol: icons::LAYOUT_DASHBOARD,
                    title: "Overview",
                    open: path == "/admin"
                )
                tab(
                    href: "/admin/streams",
                    symbol: icons::PLAY,
                    title: "Streams",
                    open: path == "/admin/streams"
                )
                tab(
                    href: "/admin/downloads",
                    symbol: icons::DOWNLOAD,
                    title: "Downloads",
                    open: path == "/admin/downloads"
                )
                tab(
                    href: "/admin/health",
                    symbol: icons::HEART_PULSE,
                    title: "Health",
                    open: path == "/admin/health"
                )
            </nav>
            <form method="post" action=(href!(log_out)) class="mb-2 shrink-0">
                <button class=(BUTTON) title="Log out">
                    icon(data: icons::LOG_OUT, size: 15, label: "Log out")
                </button>
            </form>
        </div>
        <div class="overflow-hidden rounded-xl border border-line-strong bg-panel">
            (slot)
        </div>
    })
}

#[page]
pub async fn overview(cx: &Cx) -> Result<impl View> {
    auth::require_admin(cx).await?;
    Ok(view! { live_section(section: Section::Overview) })
}

#[route(POST "./log-out")]
async fn log_out(cx: &Cx) -> Result<SeeOther> {
    auth::log_out(cx).await?;
    Ok(see_other(href!(super::home).resolve(cx)))
}

#[component]
pub async fn overview_content(cx: &Cx, snapshot: &Snapshot, now: Timestamp) -> Result<impl View> {
    let section = "p-5 not-first:border-t not-first:border-line";
    let state = &snapshot.health;
    Ok(view! {
        <div class="grid lg:grid-cols-[minmax(0,1fr)_22rem]">
            <div class="min-w-0">
                <section class=(section)>
                    heading(
                        symbol: icons::TRIANGLE_ALERT,
                        title: "Needs attention",
                        count: Some(snapshot.attention.len()).filter(|n| *n > 0)
                    )
                    if snapshot.attention.is_empty() {
                        <p class="flex items-center gap-2.5 text-muted">
                            icon(
                                data: icons::CHECK,
                                size: 16,
                                attrs: attributes! { class="text-ok" }
                            )
                            "Nothing: everything is running."
                        </p>
                    } else {
                        <ul class="space-y-3">
                            for item in &snapshot.attention {
                                attention_row(item: item)
                            }
                        </ul>
                    }
                </section>
                <section class=(section)>
                    heading(
                        symbol: icons::DOWNLOAD,
                        title: "Downloads",
                        count: Some(snapshot.downloads.len()).filter(|n| *n > 0)
                    )
                    if snapshot.downloads.is_empty() {
                        <p class="text-muted">"Nothing is downloading."</p>
                    } else {
                        <ul class="space-y-3.5">
                            for download in snapshot.downloads.iter().take(6) {
                                downloads::summary_row(download: download)
                            }
                        </ul>
                    }
                    if snapshot.downloads.len() > 6 {
                        <a
                            href=(href!(downloads::downloads))
                            class="mt-4 inline-flex items-center gap-1.5 text-sm text-muted hover:text-ink"
                        >
                            "All downloads"
                            icon(data: icons::ARROW_RIGHT, size: 14)
                        </a>
                    }
                </section>
                if !snapshot.missing.is_empty() {
                    <section class=(section)>
                        downloads::missing_list(snapshot: snapshot, now: now, most: 5)
                        if snapshot.missing.len() > 5 {
                            <a
                                href=(href!(downloads::downloads))
                                class="mt-4 inline-flex items-center gap-1.5 text-sm text-muted hover:text-ink"
                            >
                                (format!("All {}", snapshot.missing.len()))
                                icon(data: icons::ARROW_RIGHT, size: 14)
                            </a>
                        }
                    </section>
                }
            </div>
            <div class="min-w-0 border-line max-lg:border-t lg:border-l">
                <section class=(section)>
                    heading(
                        symbol: icons::PLAY,
                        title: "Now playing",
                        count: Some(snapshot.streams.len()).filter(|n| *n > 0)
                    )
                    if snapshot.streams.is_empty() {
                        <p class="text-muted">"Nobody is watching."</p>
                    } else {
                        <ul class="space-y-4">
                            for stream in &snapshot.streams {
                                streams::summary_row(stream: stream)
                            }
                        </ul>
                    }
                </section>
                if let Some(vpn) = &state.vpn {
                    <section class=(section)>
                        heading(symbol: icons::SHIELD_CHECK, title: "VPN")
                        <p class=(class!("text-sm", Tone::from(vpn.level).text()))>
                            (&vpn.text)
                        </p>
                    </section>
                }
                if !state.disks.is_empty() {
                    <section class=(section)>
                        heading(symbol: icons::HARD_DRIVE, title: "Disks")
                        disks(health: state)
                    </section>
                }
            </div>
        </div>
    })
}

#[component]
async fn attention_row(cx: &Cx, item: &Attention) -> Result<impl View> {
    let tone = Tone::from(item.level);
    Ok(view! {
        <li class="flex gap-3">
            icon(
                data: level_icon(item.level),
                size: 16,
                attrs: attributes! { class=(class!("mt-0.5 shrink-0", tone.text())) }
            )
            <div class="min-w-0">
                <p>(&item.title)</p>
                <p class="text-sm break-words text-muted">(&item.text)</p>
            </div>
        </li>
    })
}

#[component]
pub async fn disks(cx: &Cx, health: &collect::health::Health) -> Result<impl View> {
    Ok(view! {
        <ul class="space-y-3.5">
            for (check, disk) in &health.disks {
                <li>
                    <div class="mb-1.5 flex justify-between gap-3 text-sm">
                        <span>(&check.name)</span>
                        <span class="text-muted tabular-nums">(free(disk))</span>
                    </div>
                    bar(
                        part: if disk.total > 0 {
                            1.0 - disk.free as f64 / disk.total as f64
                        } else {
                            0.0
                        },
                        label: "Used",
                        tone: if check.level == collect::health::Level::Ok {
                            Tone::Accent
                        } else {
                            check.level.into()
                        }
                    )
                </li>
            }
        </ul>
    })
}
