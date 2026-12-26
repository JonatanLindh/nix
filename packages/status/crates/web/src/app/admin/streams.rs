//! What Jellyfin plays, and what it converts to do so.

use collect::{
    Snapshot,
    raw::Service,
    streams::{Change, Method, Stream, Tonemap},
};
use topcoat::{
    Result,
    context::Cx,
    icon::icon,
    router::page,
    view::{View, component, view},
};

use super::{Section, live_section};
use crate::{
    auth, icons,
    parts::{Tone, bar, empty, pill},
    words,
};

#[page]
pub async fn streams(cx: &Cx) -> Result<impl View> {
    auth::require_admin(cx).await?;
    Ok(view! { live_section(section: Section::Streams) })
}

fn method(stream: &Stream) -> (&'static str, Tone) {
    match stream.method {
        Method::Direct => ("Direct play", Tone::Ok),
        Method::Remux => ("Remux", Tone::Ok),
        Method::AudioTranscode => ("Audio transcode", Tone::Accent),
        Method::Transcode if stream.hardware.is_some() => ("Transcode", Tone::Accent),
        // The processor does all of it
        Method::Transcode => ("Software transcode", Tone::Warn),
    }
}

fn tonemap(stream: &Stream) -> Option<(&'static str, Tone)> {
    match stream.tonemap {
        Tonemap::NotHdr => None,
        Tonemap::Kept => Some(("HDR", Tone::Quiet)),
        Tonemap::Yes => Some(("HDR → SDR", Tone::Warn)),
        Tonemap::Likely => Some(("HDR → SDR, likely", Tone::Warn)),
    }
}

fn watched(stream: &Stream) -> f64 {
    stream
        .length
        .map_or(0.0, |length| stream.position.as_secs_f64() / length.as_secs_f64())
}

/// For the overview.
#[component]
pub async fn summary_row(cx: &Cx, stream: &Stream) -> Result<impl View> {
    let (method, tone) = method(stream);
    Ok(view! {
        <li>
            <p class="truncate">
                (&stream.title)
                <span class="ml-2 text-muted">(&stream.subtitle)</span>
            </p>
            <p class="truncate text-sm text-muted">
                (&stream.user)
                " · "
                (&stream.device)
            </p>
            <div class="mt-2 flex flex-wrap gap-1.5">
                pill(text: method, tone: tone)
                if let Some((text, tone)) = tonemap(stream) {
                    pill(text: text, tone: tone)
                }
                if stream.paused {
                    pill(text: "Paused")
                }
            </div>
        </li>
    })
}

#[component]
pub async fn content(cx: &Cx, snapshot: &Snapshot) -> Result<impl View> {
    let total: i64 = snapshot.streams.iter().filter_map(|s| s.bitrate).sum();
    Ok(view! {
        if snapshot.is_stale(Service::Jellyfin) {
            <p class="border-b border-line px-5 py-3 text-sm text-warn">
                "Jellyfin doesn't answer. This is from before."
            </p>
        }
        if snapshot.streams.is_empty() {
            empty(symbol: icons::PLAY, text: "Nobody is watching.")
        } else {
            <ul class="divide-y divide-line">
                for stream in &snapshot.streams {
                    stream_row(stream: stream)
                }
            </ul>
            if snapshot.streams.len() > 1 && total > 0 {
                <p class="border-t border-line px-5 py-3 text-sm text-muted">
                    (format!(
                        "{} streams, {} together",
                        snapshot.streams.len(),
                        words::bitrate(total),
                    ))
                </p>
            }
        }
    })
}

#[component]
async fn stream_row(cx: &Cx, stream: &Stream) -> Result<impl View> {
    let (method, tone) = method(stream);
    let time = match stream.length {
        Some(length) => format!("{} / {}", words::clock(stream.position), words::clock(length)),
        None => words::clock(stream.position),
    };
    let speed = stream.framerate.map(|f| format!("{f:.0} fps"));
    let converter = match (stream.method, &stream.hardware) {
        (Method::Transcode, Some(hardware)) => Some(format!("{hardware} (hardware)")),
        (Method::Transcode, None) => Some("The processor (software)".to_owned()),
        _ => None,
    };
    Ok(view! {
        <li class="p-5">
            <div class="flex flex-wrap items-start justify-between gap-x-4 gap-y-2">
                <div class="min-w-0">
                    <h3 class="font-medium">
                        (&stream.title)
                        if !stream.subtitle.is_empty() {
                            <span class="ml-2 font-normal text-muted">
                                (&stream.subtitle)
                            </span>
                        }
                    </h3>
                    <p class="text-sm text-muted">
                        (&stream.user)
                        " · "
                        (&stream.device)
                    </p>
                </div>
                <div class="flex flex-wrap gap-1.5">
                    pill(text: method, tone: tone)
                    if let Some((text, tone)) = tonemap(stream) {
                        pill(text: text, tone: tone)
                    }
                </div>
            </div>
            <div class="mt-3.5 flex items-center gap-3">
                icon(
                    data: if stream.paused { icons::PAUSE } else { icons::PLAY },
                    size: 14,
                    label: if stream.paused { "Paused" } else { "Playing" }
                )
                <div class="grow">bar(part: watched(stream), label: "Watched")</div>
                <span class="font-mono text-xs text-muted">(time)</span>
            </div>
            <dl
                class="mt-4 grid grid-cols-[auto_minmax(0,1fr)] gap-x-5 gap-y-1.5 text-sm sm:grid-cols-[auto_minmax(0,1fr)_auto_minmax(0,1fr)]"
            >
                change(name: "Video", change: stream.video.as_ref())
                change(name: "Audio", change: stream.audio.as_ref())
                fact(name: "Sends", value: stream.bitrate.map(words::bitrate))
                fact(name: "Converts with", value: converter)
                fact(name: "Speed", value: speed)
            </dl>
            if !stream.reasons.is_empty() {
                <p class="mt-3 text-sm text-muted">
                    "Why: "
                    (stream.reasons.join(". "))
                    "."
                </p>
            }
        </li>
    })
}

#[component]
async fn change(cx: &Cx, name: &'static str, change: Option<&Change>) -> Result<impl View> {
    let value = change.map(|change| match &change.to {
        Some(to) => format!("{} → {to}", change.from),
        None => change.from.clone(),
    });
    Ok(view! { fact(name: name, value: value) })
}

#[component]
async fn fact(cx: &Cx, name: &'static str, value: Option<String>) -> Result<impl View> {
    Ok(view! {
        if let Some(value) = value {
            <dt class="text-muted">(name)</dt>
            <dd class="font-mono text-[13px] leading-5">(value)</dd>
        }
    })
}
