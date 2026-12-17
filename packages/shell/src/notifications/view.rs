//! Where notifications are shown: the popups (top right of the focused monitor), the history
//! panel (from the bar's bell or `shell msg notifications`), and the bell itself.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Local};
use rune::{
    Color, Cursor, DisplayTarget, El, ExclusiveZone, Key, KeyEvent, OverlayInput, OverlayOptions, OverlaySpec, ScreenEdge,
    SurfaceFit, Transition, Tx, WaylandLayer, col, el, row, text,
};

use super::{Entry, Snapshot};
use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::icons::Image;
use crate::services::notifications::Urgency;
use crate::theme::{self, P};
use crate::ui;

const CARD_RADIUS: f32 = 18.0;
/// Fixed: resizing a layer surface makes Hyprland animate it. Only the cards take input and are
/// blurred behind.
const POPUPS_HEIGHT: f32 = 720.0;
const SPACING: f32 = 10.0;

// The popups.

pub struct Popups {
    pub snap: Arc<Snapshot>,
    /// The card under the pointer, whose × shows.
    hovered: Option<u32>,
    /// On its way out (`leave`): the cards are drawn without their blur, then go (`gone`).
    leaving: bool,
    gone: bool,
}

impl Popups {
    pub fn new() -> Self {
        Self { snap: Arc::default(), hovered: None, leaving: false, gone: false }
    }
}

/// Top right under the bars, over windows; never takes the keyboard.
pub fn popups_spec(display: DisplayTarget) -> OverlaySpec<Popups> {
    OverlaySpec::new("shell:notifications", (theme::PANEL_WIDTH, POPUPS_HEIGHT), popups_view)
        .options(OverlayOptions { display, input: OverlayInput::Regions, ..Default::default() })
        .edge(ScreenEdge::Top)
        .align(rune::Align::End)
        .margin(4.0)
        .inset(8.0)
        .wayland_layer(WaylandLayer::Overlay)
        // Clear of the bars' zone.
        .exclusive_zone(ExclusiveZone::Auto)
}

/// Which monitor shows the popups: the focused one, unless a panel is open there.
struct Place {
    focused: Option<String>,
    covered: BTreeSet<String>,
    any: bool,
    /// The monitor whose popups are showing.
    showing: Option<Option<String>>,
}

static PLACE: Mutex<Place> = Mutex::new(Place { focused: None, covered: BTreeSet::new(), any: false, showing: None });

/// Focus moved to `monitor`.
pub fn focused(monitor: Option<String>) {
    PLACE.lock().unwrap().focused = monitor;
    sync();
}

/// A panel opened (or closed) on `monitor`, which covers the popups there.
pub fn covered(monitor: Option<String>, covered: bool) {
    let Some(monitor) = monitor else { return };
    {
        let mut place = PLACE.lock().unwrap();
        if covered { place.covered.insert(monitor) } else { place.covered.remove(&monitor) };
    }
    sync();
}

/// New notifications for the popups.
pub fn show(snap: Arc<Snapshot>) {
    PLACE.lock().unwrap().any = !snap.popups.is_empty();
    crate::screens::set_animated("notifications", |s| &s.popups, move |p: &mut Popups| p.snap = snap.clone());
    sync();
}

fn sync() {
    let overlays = crate::screens::with(|screens| screens.iter().map(|s| (s.name(), s.popups.clone())).collect::<Vec<_>>());
    let mut place = PLACE.lock().unwrap();
    let want = place.focused.clone().filter(|m| place.any && !place.covered.contains(m));
    // Hyprland not heard from yet: the first monitor.
    let want = match (&want, place.focused.is_none() && place.any) {
        (None, true) => overlays.first().map(|(m, _)| m.clone()),
        (Some(m), _) => Some(Some(m.clone())),
        _ => None,
    };
    if place.showing == want {
        return;
    }
    place.showing = want.clone();
    drop(place);
    for (monitor, overlay) in &overlays {
        if want.as_ref() == Some(monitor) {
            overlay.update(|p, _| {
                p.leaving = false;
                p.gone = false;
            });
            overlay.show();
        } else {
            overlay.update(|p, _| p.leaving = true);
            crate::leave::leave(overlay.clone(), |p| p.leaving, |p| p.gone = true, |p| p.gone = false);
            super::pause(false);
        }
    }
}

fn popups_view(s: &Popups, _: &mut rune::Cx<Popups>) -> El {
    let shown = if s.gone { &[][..] } else { &s.snap.popups[..] };
    let blur = !s.leaving;
    let cards = shown.iter().map(|entry| {
        let id = entry.notification.id;
        let critical = entry.notification.urgency == Urgency::Critical;
        let mut body = col().w_full().gap(10.0).child(card(entry, "now".into(), 6));
        if !entry.notification.actions.is_empty() {
            body = body.child(actions::<Popups>(entry));
        }
        let mut glass = col()
            .key(format!("popup-{id}"))
            .hit()
            .w_full()
            .padding(12.0)
            .radius(CARD_RADIUS)
            .fill(P.glass)
            .border(1.0, if critical { P.warn.alpha(0.6) } else { P.glass_border })
            .shadow(8.0, 20.0, P.shadow)
            .cursor(Cursor::Pointer)
            .transition(Transition::offset(24.0, 0.0).combined(Transition::opacity()))
            .on_hover_change(move |s: &mut Popups, inside, _| {
                if inside {
                    s.hovered = Some(id);
                } else if s.hovered == Some(id) {
                    s.hovered = None;
                }
            })
            .on_press(move |_: &mut Popups| super::activate(id))
            .child(body);
        if s.hovered == Some(id) {
            glass = glass.child(close_button(format!("hide-{id}"), move |_: &mut Popups| super::hide(id)));
        }
        if blur { glass.system_material(rune::SystemMaterial::Glass) } else { glass }
    });
    col()
        .w_full()
        .child(
            col()
                .key("popups")
                .w_full()
                .gap(SPACING)
                // The countdown stops while the pointer is over them.
                .on_hover_change(|_: &mut Popups, inside, _| super::pause(inside))
                .children(cards),
        )
}

/// Two a row; one alone gets the whole row, as its text is often a sentence.
fn actions<S: 'static>(entry: &Entry) -> El {
    let id = entry.notification.id;
    let pills: Vec<El> = entry
        .notification
        .actions
        .iter()
        .map(|(key, label)| {
            let key = key.clone();
            ui::button(format!("{id}-{key}"), P.fill)
                .h(30.0)
                .radius(15.0)
                .grow(1.0)
                .center()
                .child(text(label.clone()).font(theme::SMALL).color(P.text).truncate())
                .on_press(move |_: &mut S| super::invoke(id, key.clone()))
        })
        .collect();
    let mut rows = col().w_full().gap(8.0);
    let mut pills = pills.into_iter().peekable();
    while pills.peek().is_some() {
        rows = rows.child(row().w_full().gap(8.0).children(pills.by_ref().take(2)));
    }
    rows
}

/// The × in a card's corner.
fn close_button<S: 'static>(key: String, press: impl Fn(&mut S) + 'static) -> El {
    ui::button(key, P.fill_hover)
        .pin(None, Some(8.0), Some(8.0), None)
        .size(22.0, 22.0)
        .px(0.0)
        .radius(11.0)
        .center()
        .child(icon("close", 12.0).color(P.text))
        .on_press(press)
}

/// What a notification says: its icon (or a coloured letter), app name and time, the summary,
/// the body (up to `body_lines` lines), and its picture under them unless it's an avatar.
fn card(entry: &Entry, time: String, body_lines: usize) -> El {
    let n = &entry.notification;
    let avatar = n.picture.as_ref().filter(|p| p.avatar).map(|p| &p.image);
    let thumb = n.picture.as_ref().filter(|p| !p.avatar).map(|p| &p.image);
    let tile = match avatar.or(n.icon.as_ref()) {
        Some(image) => picture(image).size(32.0, 32.0).clip_rounded(9.0),
        None => row()
            .size(32.0, 32.0)
            .center()
            .radius(9.0)
            .fill(tint(&n.app))
            .child(text(n.app.chars().next().unwrap_or('?').to_uppercase().to_string()).font(theme::TITLE).color(P.white)),
    };
    let dim = P.text.alpha(0.66);
    let app_color = if n.urgency == Urgency::Critical { P.warn_text } else { dim };
    let mut words = col().grow(1.0).shrink().gap(3.0).child(
        row()
            .w_full()
            .pr(26.0)
            .center_y()
            .child(row().grow(1.0).shrink().child(text(n.app.clone()).font(theme::SMALL).color(app_color).truncate()))
            .child(text(time).font(theme::MONO_TINY).color(dim)),
    );
    if !n.summary.is_empty() {
        let summary = n.summary.split_whitespace().collect::<Vec<_>>().join(" ");
        words = words.child(text(summary).font(theme::STRONG).color(P.text).max_lines(2));
    }
    if !n.body.is_empty() {
        words = words.child(text(n.body.clone()).font(theme::SMALL).color(P.text.alpha(0.82)).max_lines(body_lines));
    }
    if let Some(image) = thumb {
        words = words.child(el().mt(6.0).w_full().h(96.0).clip_rounded(9.0).child(picture(image).w_full().h_full()));
    }
    row().w_full().gap(12.0).child(tile).child(words)
}

fn picture(image: &Image) -> El {
    el().pixels_fit(image.pixels(), SurfaceFit::Fill)
}

/// A stable colour per app, for the letter tile.
fn tint(app: &str) -> Color {
    const COLORS: [u32; 8] = [0x8a3f78, 0x2f8f7f, 0x5865c9, 0x2b4a6e, 0x9a5b2e, 0x3f7a4a, 0x7a4fa8, 0xa8434f];
    let h = app.chars().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    theme::srgb(COLORS[h as usize % COLORS.len()], 1.0)
}

/// "14:02", or with the day when it's older than today.
fn when(time: DateTime<Local>) -> String {
    if time.date_naive() == Local::now().date_naive() { time.format("%H:%M").to_string() } else { time.format("%a %H:%M").to_string() }
}

// The history panel.

pub struct Center {
    pub host: Host<Center>,
    pub snap: Arc<Snapshot>,
    /// Of the notifications listed.
    selected: usize,
}

impl Center {
    pub fn new() -> Self {
        Self { host: Host::new(Kind::Notifications, Side::Right), snap: Arc::default(), selected: 0 }
    }

    fn current(&self) -> Option<&Entry> {
        let listed: Vec<_> = self.snap.listed().collect();
        listed.get(self.selected.min(listed.len().saturating_sub(1))).copied()
    }

    /// Its default action, if it still has one: the panel closes first, so the keyboard is back
    /// on the desktop by the time the app asks for it.
    fn open(&mut self, id: u32) {
        if self.snap.listed().any(|e| e.notification.id == id && super::openable(e)) {
            panel::close(self);
            super::invoke(id, "default".into());
        }
    }
}

impl Panel for Center {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    fn opening(&mut self) {
        self.selected = 0;
        super::seen();
    }

    fn key(&mut self, key: &KeyEvent, _: &mut Tx) -> bool {
        let last = self.snap.listed().count().saturating_sub(1);
        let selected = self.selected.min(last);
        match key.key {
            Key::Up => self.selected = selected.saturating_sub(1),
            Key::Down => self.selected = (selected + 1).min(last),
            Key::Enter => {
                if let Some(id) = self.current().map(|e| e.notification.id) {
                    self.open(id);
                }
            }
            Key::Delete => {
                if let Some(id) = self.current().map(|e| e.notification.id) {
                    super::remove(id);
                }
            }
            _ => return false,
        }
        true
    }
}

pub fn center_view(s: &Center, _: &mut rune::Cx<Center>) -> El {
    panel::surface(&s.host, |blur| {
        let dnd = s.snap.dnd;
        let dnd_button = ui::button("dnd", if dnd { P.screen.alpha(0.18) } else { P.fill })
            .h(26.0)
            .radius(13.0)
            .px(10.0)
            .gap(6.0)
            .child(icon(if dnd { "moon" } else { "moon-outline" }, 14.0).color(if dnd { P.screen } else { P.text_dim }))
            .child(ui::small("DND", P.text_dim))
            .on_press(|_: &mut Center| super::toggle_dnd());
        let clear = ui::button("clear", P.fill).h(26.0).radius(13.0).px(10.0).child(ui::small("Clear", P.text_dim)).on_press(|_: &mut Center| super::clear());
        let header = ui::header("Notifications").child(dnd_button).child(clear);

        let listed: Vec<_> = s.snap.listed().collect();
        let selected = s.selected.min(listed.len().saturating_sub(1));
        let list = if listed.is_empty() {
            ui::empty(if dnd { "No notifications · Do not disturb is on" } else { "No notifications" })
        } else {
            col().key("history").w_full().max_h(560.0).scroll(rune::ScrollSpec::default()).gap(8.0).children(listed.into_iter().enumerate().map(|(i, e)| history_row(e, i == selected, i)))
        };
        let hints = row()
            .w_full()
            .justify_center()
            .gap(16.0)
            .py(6.0)
            .child(ui::key_hint(&["↵"], "Open"))
            .child(ui::key_hint(&["del"], "Remove"))
            .child(ui::key_hint(&["esc"], "Close"));
        ui::glass_card(blur).child(header).child(list).child(ui::footer_divider()).child(hints)
    })
}

/// A notification in the history; the selected one (hovered or picked with the arrows) is a step
/// lighter.
fn history_row(entry: &Entry, selected: bool, i: usize) -> El {
    let id = entry.notification.id;
    let critical = entry.notification.urgency == Urgency::Critical;
    let mut row_el = col()
        .key(format!("entry-{id}"))
        .hit()
        .w_full()
        .padding(12.0)
        .radius(16.0)
        .fill(if selected { P.fill_hover } else { P.fill })
        .motion(theme::QUICK)
        .on_hover_change(move |s: &mut Center, inside, _| {
            if inside {
                s.selected = i;
            }
        })
        .on_press(move |s: &mut Center| s.open(id))
        .child(card(entry, when(entry.time), 3));
    if critical {
        row_el = row_el.border(1.0, P.warn.alpha(0.5));
    }
    if super::openable(entry) {
        row_el = row_el.cursor(Cursor::Pointer);
    }
    if selected {
        row_el = row_el.child(close_button(format!("remove-{id}"), move |_: &mut Center| super::remove(id)));
    }
    row_el
}
