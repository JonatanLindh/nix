//! The session menu (the bar's power button, `shell msg session`): the screen dims and blurs and
//! a glass card shows two rows of three tiles, each with its key. Press the key, or move with the
//! arrows (or the mouse) and press Enter. No confirmation, by request.
//!
//! One full-screen overlay per monitor on the `Overlay` layer: the card on the one it was opened
//! from, the dimmed backdrop on the others, so a click anywhere outside the card closes it. The
//! lit tile glides between tiles as the selection moves.

use std::sync::atomic::{AtomicBool, Ordering};

use logind_zbus::manager::{IsSupported, ManagerProxy};
use rune::{
    Cursor, DisplayTarget, El, Key, KeyEvent, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions, OverlayPlacement,
    OverlaySpec, Transition, Tx, WaylandLayer, WindowBackdrop, col, el, row, text,
};

use crate::bar::Bar;
use crate::icons::icon;
use crate::theme::{self, P};
use crate::ui;

struct Action {
    label: &'static str,
    icon: &'static str,
    key: &'static str,
    command: &'static [&'static str],
}

const ACTIONS: [Action; 6] = [
    Action { label: "Lock", icon: "lock", key: "l", command: &["loginctl", "lock-session"] },
    Action { label: "Hibernate", icon: "hibernate", key: "h", command: &["systemctl", "hibernate"] },
    // Ends the uwsm-managed session so the display manager's session process exits normally and
    // the greeter comes back. `loginctl terminate-user` also killed SDDM's helper; SDDM took that
    // as a crash and left a bare console.
    Action { label: "Log out", icon: "logout", key: "e", command: &["uwsm", "stop"] },
    Action { label: "Shut down", icon: "power", key: "s", command: &["systemctl", "poweroff"] },
    Action { label: "Suspend", icon: "moon-outline", key: "u", command: &["systemctl", "suspend"] },
    Action { label: "Reboot", icon: "reboot", key: "r", command: &["systemctl", "reboot"] },
];
const HIBERNATE: usize = 1;
const COLUMNS: usize = 3;
const CARD: f32 = 560.0;
const PADDING: f32 = 18.0;
const GAP: f32 = 10.0;
const TILE: f32 = (CARD - 2.0 * PADDING - (COLUMNS as f32 - 1.0) * GAP) / COLUMNS as f32;

/// One monitor's part of the menu.
pub struct Session {
    monitor: Option<String>,
    me: Option<OverlayHandle<Session>>,
    open: bool,
    /// This monitor has the card (the rest only dim).
    card: bool,
    selected: usize,
    can_hibernate: bool,
}

/// The menu is open (every monitor's part opens and closes together).
static OPEN: AtomicBool = AtomicBool::new(false);

/// The overlay for `monitor`'s part of the menu.
pub fn spec(display: DisplayTarget) -> OverlaySpec<Session> {
    OverlaySpec::new("shell:session", (1.0, 1.0), view)
        .options(OverlayOptions {
            display,
            placement: Some(OverlayPlacement::FullScreen),
            keys: KeyPolicy::Exclusive,
            input: OverlayInput::All,
            ..Default::default()
        })
        .wayland_layer(WaylandLayer::Overlay)
        .window_backdrop(WindowBackdrop::Blur)
        .animate_reveal()
        .on_key(on_key)
}

impl Session {
    pub fn new(monitor: Option<String>) -> Self {
        Self { monitor, me: None, open: false, card: false, selected: 0, can_hibernate: false }
    }

    fn usable(&self, i: usize) -> bool {
        i != HIBERNATE || self.can_hibernate
    }

    fn run(&mut self, i: usize) {
        if !self.usable(i) {
            return;
        }
        close();
        ui::launch(ACTIONS[i].command);
    }
}

/// Ties a monitor's part to itself, to show and hide.
pub fn hang(menu: &OverlayHandle<Session>) {
    let me = menu.clone();
    menu.update(move |s, _| s.me = Some(me));
}

fn menus() -> Vec<OverlayHandle<Session>> {
    crate::screens::each(|s| &s.session)
}

/// Opens the menu with its card on `monitor` (the first monitor if `None`), or closes it.
pub fn toggle(monitor: Option<String>) {
    if OPEN.load(Ordering::Relaxed) { close() } else { open(monitor) }
}

fn open(monitor: Option<String>) {
    OPEN.store(true, Ordering::Relaxed);
    for menu in &menus() {
        let monitor = monitor.clone();
        menu.update(move |s, tx| {
            s.open = true;
            s.card = monitor.is_none() || s.monitor == monitor;
            s.selected = 0;
            tx.instant();
            let Some(me) = &s.me else { return };
            me.show();
            if s.card {
                me.request_keys();
            }
        });
    }
    tell_bars(true);
    // Asked each time: it can change (swap appearing, a kernel update).
    crate::runtime::detach(async {
        let yes = can_hibernate().await;
        crate::services::refresh(&menus(), move |s: &mut Session| s.can_hibernate = yes);
    });
}

pub fn close() {
    OPEN.store(false, Ordering::Relaxed);
    for menu in &menus() {
        menu.update(|s, _| {
            s.open = false;
            if let Some(me) = &s.me {
                me.hide();
            }
        });
    }
    tell_bars(false);
}

fn tell_bars(open: bool) {
    crate::services::each(&crate::screens::each(|s| &s.bar), move |b: &mut Bar, _| b.session_open = open);
}

fn on_key(s: &mut Session, key: &KeyEvent, _: &mut Tx) -> bool {
    let n = ACTIONS.len();
    match &key.key {
        Key::Escape => close(),
        Key::Enter => s.run(s.selected),
        Key::Left => s.selected = (s.selected + n - 1) % n,
        Key::Right => s.selected = (s.selected + 1) % n,
        Key::Up | Key::Down => s.selected = (s.selected + COLUMNS) % n,
        Key::Text(t) => match ACTIONS.iter().position(|a| a.key.eq_ignore_ascii_case(t)) {
            Some(i) => s.run(i),
            None => return false,
        },
        _ => return false,
    }
    // Hibernate is skipped while it can't be used.
    if !s.usable(s.selected) {
        s.selected = (s.selected + 1) % n;
    }
    true
}

fn view(s: &Session, _: &mut rune::Cx<Session>) -> El {
    // The dimmed screen; a press on it closes the menu.
    let backdrop = col()
        .key("backdrop")
        .hit()
        .w_full()
        .h_full()
        .center()
        .fill(P.backdrop)
        .on_press(|_: &mut Session| close());
    if !s.card {
        return backdrop;
    }
    let tiles = row().key("tiles").w(CARD - 2.0 * PADDING).flex_wrap().gap(GAP).children(ACTIONS.iter().enumerate().map(|(i, a)| tile(s, i, a)));
    let hints = row()
        .center_y()
        .gap(16.0)
        .child(ui::small("Press a letter", P.text_dim))
        .child(ui::key_hint(&["←", "→", "↵"], "Pick"))
        .child(ui::key_hint(&["esc"], "Close"));
    // Presses between the tiles stay on the card instead of closing.
    let card = col()
        .key("card")
        .hit()
        .w(CARD)
        .padding(PADDING)
        .gap(14.0)
        .items_center()
        .radius(28.0)
        .fill(P.glass)
        .border(1.0, P.glass_border)
        .shadow(10.0, 28.0, P.shadow)
        .system_material(rune::SystemMaterial::Glass)
        .on_press(|_: &mut Session| {})
        .transition(Transition::scale(0.96).combined(Transition::opacity()))
        .child(tiles)
        .child(hints);
    backdrop.child(card)
}

fn tile(s: &Session, i: usize, action: &Action) -> El {
    let usable = s.usable(i);
    let current = i == s.selected && usable;
    let ink = if current {
        P.ink
    } else if usable {
        P.text
    } else {
        P.text_faint
    };
    let cap = if current { P.ink.alpha(0.1) } else { P.white.alpha(0.1) };
    // The white selection is one element that glides from tile to tile.
    let lit = current.then(|| {
        el().key("lit")
            .matched("session-lit")
            .matched_in_place()
            .matched_motion(theme::GLIDE)
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .radius(18.0)
            .fill(P.white)
    });
    let mut tile = el()
        .key(format!("tile-{i}"))
        .hit()
        .size(TILE, 128.0)
        .radius(18.0)
        .fill(P.fill)
        .children(lit)
        .child(
            col()
                .key(format!("tile-{i}-content"))
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .center()
                .gap(12.0)
                .child(icon(action.icon, 26.0).color(ink))
                .child(text(action.label).font(rune::TextStyle::new(14.0, 500.0).family(rune::Family::Named("Geist"))).color(ink)),
        )
        .child(el().absolute(TILE - 10.0 - 22.0, 10.0).child(ui::key_cap(action.key, ink, cap)));
    if usable {
        tile = tile
            .cursor(Cursor::Pointer)
            // Hovering selects the tile, which is the highlight.
            .on_hover_change(move |s: &mut Session, inside, _| {
                if inside {
                    s.selected = i;
                }
            })
            .on_press(move |s: &mut Session| s.run(i));
    }
    tile
}

async fn can_hibernate() -> bool {
    let result = async {
        let connection = zbus::Connection::system().await?;
        ManagerProxy::new(&connection).await?.can_hibernate().await
    };
    matches!(result.await, Ok(IsSupported::Yes))
}
