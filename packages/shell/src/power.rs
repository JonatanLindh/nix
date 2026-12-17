//! The power panel, opened from the battery (or caffeine's right click on a machine without
//! one): the battery, screen brightness, the power profile, and caffeine.

use rune::{El, col, el, row, text};

use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::power_profiles;
use crate::services::{battery, brightness, caffeine};
use crate::theme::{self, P};
use crate::ui;

/// The card's content width: what the brightness slider lays out at.
const INNER: f32 = theme::PANEL_WIDTH - 2.0 * theme::PANEL_PADDING;

pub struct PowerPanel {
    pub host: Host<PowerPanel>,
    pub battery: Option<battery::State>,
    pub brightness: Option<brightness::State>,
    pub profiles: Option<power_profiles::State>,
    pub caffeine: bool,
}

impl PowerPanel {
    pub fn new() -> Self {
        Self { host: Host::new(Kind::Power, Side::Right), battery: None, brightness: None, profiles: None, caffeine: false }
    }
}

impl Panel for PowerPanel {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }
}

pub fn view(s: &PowerPanel, _: &mut rune::Cx<PowerPanel>) -> El {
    panel::surface(&s.host, |blur| {
        let mut header = ui::header(if s.battery.is_some() { "Battery" } else { "Power" });
        if let Some(b) = &s.battery {
            let status = if b.charging {
                "Charging"
            } else if b.on_ac {
                "Plugged in"
            } else {
                "On battery"
            };
            header = header.child(ui::small(status, P.text_dim));
        }

        let mut body = col().w_full().gap(12.0);
        if let Some(b) = &s.battery {
            body = body.child(battery_tile(b));
        }
        if let Some(b) = &s.brightness {
            body = body.child(
                ui::tile()
                    .gap(8.0)
                    .child(ui::small("Display", P.text_dim))
                    .child(ui::split_slider("brightness", b.fraction(), INNER - 2.0 * ui::TILE_PADDING, "sun", P.white, |_: &mut PowerPanel, v| brightness::set(v))),
            );
        }
        if let Some(profiles) = &s.profiles {
            body = body.child(col().w_full().gap(8.0).child(row().pl(4.0).child(ui::small("Power mode", P.text_dim))).child(modes(profiles)));
        }
        body = body.child(
            ui::tile().child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.0)
                    .child(ui::badge("coffee", 34.0, s.caffeine))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(1.0)
                            .child(text("Caffeine").font(theme::STRONG).color(P.text))
                            .child(ui::small("Keep the screen on, skip auto-lock", P.text_dim)),
                    )
                    .child(ui::switch("caffeine", s.caffeine, |_: &mut PowerPanel| caffeine::toggle())),
            ),
        );
        ui::glass_card(blur).child(header).child(body)
    })
}

/// One tile per profile; the current one is lit, and a lit tile glides to the one picked.
fn modes(profiles: &power_profiles::State) -> El {
    row().key("modes").w_full().gap(8.0).children(profiles.profiles.iter().map(|&profile| {
        let on = profiles.active == profile;
        let ink = if on { P.ink } else { P.text };
        let lit = on.then(|| {
            el().key("mode-lit")
                .matched("mode-lit")
                .matched_in_place()
                .matched_motion(theme::GLIDE)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(14.0)
                .fill(P.accent)
        });
        let content = col()
            .key(format!("mode-{}-content", profile.name()))
            .center()
            .gap(8.0)
            .child(icon(profile.icon(), 20.0).color(ink))
            .child(ui::small(profile.label(), ink));
        let tile = ui::button(profile.name(), P.fill).grow(1.0).h(78.0).radius(14.0).center().children(lit).child(content);
        // The current one takes no clicks, so hovering doesn't grey out its white.
        if on { tile.hover_fill(P.fill).press_fill(P.fill).inert() } else { tile.on_press(move |_: &mut PowerPanel| power_profiles::pick(profile)) }
    }))
}

/// The charge, large, with what's left and a big battery glyph.
fn battery_tile(b: &battery::State) -> El {
    let left = b.time_left().or_else(|| b.on_ac.then(|| "Fully charged".into()));
    let words = col()
        .grow(1.0)
        .gap(2.0)
        .child(text(format!("{}%", b.percent)).font(rune::TextStyle::new(34.0, 600.0).family(rune::Family::Named("Geist")).features("'tnum' 1")).color(if b.low() { P.warn_text } else { P.text }))
        .children(left.map(|l| ui::small(l, P.text_dim)));
    ui::tile().padding(16.0).child(row().w_full().center_y().gap(16.0).child(words).child(big_battery(b)))
}

/// A 74×34 battery: outline, a fill as long as the charge, the nub, and a bolt while charging.
fn big_battery(b: &battery::State) -> El {
    let faint = P.text.alpha(0.5);
    let level = (56.0 * b.percent as f32 / 100.0).round().max(6.0);
    let mut glyph = el()
        .size(74.0, 34.0)
        .child(el().absolute(0.0, 0.0).size(66.0, 34.0).radius(10.0).border(2.0, faint))
        .child(el().absolute(5.0, 5.0).size(level, 24.0).radius(5.5).fill(if b.low() { P.warn } else { P.text }).motion(theme::GLIDE))
        .child(el().absolute(69.0, 12.0).size(3.0, 10.0).radius(1.5).fill(faint));
    if b.charging {
        let ink = if b.percent > 55 { P.ink } else { P.text };
        glyph = glyph.child(row().absolute(0.0, 0.0).size(66.0, 34.0).center().child(icon("bolt", 18.0).color(ink)));
    }
    glyph
}
