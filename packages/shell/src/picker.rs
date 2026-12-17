//! The colour picker's panel: the current colour in four copyable formats, the history, and a way
//! to take the slot back out of the bar. Opened from the bar's swatch.

use rune::{Color, Cursor, El, col, el, row, text};

use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::picker::{self, State};
use crate::theme::{self, P};
use crate::ui;

pub const WIDTH: f32 = 340.0;
const SWATCH_GAP: f32 = 6.0;
/// The history grid's inset from the card's sides.
const GRID_INSET: f32 = 6.0;
/// Eight to a row, however many there are.
const SWATCH: f32 = ((WIDTH - theme::PANEL_PADDING * 2.0 - GRID_INSET * 2.0 - SWATCH_GAP * 7.0) / 8.0) as u32 as f32;

pub struct PickerPanel {
    pub host: Host<PickerPanel>,
    pub state: State,
    /// The format row just copied, and the colour it was copied for: a new colour clears it.
    copied: Option<(&'static str, String)>,
}

impl PickerPanel {
    pub fn new() -> Self {
        Self { host: Host::new(Kind::Picker, Side::Left), state: State::default(), copied: None }
    }
}

impl Panel for PickerPanel {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    fn reset(&mut self) {
        self.copied = None;
    }
}

pub fn view(s: &PickerPanel, _: &mut rune::Cx<PickerPanel>) -> El {
    panel::surface(&s.host, |blur| {
        let state = &s.state;
        let hex = state.hex().to_string();
        let copied = s.copied.as_ref().filter(|(_, for_hex)| *for_hex == hex).map(|(name, _)| *name);
        let status = match &state.error {
            Some(e) => ui::small(e.clone(), P.warn_text),
            None => ui::small(
                if state.history.is_empty() {
                    "Nothing picked yet"
                } else if state.fresh {
                    "Picked just now · copied as hex"
                } else {
                    "From history"
                },
                P.text.alpha(0.62),
            ),
        };
        let current = row()
            .w_full()
            .center_y()
            .gap(14.0)
            .child(el().size(56.0, 56.0).radius(14.0).fill(picker::color(&hex)).border(1.0, P.white.alpha(0.18)).motion(theme::QUICK))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(2.0)
                    .child(text(hex.to_uppercase()).font(rune::TextStyle::new(20.0, 500.0).family(rune::Family::Named("Geist Mono"))).color(P.text))
                    .child(status),
            );
        let rows = picker::formats(&hex).into_iter().map(|(name, value)| format_row(name, value, copied == Some(name), &hex));
        let mut body = col().w_full().gap(10.0).child(ui::tile().child(current).child(col().w_full().gap(2.0).children(rows)));

        if !state.history.is_empty() {
            body = body.child(
                row().w_full().center_y().child(row().grow(1.0).child(ui::section("History"))).child(
                    ui::button("clear", Color::TRANSPARENT).h(20.0).radius(6.0).px(6.0).child(ui::small("Clear", P.text.alpha(0.72))).on_press(|_: &mut PickerPanel| picker::clear()),
                ),
            );
            let selected = state.current;
            body = body.child(
                row()
                    .key("swatches")
                    .w_full()
                    .px(GRID_INSET)
                    .flex_wrap()
                    .gap(SWATCH_GAP)
                    .children(state.history.iter().enumerate().map(|(i, c)| swatch(i, c, i == selected))),
            );
        }

        let header = row()
            .w_full()
            .h(28.0)
            .center_y()
            .gap(8.0)
            .pl(6.0)
            .pr(2.0)
            .child(icon("dropper", 17.0).color(P.text.alpha(0.75)))
            .child(row().grow(1.0).child(text("Colour picker").font(theme::TITLE).color(P.text)))
            .child(
                ui::button("pick", P.fill)
                    .h(28.0)
                    .radius(14.0)
                    .px(12.0)
                    .gap(6.0)
                    .child(icon("dropper", 13.0).color(P.text))
                    .child(ui::small("Pick", P.text))
                    .on_press(|s: &mut PickerPanel| {
                        // hyprpicker freezes the screen to pick from it; the panel isn't in the way.
                        panel::close(s);
                        picker::pick();
                    }),
            );
        let hint = col()
            .grow(1.0)
            .gap(4.0)
            .child(text("Right-click the swatch to pick").font(theme::TINY).color(P.text.alpha(0.6)))
            .child(row().gap(4.0).children(["super", "⇧", "C"].map(|k| ui::key_cap(k, P.text, P.white.alpha(0.1)))));
        let footer = row().w_full().center_y().gap(8.0).pl(10.0).pr(4.0).child(hint).child(ui::pill("remove", "Remove from bar").on_press(|s: &mut PickerPanel| {
            panel::close(s);
            picker::remove();
        }));
        ui::glass_card(blur).child(header).child(body).child(ui::footer_divider()).child(footer)
    })
}

/// A format's row: click to copy its value.
fn format_row(name: &'static str, value: String, copied: bool, hex: &str) -> El {
    let dim = |a| P.text.alpha(a);
    let hex = hex.to_string();
    let copy = value.clone();
    ui::button(format!("format-{name}"), Color::TRANSPARENT)
        .w_full()
        .h(34.0)
        .radius(10.0)
        .px(10.0)
        .gap(12.0)
        .hover_fill(P.white.alpha(0.09))
        .child(el().w(44.0).child(text(name).font(rune::TextStyle::new(11.0, 600.0).family(rune::Family::Named("Geist"))).color(dim(0.55))))
        .child(row().grow(1.0).shrink().child(text(value).font(theme::MONO).color(P.text).truncate()))
        .children(copied.then(|| text("Copied").font(theme::TINY).color(dim(0.6))))
        .child(icon(if copied { "check" } else { "copy" }, 13.0).color(dim(if copied { 0.8 } else { 0.45 })))
        .on_press(move |s: &mut PickerPanel| {
            picker::copy(copy.clone());
            s.copied = Some((name, hex.clone()));
        })
}

/// A colour in the history; the selected one has a light ring that glides to the one chosen.
fn swatch(index: usize, hex: &str, on: bool) -> El {
    let ring = on.then(|| {
        el().key("swatch-ring")
            .matched("swatch-ring")
            .matched_in_place()
            .matched_motion(theme::GLIDE)
            .pin(Some(-4.0), Some(-4.0), Some(-4.0), Some(-4.0))
            .radius(13.0)
            .border(2.0, P.white)
    });
    el().key(format!("swatch-{index}"))
        .hit()
        .size(SWATCH, SWATCH)
        .cursor(Cursor::Pointer)
        .children(ring)
        .child(el().w_full().h_full().radius(9.0).fill(picker::color(hex)).border(1.0, if on { Color::TRANSPARENT } else { P.white.alpha(0.18) }))
        .on_press(move |_: &mut PickerPanel| picker::select(index))
}
