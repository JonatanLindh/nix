//! Pieces shared by the bar and its panels.

use rune::{Color, Cursor, El, SystemMaterial, Transition, col, el, row, text};

use crate::icons::icon;
use crate::theme::{self, P};

/// A button on glass: content in a row, a fill on hover and press, `fill` at rest (the bar's
/// buttons rest clear; an open panel's button rests at `fill_active`). Colours spring on the
/// quick curve, so hovering feels immediate.
pub fn button(key: impl rune::IntoMemoKey, fill: Color) -> El {
    row()
        .key(key)
        .hit()
        .center_y()
        .h(26.0)
        .px(8.0)
        .radius(theme::BUTTON_RADIUS)
        .fill(fill)
        .hover_fill(P.fill_hover)
        .press_fill(P.fill_active)
        .cursor(Cursor::Pointer)
        .motion(theme::QUICK)
}

/// What a bar button rests at: clear, or lit while its panel is open.
pub fn rest(open: bool) -> Color {
    if open { P.fill_active } else { Color::TRANSPARENT }
}

/// A round icon button.
pub fn circle_button(key: &str, name: &str) -> El {
    button(key, Color::TRANSPARENT).size(28.0, 28.0).radius(14.0).px(0.0).center().child(icon(name, 15.0).color(P.text))
}

/// A pill-shaped text button.
pub fn pill(key: &str, label: &str) -> El {
    button(key, P.fill).h(28.0).radius(14.0).px(12.0).child(text(label).font(theme::SMALL).color(P.text))
}

/// A scan's button, the same in the network and Bluetooth panels: `label`, then the refresh
/// arrows, which turn while a scan runs. The arrows come last so they stay put at the row's end
/// whatever the label; callers keep labels the same length ("Scan", "Stop"). The caller says what
/// a press does.
pub fn scan_button(key: &str, label: &str, scanning: bool) -> El {
    let arrows = icon("refresh", 13.0).color(P.text).key(format!("{key}-arrows"));
    let arrows = if scanning { arrows.looping(rune::LoopSpec::rotation(1.0)) } else { arrows };
    button(key.to_string(), P.fill).h(24.0).radius(12.0).px(10.0).gap(6.0).child(text(label.to_string()).font(theme::SMALL).color(P.text)).child(arrows)
}

/// A hairline across a card.
pub fn divider() -> El {
    el().w_full().h(1.0).fill(P.divider)
}

/// A small dim heading over a list ("Upcoming").
pub fn section(title: impl Into<String>) -> El {
    row().w_full().pl(10.0).pt(4.0).child(text(title.into()).font(theme::SMALL).color(P.text_dim))
}

/// The hairline over a panel's footer.
pub fn footer_divider() -> El {
    el().w_full().px(4.0).child(divider())
}

/// A dim text link for a panel's footer ("Sound settings…").
pub fn footer_link(key: &str, label: &str) -> El {
    button(key, Color::TRANSPARENT).h(32.0).radius(10.0).px(10.0).child(text(label).font(theme::BODY).color(P.text.alpha(0.8)))
}

/// Runs a program (`argv`), not waiting for it.
pub fn launch(argv: &[&str]) {
    let [program, args @ ..] = argv else { return };
    if let Err(e) = std::process::Command::new(program).args(args).spawn() {
        eprintln!("{program}: {e}");
    }
}

/// A rounded fill grouping related controls in a panel.
pub fn tile() -> El {
    col().w_full().gap(10.0).padding(TILE_PADDING).radius(16.0).fill(P.fill)
}

pub const TILE_PADDING: f32 = 12.0;

/// A small rounded label, lit or not (the sound panel's signal chain).
pub fn chip(label: &str, lit: bool, dim: bool) -> El {
    row()
        .h(22.0)
        .px(9.0)
        .center_y()
        .radius(11.0)
        .fill(if lit { P.white.alpha(0.32) } else { P.white.alpha(0.1) })
        .motion(theme::QUICK)
        .child(text(label).font(theme::TINY).color(if dim { P.text.alpha(0.62) } else { P.text }))
}

/// Text in the monospace face, for numbers.
pub fn mono(label: impl Into<String>) -> El {
    text(label.into()).font(theme::MONO).color(P.text.alpha(0.62))
}

/// An on/off switch whose knob slides across.
pub fn switch<S: 'static>(key: &str, on: bool, toggle: impl Fn(&mut S) + 'static) -> El {
    let knob = el()
        .key(format!("{key}-knob"))
        .size(18.0, 18.0)
        .radius(9.0)
        .fill(if on { P.ink } else { P.white })
        .absolute(if on { 19.0 } else { 3.0 }, 3.0)
        .motion(theme::GLIDE);
    el().key(key)
        .hit()
        .size(40.0, 24.0)
        .radius(12.0)
        .fill(if on { P.white } else { P.track })
        .cursor(Cursor::Pointer)
        .motion(theme::QUICK)
        .role("switch")
        .checked(on)
        .on_press(toggle)
        .child(knob)
}

/// One choice in a [`dropdown`].
pub struct Choice {
    pub label: String,
    pub icon: Option<&'static str>,
}

/// A picker that unfolds in place: the current choice with a chevron, and while `open` every
/// choice under it, rising in. Which dropdown is open is the panel's state; `toggle` flips it
/// and `pick` gets the index picked.
pub fn dropdown<S: 'static>(
    key: &str,
    choices: Vec<Choice>,
    current: Option<usize>,
    open: bool,
    enabled: bool,
    toggle: impl Fn(&mut S) + 'static,
    pick: impl Fn(&mut S, usize) + Clone + 'static,
) -> El {
    let ink = if enabled { P.text } else { P.text_faint };
    let shown = current.and_then(|i| choices.get(i));
    // The chevron turns rather than swapping glyphs.
    let chevron = icon("chevron-right", 13.0).color(P.text_dim).rotate(if open { std::f32::consts::FRAC_PI_2 } else { 0.0 }).motion(theme::QUICK);
    let mut head = button(format!("{key}-head"), if open { P.fill_active } else { P.fill })
        .w_full()
        .h(38.0)
        .radius(10.0)
        .px(12.0)
        .gap(10.0)
        .children(shown.and_then(|c| c.icon).map(|name| icon(name, 16.0).color(ink)))
        .child(row().grow(1.0).shrink().child(text(shown.map_or("—", |c| c.label.as_str())).font(theme::BODY).color(ink).truncate()))
        .child(chevron);
    if enabled {
        // The panel makes room at once (its height follows), and only the choices animate in:
        // springing the rows below would slide them under the choices as those appear.
        head = head.on_press(move |s: &mut S, tx: &mut rune::Tx| {
            toggle(s);
            tx.instant();
        });
    } else {
        head = head.inert();
    }
    let mut list = col().key(key).w_full().gap(2.0).child(head);
    if open {
        for (i, choice) in choices.into_iter().enumerate() {
            let check = if Some(i) == current { icon("check", 14.0).color(P.text) } else { el().w(14.0) };
            let pick = pick.clone();
            list = list.child(
                button(format!("{key}-{i}"), Color::TRANSPARENT)
                    .w_full()
                    .h(34.0)
                    .radius(9.0)
                    .px(12.0)
                    .gap(10.0)
                    .transition(Transition::offset(0.0, -4.0).combined(Transition::opacity()))
                    .enter_in_instant()
                    .children(choice.icon.map(|name| icon(name, 16.0).color(P.text.alpha(0.85))))
                    .child(row().grow(1.0).shrink().child(text(choice.label).font(theme::BODY).color(P.text).truncate()))
                    .child(check)
                    .on_press(move |s: &mut S, tx: &mut rune::Tx| {
                        pick(s, i);
                        tx.instant();
                    }),
            );
        }
    }
    list
}

const SLIDER_GAP: f32 = 6.0;
const SLIDER_HANDLE: f32 = 4.0;
const SLIDER_HEIGHT: f32 = 46.0;
const SLIDER_BAR: f32 = 36.0;
/// The fill has room for the icon from this width.
const SLIDER_ICON_ROOM: f32 = 34.0;

/// The split slider: the track breaks around a bar-shaped handle, with `icon` riding in the
/// fill (or just past the handle, once the fill is too short for it). Drag, click or scroll;
/// `change` gets the new value (0–1). `width` is the width it's laid out at, which decides where
/// the icon fits.
pub fn split_slider<S: 'static>(key: &str, value: f32, width: f32, icon_name: &'static str, fill: Color, change: impl Fn(&mut S, f32) + Clone + 'static) -> El {
    let value = value.clamp(0.0, 1.0);
    let usable = (width - 2.0 * SLIDER_GAP - SLIDER_HANDLE).max(1.0);
    let in_fill = usable * value >= SLIDER_ICON_ROOM;
    let glyph = |ink: Color| icon(icon_name, 16.0).color(ink).key(format!("{key}-icon"));
    // The fill and the track share what the handle and gaps leave, in proportion to the value.
    let fill_bar = row()
        .key(format!("{key}-fill"))
        .grow(value)
        .h(SLIDER_BAR)
        .center_y()
        .pl(10.0)
        .corners([12.0, 4.0, 4.0, 12.0])
        .fill(fill)
        .clip_soft(0.0)
        .children(in_fill.then(|| glyph(P.ink)));
    let track = row()
        .key(format!("{key}-track"))
        .grow(1.0 - value)
        .h(SLIDER_BAR)
        .center_y()
        .pl(10.0)
        .corners([4.0, 12.0, 12.0, 4.0])
        .fill(P.track)
        .clip_soft(0.0)
        .children((!in_fill).then(|| glyph(P.text)));
    let handle = el().w(SLIDER_HANDLE).h(SLIDER_HEIGHT).radius(2.0).fill(P.white);
    let at = move |x: f32, w: f32| ((x - SLIDER_GAP) / (w - 2.0 * SLIDER_GAP - SLIDER_HANDLE).max(1.0)).clamp(0.0, 1.0);
    let (on_drag, on_wheel) = (change.clone(), change);
    row()
        .key(key)
        .hit()
        .w_full()
        .h(SLIDER_HEIGHT)
        .center_y()
        .gap(SLIDER_GAP)
        .cursor(Cursor::Pointer)
        .role("slider")
        .child(fill_bar)
        .child(handle)
        .child(track)
        // A press jumps there, and the drag follows; rune keeps the gesture on the slider when
        // the pointer leaves it.
        .on_drag(move |s: &mut S, d: &mut rune::Drag, _: &mut rune::Tx| on_drag(s, at(d.x, d.w)))
        .on_wheel(move |s: &mut S, e: rune::WheelEvent, _: &mut rune::Tx| {
            if e.dy == 0.0 || e.momentum {
                return false;
            }
            on_wheel(s, (value + if e.dy > 0.0 { 0.02 } else { -0.02 }).clamp(0.0, 1.0));
            true
        })
}

/// A panel's glass card: the compositor blurs what's behind it (shaped to its rounded corners)
/// and the translucent fill tints the blur; a hairline edge and a soft shadow lift it off the
/// desktop. The surface around it is transparent and lets clicks through. `blur` off leaves
/// the tint alone.
pub fn glass_card(blur: bool) -> El {
    let card = col()
        .key("card")
        .hit()
        .w_full()
        .padding(theme::PANEL_PADDING)
        .gap(10.0)
        .radius(theme::PANEL_RADIUS)
        .fill(P.glass)
        .border(1.0, P.glass_border)
        .shadow(10.0, 28.0, P.shadow);
    if blur { card.system_material(SystemMaterial::Glass) } else { card }
}

/// A panel's title row: the title, then `actions` at the right (a switch, buttons).
pub fn header(title: &str) -> El {
    row().w_full().h(28.0).center_y().gap(8.0).pl(6.0).pr(2.0).child(row().grow(1.0).child(text(title.to_string()).font(theme::TITLE).color(P.text)))
}

/// Dim small text.
pub fn small(label: impl Into<String>, color: Color) -> El {
    text(label.into()).font(theme::SMALL).color(color)
}

/// A centred dim line standing in for a panel's body ("Wi-Fi is off").
pub fn empty(label: &str) -> El {
    row().w_full().center().py(18.0).child(text(label.to_string()).font(theme::BODY).color(P.text_dim))
}

/// An icon in a circle `size` across, white with dark ink when `on`.
pub fn badge(name: &str, size: f32, on: bool) -> El {
    row()
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .fill(if on { P.accent } else { P.fill_hover })
        .motion(theme::QUICK)
        .child(icon(name, size / 2.0).color(if on { P.ink } else { P.text }))
}

/// A bold title over a dim status line, next to its badge.
pub fn titled(name: &str, on: bool, title: impl Into<String>, status: impl Into<String>) -> El {
    row().w_full().center_y().gap(12.0).child(badge(name, 34.0, on)).child(
        col()
            .grow(1.0)
            .shrink()
            .gap(1.0)
            .child(text(title.into()).font(theme::STRONG).color(P.text).truncate())
            .child(small(status, P.text_dim)),
    )
}

/// A row in a list, as wide as the panel: an icon, the title, and `trailing` at the end.
pub fn list_row(key: impl Into<String>, name: Option<&str>, title: impl Into<String>, trailing: Vec<El>) -> El {
    button(key.into(), Color::TRANSPARENT)
        .w_full()
        .h(40.0)
        .radius(10.0)
        .px(10.0)
        .gap(10.0)
        .children(name.map(|n| icon(n, 17.0).color(P.text.alpha(0.85))))
        .child(row().grow(1.0).shrink().child(text(title.into()).font(theme::BODY).color(P.text).truncate()))
        .children(trailing)
}

/// A key in a small rounded box.
pub fn key_cap(key: &str, ink: Color, fill: Color) -> El {
    row().min_w(22.0).h(22.0).px(6.0).radius(6.0).center().fill(fill).child(text(key.to_uppercase()).font(theme::TINY).color(ink))
}

/// Key caps and what they do ("← → ↵ Pick").
pub fn key_hint(keys: &[&str], what: &str) -> El {
    row()
        .center_y()
        .gap(4.0)
        .children(keys.iter().map(|k| key_cap(k, P.text_dim, P.white.alpha(0.1))))
        .child(row().pl(2.0).child(small(what, P.text_dim)))
}
