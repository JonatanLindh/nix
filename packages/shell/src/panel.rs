//! What every panel shares: an overlay of its own on the `Top` layer that hangs under the bar,
//! with a glass card in a fixed-size transparent surface (room for the card to grow, see `spec`,
//! and for its shadow; only the card takes clicks). One panel is open at a time, which the bar
//! keeps track of.
//!
//! While open, a panel holds the keyboard exclusively (`KeyPolicy::Exclusive`) and rune's
//! outside-press catcher covers every output: a press anywhere else closes it. The catcher keeps
//! clear of the bar's exclusive zone, so the bar's buttons still work. It sits above the panel
//! (same layer, made later), so the card's laid-out rect is cut out of it as a hole.
//!
//! A panel's state embeds a [`Host`] and implements [`Panel`]; the functions here do the rest.

use rune::{
    Align, DisplayTarget, El, Key, KeyEvent, KeyPolicy, OutsideArea, OutsideHoleFrame, OverlayHandle, OverlayInput, OverlayOptions,
    OverlaySpec, PointerButton, ScreenEdge, Transition, Tx, WaylandLayer, col, row,
};

use crate::bar::Bar;
use crate::theme;

/// Which panel. The bar has one of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Calendar,
    Sound,
    Network,
    Bluetooth,
    Power,
    Notifications,
    Tray,
    Tailscale,
    Picker,
    /// A pinned host's (`crate::hosts`).
    Host,
    /// Claude Code sessions and tasks (`crate::agents`).
    Agents,
}

/// Where a panel hangs along the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Center,
    Right,
}

/// Transparent room around the card for its shadow.
pub const MARGIN: f32 = 24.0;
/// Distance from the screen's edge for a panel at the bar's side (where no shadow shows past
/// the edge anyway).
const EDGE: f32 = 8.0;
/// The panel's side of the overlay plumbing.
pub struct Host<T: 'static> {
    pub kind: Kind,
    pub side: Side,
    pub me: Option<OverlayHandle<T>>,
    /// The bar it hangs from, which lights the panel's button while it's open.
    pub bar: Option<OverlayHandle<Bar>>,
    pub open: bool,
    /// The card is in the view. It outlives `open` by a frame or two as the panel closes, drawn
    /// without its blur, so that the exit rune plays from its last frame has no blur either (the
    /// compositor's blur region wouldn't fade with it).
    pub card: bool,
    /// The card's rect in the surface, the hole in the outside-press catcher.
    pub card_rect: Option<[f32; 4]>,
    /// The panel it was opened from (Tailscale from the network panel), which its back arrow
    /// returns to.
    pub from: Option<Kind>,
}

impl<T> Host<T> {
    pub fn new(kind: Kind, side: Side) -> Self {
        Self { kind, side, me: None, bar: None, open: false, card: false, card_rect: None, from: None }
    }

    /// Swaps this panel for `to`, which gets a back arrow to this one.
    pub fn swap(&self, to: Kind) {
        let from = self.kind;
        if let Some(bar) = &self.bar {
            bar.update(move |b, _| b.swap(to, Some(from)));
        }
    }
}

/// A panel's title row with a back arrow first, when it was opened from another panel.
pub fn header_with_back<T: Panel>(host: &Host<T>, title: &str) -> El {
    match host.from {
        Some(from) => {
            let back = crate::ui::circle_button("back", "chevron-left").on_press(move |s: &mut T| {
                let host = s.host();
                if let Some(bar) = &host.bar {
                    bar.update(move |b, _| b.swap(from, None));
                }
            });
            // The arrow takes the title's inset; actions added after it still end the row.
            row()
                .w_full()
                .h(28.0)
                .center_y()
                .gap(4.0)
                .pr(2.0)
                .child(back)
                .child(row().grow(1.0).child(rune::text(title.to_string()).font(crate::theme::TITLE).color(crate::theme::P.text)))
        }
        None => crate::ui::header(title),
    }
}

pub trait Panel: Sized + 'static {
    fn host(&self) -> &Host<Self>;
    fn host_mut(&mut self) -> &mut Host<Self>;
    /// About to show.
    fn opening(&mut self) {}
    /// The surface is gone: back to the state it opens in, without animating.
    fn reset(&mut self) {}
    /// Keys other than Escape (which closes).
    fn key(&mut self, _key: &KeyEvent, _tx: &mut Tx) -> bool {
        false
    }
}

/// The overlay for a panel `width` points wide (the card's width) on `display`, whose surface is
/// `height` points tall whatever the card's height: the card grows and shrinks inside it (a
/// dropdown unfolding, the agenda loading). Resizing the surface instead would make Hyprland
/// animate the layer's new size, stretching the old frame to it, which looks like the whole
/// panel springing. The rest of the surface is transparent and lets clicks through.
pub fn spec<T: Panel>(name: &'static str, side: Side, width: f32, height: f32, display: DisplayTarget, view: fn(&T, &mut rune::Cx<T>) -> El) -> OverlaySpec<T> {
    // On the top edge under the bar's reserved zone (`ExclusiveZone::Auto` keeps clear of it).
    let (align, surface_width) = match side {
        // Moved along the bar to what it belongs to (`OverlayHandle::set_align`).
        Side::Left => (Align::Start, width + 2.0 * MARGIN),
        Side::Center => (Align::Center, width + 2.0 * MARGIN),
        Side::Right => (Align::End, width + MARGIN + EDGE),
    };
    OverlaySpec::new(name, (surface_width, height), view)
        .options(OverlayOptions {
            display,
            keys: KeyPolicy::Exclusive,
            // Only the card takes clicks; its shadow lets them through.
            input: OverlayInput::Regions,
            ..Default::default()
        })
        .edge(ScreenEdge::Top)
        .align(align)
        .wayland_layer(WaylandLayer::Top)
        .outside(name, pressed_outside::<T>)
        .outside_all_outputs(true)
        .outside_hole_frame(OutsideHoleFrame::Overlay)
        .animate_reveal()
        .on_key(on_key::<T>)
}

/// Tells `panel` about itself (to show and hide) and the bar it hangs from.
pub fn hang<T: Panel>(panel: &OverlayHandle<T>, bar: &OverlayHandle<Bar>) {
    let (me, bar) = (panel.clone(), bar.clone());
    panel.update(move |p, _| {
        let host = p.host_mut();
        host.me = Some(me);
        host.bar = Some(bar);
    });
}

pub fn toggle<T: Panel>(s: &mut T) {
    if s.host().open { close(s) } else { open(s) }
}

/// Shows the panel. The card enters as the surface maps (`animate_reveal`).
pub fn open<T: Panel>(s: &mut T) {
    s.opening();
    let host = s.host_mut();
    let Some(me) = &host.me else { return };
    host.open = true;
    host.card = true;
    me.show();
    me.request_keys();
    me.set_outside(Some(outside(host.card_rect)));
    tell_bar(host, true);
}

/// Closes: the card drops its blur, then leaves (its entrance played backwards), then the
/// surface goes (`leave`). The animation is all the shell's, so when one panel replaces another
/// (`Bar::swap`, or a different bar button) the old card leaves as the new one arrives.
pub fn close<T: Panel>(s: &mut T) {
    let host = s.host_mut();
    let Some(me) = host.me.clone() else { return };
    if !host.open {
        return;
    }
    host.open = false;
    me.set_outside(None);
    me.release_keys();
    tell_bar(host, false);
    crate::leave::leave(me, |s: &T| !s.host().open, |s: &mut T| s.host_mut().card = false, T::reset);
}

fn tell_bar<T>(host: &Host<T>, open: bool) {
    let kind = host.kind;
    if let Some(bar) = &host.bar {
        bar.update(move |b, _| {
            if open {
                b.panel = Some(kind);
            } else if b.panel == Some(kind) {
                b.panel = None;
            }
            // A panel covers the notification popups on its monitor.
            crate::notifications::view::covered(b.monitor.clone(), b.panel.is_some());
            crate::osd::panel(b.monitor.clone(), b.panel);
        });
    }
}

/// A press outside the panel and the bar.
fn pressed_outside<T: Panel>(s: &mut T, _: PointerButton, _: &mut Tx) {
    close(s);
}

pub fn on_key<T: Panel>(s: &mut T, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.key == Key::Escape {
        close(s);
        return true;
    }
    s.key(key, tx)
}

/// The panel's view: `card` in the transparent surface, or nothing once it's gone. `card` gets
/// whether the panel is open (blurred) or closing (see [`close`]).
pub fn surface<T: Panel>(host: &Host<T>, card: impl FnOnce(bool) -> El) -> El {
    // Room for the shadow; on top just the gap under the bar.
    let surface = col().w_full().pt(theme::PANEL_GAP).pb(MARGIN);
    let surface = match host.side {
        Side::Left | Side::Center => surface.px(MARGIN),
        Side::Right => surface.pl(MARGIN).pr(EDGE),
    };
    // Gone before the surface, so its exit plays while there's still a surface to play on.
    if !host.card {
        return surface;
    }
    // Drops in from the bar: a short slide and fade as the surface maps.
    let enter = Transition::offset(0.0, -10.0).combined(Transition::opacity()).combined(Transition::scale(0.98));
    let card = card(host.open).transition(enter).on_layout_tx(|s: &mut T, rect, tx| {
        let host = s.host_mut();
        host.card_rect = Some(rect);
        if let (true, Some(me)) = (host.open, &host.me) {
            me.set_outside(Some(outside(Some(rect))));
        }
        tx.live_only();
    });
    surface.child(card)
}

/// The catcher everywhere but the card.
fn outside(card: Option<[f32; 4]>) -> OutsideArea {
    OutsideArea { holes: card.into_iter().collect(), ..Default::default() }
}
