//! Claude's browser on the bar (`services::browser`): a pill while it runs, saying what it's
//! doing, and a bubble under the pill when Claude has something to show.
//!
//! The pill rests on a faint accent fill (as caffeine does when on): a globe and what the last
//! browser call did, dimmed once it has been quiet a while. Click brings the browser's workspace
//! up (or puts it away); right click brings the bubble back, with the browser's controls.
//!
//! The bubble is an overlay of its own per monitor, like the notification popups: it takes
//! clicks on its card and never the keyboard, so it can come up by itself without taking
//! anything from what you're doing. It shows on the monitor that was focused when it came, under
//! that bar's pill. It holds Claude's message, a screenshot if Claude sent one (click it for the
//! real thing), and a button if Claude offered it: "Open browser" for the page Claude was on,
//! or "Open document" for the document Claude keeps beside the browser.

use std::collections::HashMap;
use std::sync::Mutex;

use rune::{Align, DisplayTarget, El, ExclusiveZone, OverlayInput, OverlayOptions, OverlaySpec, ScreenEdge, SurfaceFit, Transition, Tx, WaylandLayer, col, el, row, text};

use crate::bar::Bar;
use crate::icons::icon;
use crate::services::browser::{self, State};
use crate::theme::{self, P};
use crate::ui;

/// The bubble's card.
const WIDTH: f32 = 340.0;
/// Room around the card for its shadow.
const MARGIN: f32 = 18.0;
/// The surface: room for the tallest card (a message, a screenshot, buttons). The card sits at
/// its top and the rest lets clicks through.
const HEIGHT: f32 = 460.0;
/// A screenshot's box in the card.
const SHOT_HEIGHT: f32 = 190.0;
/// The pill's text, at most.
const DOING_WIDTH: f32 = 240.0;

/// Where each bar's pill starts, and the bar's width, by monitor: where the bubble goes.
static PILLS: Mutex<Option<HashMap<Option<String>, (f32, f32)>>> = Mutex::new(None);

/// The pill, while the browser runs.
pub fn pill(s: &Bar) -> Option<El> {
    let b = &s.browser;
    if !b.running {
        return None;
    }
    let ink = if b.busy { P.text } else { P.text.alpha(0.6) };
    let doing = b.doing.clone().unwrap_or_else(|| "Browser".into());
    let monitor = s.monitor.clone();
    Some(
        ui::button("browser", P.accent.alpha(0.22))
            .px(10.0)
            .mr(2.0)
            .gap(7.0)
            .transition(Transition::opacity().combined(Transition::scale(0.9)))
            .child(icon("globe", 15.0).color(P.accent))
            .child(row().key("browser-doing").max_w(DOING_WIDTH).shrink().child(text(doing).font(theme::SMALL).color(ink).truncate()))
            .on_layout_tx(|s: &mut Bar, rect, tx: &mut Tx| {
                let at = (rect[0], s.width);
                let moved = PILLS.lock().unwrap().get_or_insert_default().insert(s.monitor.clone(), at) != Some(at);
                if moved && let Some(screen) = crate::screens::on(s.monitor.as_deref()) {
                    place(&screen.bubble, at);
                }
                tx.live_only();
            })
            .on_press(|_: &mut Bar| browser::toggle_workspace())
            .on_secondary_press(move |_: &mut Bar, _, _: &mut Tx| browser::toggle_bubble(monitor.clone())),
    )
}

/// One monitor's bubble.
#[derive(Default)]
pub struct Bubble {
    state: State,
    /// It's this monitor's to show.
    here: bool,
    /// On its way out: drawn without its blur, then gone (`crate::leave`).
    leaving: bool,
}

impl Bubble {
    pub fn new() -> Self {
        Self::default()
    }
}

/// Under the bar, over windows, at the top left (moved along to the pill); takes clicks on its
/// card only, never the keyboard.
pub fn spec(display: DisplayTarget) -> OverlaySpec<Bubble> {
    OverlaySpec::new("shell:browser", (WIDTH + 2.0 * MARGIN, HEIGHT), view)
        .options(OverlayOptions { display, input: OverlayInput::Regions, ..Default::default() })
        .edge(ScreenEdge::Top)
        .align(Align::Start)
        .wayland_layer(WaylandLayer::Overlay)
        .exclusive_zone(ExclusiveZone::Auto)
}

/// The browser's state changed: every bubble learns it, and the one on the bubble's monitor
/// shows (under its pill) while the bubble is open.
pub fn sync(state: &State) {
    let screens = crate::screens::with(|screens| screens.iter().map(|s| (s.name(), s.bubble.clone())).collect::<Vec<_>>());
    let open = state.running && state.bubble_open;
    // The monitor it came on, or the first if that one's gone.
    let monitor = state.bubble_monitor.clone().filter(|m| screens.iter().any(|(n, _)| n.as_ref() == Some(m))).or_else(|| screens.first().and_then(|(n, _)| n.clone()));
    let pills = PILLS.lock().unwrap().clone().unwrap_or_default();
    for (name, overlay) in screens {
        let here = open && name == monitor;
        if here && let Some(&at) = pills.get(&name) {
            place(&overlay, at);
        }
        let state = state.clone();
        overlay.update(move |b, _| {
            b.state = state.clone();
            if here {
                b.here = true;
                b.leaving = false;
            } else if b.here {
                // Drawn without its blur once more, then taken out (`leave`).
                b.leaving = true;
            }
        });
        if here {
            overlay.show();
        } else {
            crate::leave::leave(overlay, |b| b.leaving, |b| b.here = false, |b| b.leaving = false);
        }
    }
}

/// Moves `bubble` under the pill at `x` along a bar `bar_width` wide, kept on the screen.
fn place(bubble: &rune::OverlayHandle<Bubble>, (x, bar_width): (f32, f32)) {
    let x = (x - MARGIN).min(bar_width - WIDTH - 2.0 * MARGIN).max(0.0);
    bubble.set_align(Align::Start, x);
}

fn view(s: &Bubble, _: &mut rune::Cx<Bubble>) -> El {
    if !s.here {
        return el();
    }
    let st = &s.state;
    let blur = !s.leaving;
    let claude = st.bubble.as_ref();
    // Opened from the pill rather than by Claude: the controls come along.
    let controls = st.bubble_manual;

    let title = match claude {
        Some(_) => "Claude wants to show you",
        None => "Claude's browser",
    };
    let close = ui::circle_button("browser-close", "close").on_press(|_: &mut Bubble| browser::dismiss());
    let header = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon("globe", 15.0).color(P.accent))
        .child(row().grow(1.0).shrink().child(text(title).font(theme::STRONG).color(P.text).truncate()))
        .child(close);

    let mut card = col()
        .key("card")
        .hit()
        .w(WIDTH)
        .padding(theme::PANEL_PADDING)
        .gap(10.0)
        .radius(theme::PANEL_RADIUS)
        .fill(P.glass)
        .border(1.0, P.glass_border)
        .shadow(10.0, 28.0, P.shadow)
        .transition(Transition::offset(0.0, -8.0).combined(Transition::opacity()))
        .child(header);
    if blur {
        card = card.system_material(rune::SystemMaterial::Glass);
    }

    match claude {
        Some(c) => {
            card = card.child(text(c.message.clone()).font(theme::BODY).color(P.text).wrap().max_lines(8).key(format!("message-{}", c.id)));
            if let Some(image) = &c.image {
                let shot = el()
                    .key(format!("shot-{}", c.id))
                    .hit()
                    .w_full()
                    .h(SHOT_HEIGHT)
                    .radius(12.0)
                    .fill(P.fill)
                    .clip_rounded(12.0)
                    .cursor(rune::Cursor::Pointer)
                    .child(el().w_full().h_full().pixels_fit(image.pixels(), SurfaceFit::Fit))
                    .on_press(|_: &mut Bubble| browser::open_shown());
                card = card.child(shot);
            }
        }
        None => {
            let doing = st.doing.clone().unwrap_or_else(|| "Waiting for Claude".into());
            card = card.child(text(doing).font(theme::BODY).color(P.text.alpha(0.82)).wrap().max_lines(3));
        }
    }

    let offer = claude.is_some_and(|c| c.open_button) || controls;
    let mut buttons = row().w_full().gap(8.0).justify_end();
    if controls {
        buttons = buttons.child(ui::pill("browser-stop", "Stop browser").on_press(|_: &mut Bubble| browser::stop()));
    }
    if offer {
        let open = ui::button("browser-open", P.accent)
            .h(28.0)
            .radius(14.0)
            .px(12.0)
            .child(text(if claude.is_some_and(|c| c.doc) { "Open document" } else { "Open browser" }).font(theme::SMALL).color(P.ink))
            .on_press(|_: &mut Bubble| browser::open_shown());
        buttons = buttons.child(open);
    }
    card = card.child(buttons);

    col().w_full().h_full().padding(MARGIN).pt(6.0).child(card)
}
