//! Design tokens: the "Glass" look. Translucent surfaces over the compositor's blur, Geist,
//! near-white highlights.
//!
//! rune's `Color` holds *linear* values, while the palette is written in sRGB as designers
//! write it. Every colour goes through [`srgb`] (which decodes with `rune::color::hex`), so
//! nothing anywhere else builds a `Color { .. }` from sRGB numbers.

use std::sync::LazyLock;

use rune::{Color, Family, Spring, TextStyle};

/// An sRGB colour `#rrggbb` at alpha `a`, decoded to rune's linear `Color`.
pub fn srgb(hex: u32, a: f32) -> Color {
    let c = rune::color::hex(&format!("#{hex:06x}")).expect("a six-digit hex colour");
    Color { a, ..c }
}

pub struct Palette {
    // Text, from strongest to faintest.
    pub text: Color,
    pub text_dim: Color,
    pub text_faint: Color,
    pub text_ghost: Color,

    /// The bar's tint over the blur; panels are a heavier glass.
    pub bar: Color,
    pub glass: Color,
    pub glass_border: Color,
    pub shadow: Color,
    /// The dimmed screen behind the session menu.
    pub backdrop: Color,

    /// Fills on glass: resting, hover, pressed/open.
    pub fill: Color,
    pub fill_hover: Color,
    pub fill_active: Color,
    pub divider: Color,
    /// Off switches and empty slider tracks.
    pub track: Color,

    /// Solid near-white (today, the selected workspace's number) and the ink drawn on it.
    pub white: Color,
    pub ink: Color,

    pub warn: Color,
    pub warn_text: Color,
    pub online: Color,
    pub bluetooth: Color,
    /// The privacy indicators, each its own colour.
    pub camera: Color,
    pub mic: Color,
    pub screen: Color,
    /// Settings the user turned on (caffeine, a power profile); near-white in this theme.
    pub accent: Color,
    /// The bar's separators.
    pub bar_divider: Color,

    /// Each calendar's dot, in the order of their names.
    pub calendars: [Color; 6],
}

pub static P: LazyLock<Palette> = LazyLock::new(|| {
    let text = 0xeef4f3;
    Palette {
        text: srgb(text, 1.0),
        text_dim: srgb(text, 0.68),
        text_faint: srgb(text, 0.45),
        text_ghost: srgb(text, 0.30),

        bar: srgb(0x081216, 0.46),
        glass: srgb(0x0e1a1e, 0.62),
        glass_border: srgb(0xffffff, 0.14),
        shadow: srgb(0x000000, 0.35),
        backdrop: srgb(0x040a0c, 0.42),

        fill: srgb(0xffffff, 0.08),
        fill_hover: srgb(0xffffff, 0.12),
        fill_active: srgb(0xffffff, 0.18),
        divider: srgb(0xffffff, 0.08),
        track: srgb(0xffffff, 0.14),

        white: srgb(0xf4f7f6, 1.0),
        ink: srgb(0x0b1d20, 1.0),

        warn: srgb(0xff6b6b, 1.0),
        warn_text: srgb(0xff8a8a, 1.0),
        online: srgb(0x3ddc78, 1.0),
        bluetooth: srgb(0x5aa9ff, 1.0),
        camera: srgb(0x3ddc78, 1.0),
        mic: srgb(0xffa94d, 1.0),
        screen: srgb(0xb79cff, 1.0),
        accent: srgb(0xf4f7f6, 1.0),
        bar_divider: srgb(0xffffff, 0.16),

        calendars: [0x7ec3e6, 0xb4cd8a, 0xe8a87c, 0xb79cff, 0xf2c46d, 0xf28fb1].map(|c| srgb(c, 1.0)),
    }
});

// Type. Regular Geist reads thin on glass, so Medium is the body weight. Numbers are tabular,
// so a clock or a column of times doesn't shuffle as digits change.
pub const GEIST: Family = Family::Named("Geist");
const GEIST_MONO: Family = Family::Named("Geist Mono");
pub const BODY: TextStyle = TextStyle::new(13.0, 500.0).family(GEIST).features("'tnum' 1");
pub const STRONG: TextStyle = TextStyle::new(13.0, 600.0).family(GEIST).features("'tnum' 1");
pub const SMALL: TextStyle = TextStyle::new(12.0, 500.0).family(GEIST).features("'tnum' 1");
pub const TINY: TextStyle = TextStyle::new(11.0, 500.0).family(GEIST);
pub const TITLE: TextStyle = TextStyle::new(15.0, 600.0).family(GEIST);
pub const MONO: TextStyle = TextStyle::new(12.0, 500.0).family(GEIST_MONO);
pub const MONO_TINY: TextStyle = TextStyle::new(10.0, 500.0).family(GEIST_MONO);
/// The shelf's addresses and commands, and a wormhole code.
pub const MONO_SMALL: TextStyle = TextStyle::new(11.0, 500.0).family(GEIST_MONO);
pub const MONO_CODE: TextStyle = TextStyle::new(15.0, 500.0).family(GEIST_MONO);
/// A count on a bar button.
pub const BADGE: TextStyle = TextStyle::new(9.5, 700.0).family(GEIST).features("'tnum' 1");

// Geometry, in logical pixels.
pub const BAR_HEIGHT: f32 = 34.0;
pub const BAR_PADDING: f32 = 8.0;
pub const GAP: f32 = 10.0;
pub const BUTTON_RADIUS: f32 = 8.0;
pub const PANEL_RADIUS: f32 = 22.0;
/// The width of panels at the bar's side.
pub const PANEL_WIDTH: f32 = 360.0;
pub const PANEL_PADDING: f32 = 14.0;
/// Space between the bar and a panel hanging under it.
pub const PANEL_GAP: f32 = 8.0;

// Motion. User-driven changes spring; data that merely refreshes lands at once (`Tx::instant`).
/// Hover, press and small state flips.
pub const QUICK: Spring = Spring::new(0.22, 0.0);
/// Things that travel: the workspace indicator, the calendar's selection.
pub const GLIDE: Spring = Spring::new(0.32, 0.12);
