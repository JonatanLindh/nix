//! One bar per display: workspaces on the left, the clock centred, status on the right.
//!
//! A `Top`-layer layer-shell overlay anchored across the top that reserves its height. Its state
//! is what the services last pushed into it; the view is a pure function of that.

use std::sync::Arc;

use chrono::{DateTime, Local};
use rune::{Cursor, Cx, El, KeyEvent, LiveText, OverlayHandle, Shape, Tx, canvas, el, row, text};

use crate::bluetooth::BluetoothPanel;
use crate::agents::AgentsPanel;
use crate::calendar::Calendar;
use crate::hosts::HostPanel;
use crate::network::NetworkPanel;
use crate::notifications::{self, Snapshot, view::Center};
use crate::picker::PickerPanel;
use crate::power::PowerPanel;
use crate::tailscale::TailscalePanel;
use crate::tray_menu::TrayMenu;
use crate::panel::{self, Kind};
use crate::services::power_profiles::{self, Profile};
use crate::services::{audio, battery, bluetooth, caffeine, hosts, hyprland, network, privacy, tailscale, tray};
use crate::sound::Sound;
use crate::theme::{self, P};
use crate::icons::icon;
use crate::ui;

pub struct Bar {
    /// The display's output name ("DP-2"), which is also Hyprland's name for the monitor.
    pub monitor: Option<String>,
    pub hypr: Arc<hyprland::State>,
    /// `None` on a machine without a laptop battery.
    pub battery: Option<battery::State>,
    /// "Mon 19 Oct"; changes once a day.
    pub date: String,
    /// "14:21", published every second without touching the view (see `services::clock`).
    pub time: LiveText,
    /// `None` while there's no sound server.
    pub audio: Option<audio::State>,
    /// `None` until NetworkManager answers.
    pub network: Option<network::State>,
    /// `None` while there's no adapter.
    pub bluetooth: Option<bluetooth::State>,
    pub privacy: privacy::State,
    pub tailscale: tailscale::State,
    /// `None` while there's no power profiles daemon.
    pub power: Option<power_profiles::State>,
    pub caffeine: bool,
    pub tray: Vec<tray::Item>,
    pub session_open: bool,
    /// Items on the shelf, and whether it's showing on this bar's monitor.
    pub shelf_count: usize,
    pub shelf_here: bool,
    /// A screen recording's seconds so far, while one runs.
    pub recording: Option<u64>,
    /// Files are being dragged over the shelf button.
    shelf_drop: bool,
    pub picker: crate::services::picker::State,
    /// The pinned hosts' state (`crate::hosts`).
    pub hosts: hosts::Live,
    /// The host whose panel was last opened from this bar.
    pub host_open: Option<String>,
    /// The host pill files are being dragged over.
    pub host_drop: Option<String>,
    /// Where each host pill starts along the bar, for its panel.
    pub host_x: std::collections::HashMap<String, f32>,
    /// The bar's width (the display's), to keep a panel under a pill on the screen.
    pub width: f32,
    /// Claude Code sessions and tasks (`crate::agents`), and where their pill starts.
    pub agents: crate::services::agents::Agents,
    pub agents_x: f32,
    /// Claude's browser (`crate::browser`).
    pub browser: crate::services::browser::State,
    pub notes: Arc<Snapshot>,
    pub panels: Panels,
    /// The panel open from this bar (one at a time).
    pub panel: Option<Kind>,
}

impl Bar {
    pub fn new(monitor: Option<String>, time: LiveText, panels: Panels) -> Self {
        Self {
            monitor,
            hypr: Arc::default(),
            battery: None,
            date: date(&Local::now()),
            time,
            audio: None,
            network: None,
            bluetooth: None,
            privacy: privacy::State::default(),
            tailscale: tailscale::State::default(),
            power: None,
            caffeine: false,
            tray: Vec::new(),
            session_open: false,
            shelf_count: 0,
            shelf_here: false,
            shelf_drop: false,
            recording: None,
            picker: Default::default(),
            hosts: hosts::Live::default(),
            host_open: None,
            host_drop: None,
            host_x: Default::default(),
            width: 0.0,
            agents: Default::default(),
            agents_x: 0.0,
            browser: Default::default(),
            notes: Arc::default(),
            panels,
            panel: None,
        }
    }

    /// Opens `kind` (closing whichever other panel is open), or closes it if it's open.
    pub fn toggle(&self, kind: Kind) {
        if let Some(other) = self.panel.filter(|open| *open != kind) {
            self.with_panel(other, |p, _| p.close());
        }
        self.with_panel(kind, |p, _| p.toggle());
    }

    /// Closes the open panel, if any (a press on the bar between its buttons).
    fn close_panel(&self) {
        if let Some(open) = self.panel {
            self.with_panel(open, |p, _| p.close());
        }
    }

    /// [`Self::toggle`] for a panel at the bar's left, placed under what opened it (left edge `x`).
    fn toggle_at(&self, kind: Kind, x: f32) {
        self.with_panel(kind, move |p, _| p.place(x));
        self.toggle(kind);
    }

    /// Swaps the open panel for `kind`, which gets a back arrow to `from`.
    pub fn swap(&self, kind: Kind, from: Option<Kind>) {
        if let Some(open) = self.panel.filter(|open| *open != kind) {
            self.with_panel(open, |p, _| p.close());
        }
        self.with_panel(kind, move |p, _| p.open_from(from));
    }

    /// Opens host `name`'s panel under its pill, closing any other panel; closes it if it's
    /// already showing that host.
    pub fn host_panel(&mut self, name: String) {
        let showing = self.panel == Some(Kind::Host) && self.host_open.as_deref() == Some(name.as_str());
        if let Some(other) = self.panel.filter(|open| *open != Kind::Host) {
            self.with_panel(other, |p, _| p.close());
        }
        if showing {
            self.with_panel(Kind::Host, |p, _| p.close());
            return;
        }
        // Under the pill, but no further right than the screen allows.
        let x = self.host_x.get(&name).copied().unwrap_or(0.0);
        let x = self.keep_on_screen(x, crate::hosts::WIDTH);
        self.host_open = Some(name.clone());
        self.panels.host.update(move |p, _| p.show(name, x));
    }

    /// Opens the Claude panel under its pill, or closes it.
    pub fn agents_panel(&mut self) {
        if let Some(other) = self.panel.filter(|open| *open != Kind::Agents) {
            self.with_panel(other, |p, _| p.close());
        }
        if self.panel == Some(Kind::Agents) {
            self.with_panel(Kind::Agents, |p, _| p.close());
            return;
        }
        let x = self.keep_on_screen(self.agents_x, crate::agents::WIDTH);
        self.panels.agents.update(move |p, _| p.show_at(x));
    }

    /// `x` for a panel `width` wide under something on the bar, but no further right than the
    /// screen allows.
    fn keep_on_screen(&self, x: f32, width: f32) -> f32 {
        if self.width > 0.0 { x.min(self.width - width - panel::MARGIN - 8.0) } else { x }
    }

    /// Shows `address`'s tray menu under its icon (left edge `x`), closing any other panel.
    fn tray_menu(&self, address: String, x: f32) {
        if let Some(other) = self.panel.filter(|open| *open != Kind::Tray) {
            self.with_panel(other, |p, _| p.close());
        }
        self.panels.tray.update(move |t, _| t.toggle_for(address, x));
    }

    /// Runs `f` on panel `kind`, on its own overlay.
    fn with_panel(&self, kind: Kind, f: impl FnOnce(&mut dyn PanelOps, &mut Tx) + Send + 'static) {
        match kind {
            Kind::Calendar => self.panels.calendar.update(move |c, tx| f(c, tx)),
            Kind::Sound => self.panels.sound.update(move |c, tx| f(c, tx)),
            Kind::Network => self.panels.network.update(move |c, tx| f(c, tx)),
            Kind::Bluetooth => self.panels.bluetooth.update(move |c, tx| f(c, tx)),
            Kind::Power => self.panels.power.update(move |c, tx| f(c, tx)),
            Kind::Notifications => self.panels.notifications.update(move |c, tx| f(c, tx)),
            Kind::Tray => self.panels.tray.update(move |c, tx| f(c, tx)),
            Kind::Tailscale => self.panels.tailscale.update(move |c, tx| f(c, tx)),
            Kind::Picker => self.panels.picker.update(move |c, tx| f(c, tx)),
            Kind::Host => self.panels.host.update(move |c, tx| f(c, tx)),
            Kind::Agents => self.panels.agents.update(move |c, tx| f(c, tx)),
        }
    }
}

/// The panels that hang from one bar.
#[derive(Clone)]
pub struct Panels {
    pub calendar: OverlayHandle<Calendar>,
    pub sound: OverlayHandle<Sound>,
    pub network: OverlayHandle<NetworkPanel>,
    pub bluetooth: OverlayHandle<BluetoothPanel>,
    pub power: OverlayHandle<PowerPanel>,
    pub notifications: OverlayHandle<Center>,
    pub tray: OverlayHandle<TrayMenu>,
    pub tailscale: OverlayHandle<TailscalePanel>,
    pub picker: OverlayHandle<PickerPanel>,
    pub host: OverlayHandle<HostPanel>,
    pub agents: OverlayHandle<AgentsPanel>,
}

/// What the bar asks of a panel, whichever it is.
trait PanelOps {
    fn toggle(&mut self);
    fn close(&mut self);
    fn open_from(&mut self, from: Option<Kind>);
    /// Moves a panel at the bar's left to `x` along it (what it belongs to starts there).
    fn place(&mut self, x: f32);
    fn key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool;
}

impl<T: panel::Panel> PanelOps for T {
    fn toggle(&mut self) {
        panel::toggle(self);
    }

    fn close(&mut self) {
        panel::close(self);
    }

    fn place(&mut self, x: f32) {
        if let Some(me) = &self.host().me {
            me.set_align(rune::Align::Start, (x - panel::MARGIN).max(0.0));
        }
    }

    fn open_from(&mut self, from: Option<Kind>) {
        self.host_mut().from = from;
        panel::open(self);
    }

    fn key(&mut self, key: &KeyEvent, tx: &mut Tx) -> bool {
        panel::on_key(self, key, tx)
    }
}

/// While a panel holds its focus grab, Hyprland gives the keyboard to whichever surface in the
/// grab the pointer is on, which after a click on the bar is the bar. Its keys are the panel's,
/// so pass them on.
pub fn on_key(s: &mut Bar, key: &KeyEvent, _: &mut Tx) -> bool {
    let Some(open) = s.panel else { return false };
    let key = key.clone();
    s.with_panel(open, move |p, tx| {
        p.key(&key, tx);
    });
    true
}

pub fn date(now: &DateTime<Local>) -> String {
    now.format("%a %-d %b").to_string()
}

pub fn time(now: &DateTime<Local>) -> String {
    now.format("%H:%M").to_string()
}

pub fn view(s: &Bar, _: &mut Cx<Bar>) -> El {
    // Centred on the bar itself: the sides take equal shares around the clock.
    let mut left = row()
        .grow(1.0)
        .shrink()
        .center_y()
        .gap(theme::GAP)
        .child(shelf_button(s))
        .children(s.picker.slot_shown.then(|| picker_slot(s)))
        .child(separator())
        .children(s.monitor.as_deref().map(|m| workspaces(&s.hypr, m)));
    // Last, since it grows and shrinks as apps come and go.
    if !s.tray.is_empty() {
        left = left.child(separator()).child(tray(&s.tray));
    }
    let right = row()
        .grow(1.0)
        .center_y()
        .justify_end()
        .gap(2.0)
        .children(crate::browser::pill(s))
        .children(crate::agents::pill(s))
        .children(crate::hosts::pills(s))
        .children(s.recording.map(recording))
        .children(privacy(&s.privacy))
        .children(power_profile(s.power.as_ref()))
        .children(s.tailscale.funnel_active().then(|| funnel(s)))
        .children(s.audio.as_ref().map(|a| volume(a, s.panel == Some(Kind::Sound))))
        .children(s.bluetooth.as_ref().map(|b| panel_icon(s, Kind::Bluetooth, "bluetooth", 17.0, b.color())))
        .children(s.network.as_ref().map(|n| panel_icon(s, Kind::Network, n.icon(), 18.0, n.color())))
        .children(s.battery.as_ref().map(|b| battery(b, s.panel == Some(Kind::Power))))
        .child(el().px(4.0).child(separator()))
        .child(caffeine_button(s.caffeine, s.battery.is_none() && s.panel == Some(Kind::Power)))
        .child(bell(s))
        .child(session_button(s));
    row()
        .w_full()
        .h_full()
        .center_y()
        .px(theme::BAR_PADDING)
        .fill(P.bar)
        // Between the buttons, a press closes the open panel, as one outside the bar does.
        .on_background_press(|s: &mut Bar| s.close_panel())
        .on_layout_tx(|s: &mut Bar, [_, _, w, _], tx: &mut Tx| {
            s.width = w;
            tx.live_only();
        })
        .child(left)
        .child(clock(s))
        .child(right)
}

/// "Mon 19 Oct  14:21": opens the calendar.
fn clock(s: &Bar) -> El {
    ui::button("clock", ui::rest(s.panel == Some(Kind::Calendar)))
        .px(12.0)
        .gap(10.0)
        .child(text(s.date.as_str()).font(theme::BODY).color(P.text_dim))
        // The placeholder sizes the box; tabular digits keep every time the same width.
        .child(text("00:00").live_text(&s.time).font(theme::STRONG).color(P.text))
        .on_press(|s: &mut Bar| s.toggle(Kind::Calendar))
}

/// The output's volume as an icon: opens the sound panel, right click mutes, scrolling changes
/// the volume.
fn volume(state: &audio::State, open: bool) -> El {
    let color = if state.muted() { P.text.alpha(0.5) } else { P.text };
    let output = state.output.as_ref().map(|d| d.id);
    ui::button("audio", ui::rest(open))
        .px(8.0)
        .child(icon(state.icon(), 18.0).color(color).key("audio-icon"))
        .on_press(|s: &mut Bar| s.toggle(Kind::Sound))
        .on_secondary_press(move |_: &mut Bar, _, _: &mut Tx| {
            if let Some(id) = output {
                audio::toggle_mute(id);
            }
        })
        .on_wheel(|_: &mut Bar, e: rune::WheelEvent, _: &mut Tx| {
            if e.dy == 0.0 || e.momentum {
                return false;
            }
            audio::nudge(e.dy > 0.0);
            true
        })
}

/// Workspace pills: numbers, bright when they hold windows and faint when empty. The shown one
/// sits on a lit pill that glides from the old workspace to the new one when you switch.
fn workspaces(hypr: &hyprland::State, monitor: &str) -> El {
    let shown = hypr.shown_on(monitor);
    row().key("workspaces").center_y().gap(4.0).px(4.0).children(hypr.slots(monitor).into_iter().map(|id| {
        let ws = hypr.workspace(id).filter(|w| w.monitor == monitor);
        let is_shown = shown == Some(id);
        let color = if is_shown {
            P.text
        } else if hypr.urgent.contains(&id) {
            P.warn
        } else if ws.is_some_and(|w| w.windows > 0) {
            P.text.alpha(0.92)
        } else {
            P.text_faint
        };
        let name = ws.map_or_else(|| id.to_string(), |w| w.name.clone());
        let pill = row()
            .key(format!("ws-{id}"))
            .hit()
            .center()
            .h(20.0)
            .min_w(20.0)
            .px(6.0)
            .radius(10.0)
            .hover_fill(P.fill_hover)
            .cursor(Cursor::Pointer)
            .motion(theme::GLIDE)
            .on_press(move |_: &mut Bar| hyprland::focus_workspace(id));
        // The lit pill is one element as far as motion goes: `matched` flies it between pills,
        // `matched_in_place` keeps it under the numbers.
        let indicator = is_shown.then(|| {
            el().key("ws-lit")
                .matched("ws-lit")
                .matched_in_place()
                .matched_motion(theme::GLIDE)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(10.0)
                .fill(P.fill_active)
        });
        // Keyed, so the number stays the same element when the lit pill comes or goes in front
        // of it; unkeyed it would be matched by position and fade out and back in.
        let number = text(name).key(format!("ws-{id}-number")).font(theme::SMALL).color(color);
        pill.w(if is_shown { 34.0 } else { 20.0 }).children(indicator).child(number)
    }))
}

/// The battery: a glyph whose fill is the charge, and the percentage.
fn battery(b: &battery::State, open: bool) -> El {
    let fill = if b.low() {
        P.warn
    } else if b.charging {
        P.online
    } else {
        P.text
    };
    let faint = P.text.alpha(0.5);
    let level = (19.0 * b.percent as f32 / 100.0).round().max(2.0);
    // A 28×13 outline, the charge inside it, the nub, and a bolt over it all while charging.
    let mut glyph = el()
        .size(28.0, 13.0)
        .child(el().absolute(0.0, 0.0).size(23.0, 13.0).radius(3.5).border(1.0, faint))
        .child(el().absolute(2.0, 2.0).size(level, 9.0).radius(2.0).fill(fill))
        .child(el().absolute(24.0, 4.0).size(2.0, 5.0).radius(1.0).fill(faint));
    if b.charging {
        let bolt = Shape::new().fill_svg("M13.2 1.5 8.6 7.3h3.4l-1 4.2 4.8-6.1h-3.4z", P.white).view_box(28.0, 13.0);
        glyph = glyph.child(canvas(bolt).absolute(0.0, 0.0).size(28.0, 13.0));
    }
    let color = if b.low() { P.warn_text } else { P.text };
    ui::button("battery", ui::rest(open))
        .on_press(|s: &mut Bar| s.toggle(Kind::Power))
        .gap(6.0)
        .child(glyph)
        .child(text(format!("{}%", b.percent)).font(theme::BODY).color(color))
}

/// The colour picker's slot: a swatch of the last colour in a white ring. Left click opens the
/// picker panel under it, right click picks. Shown once the picker is first used (super+shift+c),
/// until "Remove from bar".
fn picker_slot(s: &Bar) -> El {
    let swatch = el()
        .key("picker-swatch")
        .size(18.0, 18.0)
        .radius(9.0)
        .fill(crate::services::picker::color(s.picker.hex()))
        .border(1.5, P.white.alpha(0.85))
        .motion(theme::QUICK);
    ui::button("picker", ui::rest(s.panel == Some(Kind::Picker)))
        .size(31.0, 26.0)
        .px(0.0)
        .center()
        .child(swatch)
        .on_press(|s: &mut Bar, tx: &mut Tx| {
            let x = tx.press_point().map_or(0.0, |p| p.window_x - p.x);
            s.toggle_at(Kind::Picker, x);
        })
        .on_secondary_press(|_: &mut Bar, _, _: &mut Tx| crate::services::picker::pick())
}

/// A thin upright line between groups.
fn separator() -> El {
    el().w(1.0).h(16.0).fill(P.bar_divider)
}

/// A status icon that opens its panel.
fn panel_icon(s: &Bar, kind: Kind, name: &'static str, size: f32, color: rune::Color) -> El {
    ui::button(format!("{kind:?}"), ui::rest(s.panel == Some(kind)))
        .px(8.0)
        .child(icon(name, size).color(color))
        .on_press(move |s: &mut Bar| s.toggle(kind))
}

/// One pill while something records the camera, microphone or screen, an icon for each in its
/// own colour, so they stand out from what the user turned on (which uses the accent).
fn privacy(state: &privacy::State) -> Option<El> {
    if !state.any() {
        return None;
    }
    let shown: Vec<_> = [(state.camera, "camera", 17.0, P.camera), (state.mic, "mic", 14.0, P.mic), (state.screen, "monitor", 15.0, P.screen)]
        .into_iter()
        .filter(|(on, ..)| *on)
        .collect();
    // A lone icon gets a little more room either side.
    let pad = if shown.len() > 1 { 8.0 } else { 9.0 };
    Some(
        row()
            .key("privacy")
            .center_y()
            .gap(7.0)
            .h(22.0)
            .px(pad)
            .mr(4.0)
            .radius(11.0)
            .fill(P.white.alpha(0.12))
            .transition(rune::Transition::opacity().combined(rune::Transition::scale(0.9)))
            .children(shown.into_iter().map(|(_, name, size, color)| icon(name, size).color(color))),
    )
}

/// The power profile, only off Balanced; a click goes back to it.
fn power_profile(power: Option<&power_profiles::State>) -> Option<El> {
    let profile = power?.active;
    (profile != Profile::Balanced).then(|| {
        ui::button("power-profile", ui::rest(false))
            .px(8.0)
            .child(icon(profile.icon(), 16.0).color(P.accent))
            .on_press(|_: &mut Bar| power_profiles::pick(Profile::Balanced))
    })
}

/// Only while a Tailscale funnel makes something reachable from the public internet.
fn funnel(s: &Bar) -> El {
    panel_icon(s, Kind::Tailscale, "tailscale", 16.0, P.accent)
}

/// Keeps the screen awake (a logind idle inhibitor). Right click opens the power panel, the only
/// way to it on a machine without a battery.
fn caffeine_button(on: bool, open: bool) -> El {
    let rest = if on { P.accent.alpha(0.22) } else { ui::rest(open) };
    ui::button("caffeine", rest)
        .on_secondary_press(|s: &mut Bar, _, _: &mut Tx| s.toggle(Kind::Power))
        .px(8.0)
        .child(icon("coffee", 17.0).color(if on { P.accent } else { P.text }))
        .on_press(|_: &mut Bar| caffeine::toggle())
}

/// The bell: a moon while do-not-disturb is on, with a dot while it has held notifications back
/// that haven't been seen. Click opens the history, right click toggles do-not-disturb.
fn bell(s: &Bar) -> El {
    let dnd = s.notes.dnd;
    let dot = (s.notes.unread() > 0).then(|| {
        el().key("bell-dot")
            .absolute(21.0, 3.0)
            .size(10.0, 10.0)
            .radius(5.0)
            .fill(P.accent)
            .border(1.5, theme::srgb(0x081216, 0.8))
            .transition(rune::Transition::scale(0.3).combined(rune::Transition::opacity()))
    });
    ui::button("bell", ui::rest(s.panel == Some(Kind::Notifications)))
        .px(8.0)
        .child(icon(if dnd { "moon" } else { "bell" }, 17.0).color(if dnd { P.screen } else { P.text }).key(if dnd { "moon" } else { "bell" }))
        .children(dot)
        .on_press(|s: &mut Bar| s.toggle(Kind::Notifications))
        .on_secondary_press(|_: &mut Bar, _, _: &mut Tx| notifications::toggle_dnd())
}

/// While a screen recording runs: a red dot and the time so far. A click stops it.
fn recording(seconds: u64) -> El {
    ui::button("recording", P.warn.alpha(0.22))
        .gap(6.0)
        .child(el().size(9.0, 9.0).radius(4.5).fill(P.warn))
        .child(text(crate::screenshot::geometry::elapsed(seconds)).font(theme::MONO).color(P.text))
        .on_press(|_: &mut Bar| crate::screenshot::stop())
}

/// The shelf: shows or hides it on this monitor, with a count. Also a drop target: files dropped
/// on it go on the shelf, and a drag that rests on it opens the shelf so the drop can land there.
fn shelf_button(s: &Bar) -> El {
    let rest = if s.shelf_drop { P.accent.alpha(0.32) } else { ui::rest(s.shelf_here) };
    let count = (s.shelf_count > 0).then(|| {
        row()
            .key("shelf-count")
            .absolute(19.0, 1.0)
            .h(14.0)
            .min_w(14.0)
            .px(4.0)
            .center()
            .radius(7.0)
            .fill(P.accent)
            .transition(rune::Transition::scale(0.3).combined(rune::Transition::opacity()))
            .child(text(s.shelf_count.to_string()).font(theme::BADGE).color(P.ink))
    });
    ui::button("shelf", rest)
        .px(8.0)
        .child(icon("inbox", 17.0).color(P.text))
        .children(count)
        .on_press(|s: &mut Bar| crate::shelf::toggle(s.monitor.clone()))
        .on_drop_files(|s: &mut Bar, paths: &[std::path::PathBuf], _| {
            s.shelf_drop = false;
            let paths = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            crate::shelf::dropped_on_button(s.monitor.clone(), paths);
        })
        .on_drop_hover(|s: &mut Bar, over, _| {
            s.shelf_drop = over;
            crate::shelf::drag_over_button(if over { s.monitor.clone() } else { None });
        })
}

/// The session menu: lock, suspend, log out, shut down, ...
fn session_button(s: &Bar) -> El {
    ui::button("power", ui::rest(s.session_open))
        .px(8.0)
        .child(icon("power", 18.0).color(P.text))
        .on_press(|s: &mut Bar| crate::session::toggle(s.monitor.clone()))
}

/// Tray icons: a click activates the item (or shows its menu, for items that are only a menu),
/// a middle click is its secondary action. Theme icons take the bar's colour unless the item
/// asks for attention; app pixmaps come mostly grey.
fn tray(items: &[tray::Item]) -> El {
    const SIZE: f32 = 15.0;
    row().key("tray").center_y().gap(2.0).children(items.iter().map(|item| {
        let opacity = if item.status == tray::Status::Passive { 0.5 } else { 0.85 };
        let attention = item.status == tray::Status::NeedsAttention;
        let glyph = match &item.icon {
            Some(tray::Icon::Svg(art)) if attention => el().size(SIZE, SIZE).pixels_fit(&art.pixels, rune::SurfaceFit::Fit).opacity(opacity),
            Some(tray::Icon::Svg(art)) => {
                el().size(SIZE, SIZE).pixels_fit(&art.pixels, rune::SurfaceFit::Fit).pixels_tint(P.text.alpha(opacity))
            }
            Some(tray::Icon::Raster { grey, color }) => {
                let art = if attention { color } else { grey };
                el().size(SIZE, SIZE).pixels_fit(&art.pixels, rune::SurfaceFit::Fit).opacity(opacity)
            }
            // Something to click while its icon is missing.
            None => icon("more", SIZE).color(P.text.alpha(opacity)),
        };
        let address = item.address.clone();
        let (secondary, menu) = (address.clone(), address.clone());
        let only_menu = item.only_menu;
        ui::button(format!("tray-{address}"), ui::rest(false))
            .px(6.0)
            .child(glyph)
            .on_press(move |s: &mut Bar, tx: &mut Tx| {
                if only_menu {
                    let x = tx.press_point().map_or(0.0, |p| p.window_x - p.x);
                    s.tray_menu(address.clone(), x);
                } else {
                    crate::runtime::detach(tray::activate(address.clone()));
                }
            })
            .on_secondary_press_local(move |s: &mut Bar, p: rune::PointerEvent, _: &mut Tx| s.tray_menu(menu.clone(), p.window_x - p.x))
            .on_middle_press(move |_: &mut Bar| crate::runtime::detach(tray::secondary(secondary.clone())))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::hyprland::{Monitor, State, Workspace};

    fn hypr(shown: i32) -> State {
        let ws = |id: i32| Workspace { id, name: id.to_string(), monitor: "DP-1".into(), windows: 1 };
        State {
            monitors: vec![Monitor { name: "DP-1".into(), active_workspace: shown, focused: true }],
            workspaces: vec![ws(1), ws(2), ws(3)],
            urgent: Default::default(),
        }
    }

    fn pills(s: &State, _: &mut Cx<State>) -> El {
        workspaces(s, "DP-1")
    }

    /// Switching workspace moves the lit pill; the numbers must stay put, not fade out and in.
    #[test]
    fn switching_keeps_the_numbers() {
        let env = rune::Env { system_dark: true, scale: 1.0 };
        let mut rt = rune::Runtime::new(hypr(1), pills, (300.0, 34.0), env);
        rt.frame(0.0);
        rt.update(|s, _| *s = hypr(3));
        rt.frame(0.0);
        for _ in 0..4 {
            rt.frame(1.0 / 60.0);
            let exiting: Vec<_> =
                rt.elements().into_iter().filter(|e| e.exiting && e.text.is_some()).map(|e| e.text).collect();
            assert!(exiting.is_empty(), "numbers exiting: {exiting:?}");
        }
    }
}
