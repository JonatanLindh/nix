//! What the pages are made of.

use collect::{Poster, health::Level};
use topcoat::{
    Result,
    context::Cx,
    icon::{IconData, icon},
    view::{Child, View, attributes, class, component, view},
};

use crate::{icons, words};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tone {
    Ok,
    Warn,
    Bad,
    Accent,
    Quiet,
}

impl Tone {
    pub fn text(self) -> &'static str {
        match self {
            Self::Ok => "text-ok",
            Self::Warn => "text-warn",
            Self::Bad => "text-bad",
            Self::Accent => "text-accent-text",
            Self::Quiet => "text-muted",
        }
    }

    fn bar(self) -> &'static str {
        match self {
            Self::Ok => "bg-ok",
            Self::Warn => "bg-warn",
            Self::Bad => "bg-bad",
            Self::Accent => "bg-accent-text",
            Self::Quiet => "bg-faint",
        }
    }
}

impl From<Level> for Tone {
    fn from(level: Level) -> Self {
        match level {
            Level::Ok => Self::Ok,
            Level::Warning => Self::Warn,
            Level::Error => Self::Bad,
        }
    }
}

pub fn level_icon(level: Level) -> IconData {
    match level {
        Level::Ok => icons::CHECK,
        Level::Warning => icons::TRIANGLE_ALERT,
        Level::Error => icons::CIRCLE_ALERT,
    }
}

/// An outer border with an icon and a title, and a panel set into it.
#[component]
pub async fn card(
    cx: &Cx,
    symbol: IconData,
    title: &'static str,
    #[default] count: Option<usize>,
    child: Child<'_>,
) -> Result<impl View> {
    Ok(view! {
        <section class="rounded-xl border border-line p-1">
            <h2 class="flex items-center gap-2.5 px-4 pt-2.5 pb-3 text-[15px]">
                icon(data: symbol, size: 17)
                (title)
                if let Some(count) = count {
                    pill(text: count.to_string())
                }
            </h2>
            <div class="rounded-lg border border-line-strong bg-panel">(child)</div>
        </section>
    })
}

/// A heading inside a panel.
#[component]
pub async fn heading(
    cx: &Cx,
    symbol: IconData,
    title: &'static str,
    #[default] count: Option<usize>,
) -> Result<impl View> {
    Ok(view! {
        <h2 class="mb-3 flex items-center gap-2.5 text-[15px] font-medium">
            icon(data: symbol, size: 17)
            (title)
            if let Some(count) = count {
                pill(text: count.to_string())
            }
        </h2>
    })
}

#[component]
pub async fn pill(cx: &Cx, #[into] text: String, #[default(Tone::Quiet)] tone: Tone) -> Result<impl View> {
    let color = if tone == Tone::Quiet { "text-ink" } else { tone.text() };
    Ok(view! {
        <span
            class=(class!(
                "rounded-full bg-raised px-2 py-0.5 text-xs whitespace-nowrap",
                color,
            ))
        >
            (text)
        </span>
    })
}

/// The thin bar of progress and of disks.
#[component]
pub async fn bar(cx: &Cx, part: f64, label: &'static str, #[default(Tone::Accent)] tone: Tone) -> Result<impl View> {
    let percent = (part * 100.0).clamp(0.0, 100.0);
    Ok(view! {
        <div
            role="progressbar"
            aria-label=(label)
            aria-valuemin="0"
            aria-valuemax="100"
            aria-valuenow=(percent.floor().to_string())
            class="h-1 overflow-hidden rounded-full bg-raised"
        >
            <div
                class=(class!("h-full rounded-full", tone.bar()))
                style=(format!("width: {percent:.1}%"))
            ></div>
        </div>
    })
}

#[component]
pub async fn empty(cx: &Cx, symbol: IconData, text: &'static str) -> Result<impl View> {
    Ok(view! {
        <div class="flex flex-col items-center gap-3 px-6 py-10 text-center text-muted">
            icon(data: symbol, size: 36, attrs: attributes! { class="text-faint" })
            (text)
        </div>
    })
}

/// A poster, over an icon that shows when there's none.
#[component]
pub async fn poster(cx: &Cx, of: Option<Poster>, #[default] large: bool) -> Result<impl View> {
    let source = of.map(|poster| {
        let (kind, id) = poster.path();
        format!("/poster/{kind}/{id}")
    });
    Ok(view! {
        <div
            class=(class!(
                "relative grid shrink-0 place-items-center overflow-hidden border border-line bg-raised text-faint",
                if large {
                    "aspect-2/3 w-full rounded-lg"
                } else {
                    "h-16 w-11 rounded-md"
                },
            ))
        >
            icon(data: icons::FILM, size: 18)
            if let Some(source) = source {
                <img
                    src=(source)
                    alt=""
                    class="absolute inset-0 size-full object-cover"
                    onerror="this.remove()"
                >
            }
        </div>
    })
}

/// A row that folds out, as in a list of build steps.
#[component]
pub async fn fold(
    cx: &Cx,
    #[into] id: String,
    symbol: IconData,
    tone: Tone,
    #[into] title: String,
    #[into] note: String,
    #[into] aside: String,
    #[default] child: Child<'_>,
) -> Result<impl View> {
    Ok(view! {
        <details id=(id) class="rounded-lg border border-line">
            <summary
                class="flex items-center gap-3 rounded-lg px-4 py-3 hover:bg-raised"
            >
                icon(
                    data: symbol,
                    size: 16,
                    attrs: attributes! { class=(class!("shrink-0", tone.text())) }
                )
                <span class="min-w-0 grow">
                    (title)
                    if !note.is_empty() {
                        <span class="ml-2 text-muted">(note)</span>
                    }
                </span>
                <span class="shrink-0 text-right text-sm text-muted tabular-nums">
                    (aside)
                </span>
                icon(
                    data: icons::CHEVRON_RIGHT,
                    size: 16,
                    attrs: attributes! { class="fold shrink-0 text-muted" }
                )
            </summary>
            <div class="border-t border-line px-4 py-3">(child)</div>
        </details>
    })
}

/// "Room left" and the like, with its size.
pub fn free(disk: &collect::raw::Disk) -> String {
    format!("{} free of {}", words::bytes(disk.free), words::bytes(disk.total))
}

/// One height, whether there's text, an icon or a border.
pub const BUTTON: &str =
    "inline-flex h-9 items-center gap-2 rounded-md border border-line-strong bg-panel px-3 text-sm hover:bg-raised";
pub const BUTTON_MAIN: &str = "inline-flex h-9 items-center justify-center gap-2 rounded-md bg-accent px-3.5 text-sm font-medium text-accent-ink hover:brightness-110";
