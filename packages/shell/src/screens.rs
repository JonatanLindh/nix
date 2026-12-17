//! One [`Screen`] per connected display: its bar, the panels that hang from the bar, and its
//! OSD, notification popups and session-menu part.
//!
//! The screens follow the displays (`App::on_displays`): a display plugged in gets its overlays,
//! one unplugged has them closed, and one whose size or scale changed gets them made anew (a
//! panel's height is the screen's). Services don't keep lists of overlays: they push through
//! [`set`], which reaches every screen there is and is remembered, so a screen made later starts
//! from what each service said last.

use std::any::{Any, TypeId};
use std::sync::{Mutex, OnceLock};

use rune::{AppHandle, Display, DisplayEvent, DisplayTarget, ExclusiveZone, LiveText, OverlayHandle, OverlayInput, OverlayOptions, OverlaySpec, Tx, WaylandLayer, WindowBackdrop};

use crate::bar::{self, Bar, Panels};
use crate::bluetooth::{self, BluetoothPanel};
use crate::browser::{self, Bubble};
use crate::agents::{self, AgentsPanel};
use crate::calendar::{self, Calendar};
use crate::hosts::{self, HostPanel};
use crate::network::{self, NetworkPanel};
use crate::notifications::view::{self as notes, Center, Popups};
use crate::osd::{self, Osd};
use crate::panel::{self, Side};
use crate::picker::{self, PickerPanel};
use crate::power::{self, PowerPanel};
use crate::services::agenda::Refresh;
use crate::session::{self, Session};
use crate::sound::{self, Sound};
use crate::tailscale::{self, TailscalePanel};
use crate::theme;
use crate::tray_menu::{self, TrayMenu};

/// A display's overlays.
#[derive(Clone)]
pub struct Screen {
    pub display: Display,
    pub target: DisplayTarget,
    pub bar: OverlayHandle<Bar>,
    pub panels: Panels,
    pub osd: OverlayHandle<Osd>,
    pub popups: OverlayHandle<Popups>,
    /// Claude's browser's bubble (`crate::browser`).
    pub bubble: OverlayHandle<Bubble>,
    pub session: OverlayHandle<Session>,
    pub clock: LiveText,
}

impl Screen {
    pub fn name(&self) -> Option<String> {
        self.display.name.clone()
    }

    fn close(&self) {
        let p = &self.panels;
        p.calendar.close();
        p.sound.close();
        p.network.close();
        p.bluetooth.close();
        p.power.close();
        p.notifications.close();
        p.tray.close();
        p.tailscale.close();
        p.picker.close();
        p.host.close();
        p.agents.close();
        self.bar.close();
        self.osd.close();
        self.popups.close();
        self.bubble.close();
        self.session.close();
    }
}

/// What making a screen needs.
struct Maker {
    app: AppHandle<()>,
    refresh: Refresh,
}

static MAKER: OnceLock<Maker> = OnceLock::new();
static SCREENS: Mutex<Vec<Screen>> = Mutex::new(Vec::new());
/// The last push of each topic, replayed onto screens made later.
static LATEST: Mutex<Vec<Latest>> = Mutex::new(Vec::new());

struct Latest {
    overlay: TypeId,
    topic: &'static str,
    /// A `Box<Replay<T>>` for the overlay's state `T`.
    replay: Box<dyn Any + Send>,
}

type Replay<T> = Box<dyn Fn(&OverlayHandle<T>) + Send>;

/// Makes the first screens. `refresh` asks the calendar feeds to be read again.
pub fn start(app: AppHandle<()>, refresh: Refresh, displays: &[Display]) {
    if MAKER.set(Maker { app, refresh }).is_err() {
        return;
    }
    for display in displays {
        open(display);
    }
}

/// The app, to open overlays of its own at runtime (the screenshot tool's).
pub fn app() -> Option<AppHandle<()>> {
    MAKER.get().map(|m| m.app.clone())
}

/// `App::on_displays`: the connected displays changed.
pub fn displays_changed(event: &DisplayEvent, _: &[Display]) {
    match event {
        DisplayEvent::Added(display) => {
            open(display);
            if let Some(target) = display.id.clone().map(DisplayTarget::Id) {
                crate::lock::display_added(display, target);
            }
        }
        DisplayEvent::Removed(display) => {
            crate::lock::display_removed(display);
            close(display);
        }
        DisplayEvent::Changed(display) => {
            // Unknown: a display that was added without its details (see `open`).
            let Some(old) = with(|screens| screens.iter().find(|s| same(&s.display, display)).map(|s| s.display.clone())) else {
                return open(display);
            };
            if old.size != display.size || old.scale != display.scale || old.name != display.name {
                close(&old);
                open(display);
            } else {
                // Moved, or became primary: the overlays don't care.
                let mut screens = SCREENS.lock().unwrap();
                if let Some(screen) = screens.iter_mut().find(|s| same(&s.display, display)) {
                    screen.display = display.clone();
                }
            }
        }
    }
}

/// The same output: the same native id (a `DisplayId` also carries the monitor's details at
/// the time, so two reads of one output needn't compare equal).
fn same(a: &Display, b: &Display) -> bool {
    match (a.native_id(), b.native_id()) {
        (Some(x), Some(y)) => x == y,
        _ => a.id == b.id,
    }
}

/// Runs `f` over the screens as they are now, in display order.
pub fn with<R>(f: impl FnOnce(&[Screen]) -> R) -> R {
    f(&SCREENS.lock().unwrap())
}

/// One overlay of every screen.
pub fn each<T>(pick: impl Fn(&Screen) -> &OverlayHandle<T>) -> Vec<OverlayHandle<T>> {
    with(|screens| screens.iter().map(|s| pick(s).clone()).collect())
}

/// The screen on the monitor named `monitor`, or the first one if there's no such monitor
/// (Hyprland not heard from yet).
pub fn on(monitor: Option<&str>) -> Option<Screen> {
    with(|screens| screens.iter().find(|s| monitor.is_some() && s.display.name.as_deref() == monitor).or(screens.first()).cloned())
}

/// Applies `f` to the overlay `pick` names on every screen, without animation (data that merely
/// refreshed), and keeps it as `topic`'s latest for screens made later.
pub fn set<T: 'static>(topic: &'static str, pick: fn(&Screen) -> &OverlayHandle<T>, f: impl Fn(&mut T) + Clone + Send + 'static) {
    push(topic, pick, move |s, tx| {
        f(s);
        tx.instant();
    });
}

/// Like [`set`], but the change animates on the screens there are now (something the user did
/// or should notice). Screens made later take it as they appear.
pub fn set_animated<T: 'static>(topic: &'static str, pick: fn(&Screen) -> &OverlayHandle<T>, f: impl Fn(&mut T) + Clone + Send + 'static) {
    push(topic, pick, move |s, _| f(s));
}

fn push<T: 'static>(topic: &'static str, pick: fn(&Screen) -> &OverlayHandle<T>, f: impl Fn(&mut T, &mut Tx) + Clone + Send + 'static) {
    // Kept before it's sent, so a screen made in between can't miss it.
    let replay: Replay<T> = {
        let f = f.clone();
        Box::new(move |handle: &OverlayHandle<T>| {
            let f = f.clone();
            handle.update(move |s, tx| {
                f(s, tx);
                tx.instant();
            });
        })
    };
    {
        let mut latest = LATEST.lock().unwrap();
        let overlay = TypeId::of::<T>();
        match latest.iter_mut().find(|l| l.overlay == overlay && l.topic == topic) {
            Some(l) => l.replay = Box::new(replay),
            None => latest.push(Latest { overlay, topic, replay: Box::new(replay) }),
        }
    }
    crate::services::each(&each(pick), f);
}

/// Replays every topic's latest push for `T` onto `handle`.
fn catch_up<T: 'static>(handle: &OverlayHandle<T>) {
    let latest = LATEST.lock().unwrap();
    for l in latest.iter().filter(|l| l.overlay == TypeId::of::<T>()) {
        if let Some(replay) = l.replay.downcast_ref::<Replay<T>>() {
            replay(handle);
        }
    }
}

/// Makes `display`'s overlays, caught up with the services, and shows its bar.
fn open(display: &Display) {
    let Some(maker) = MAKER.get() else { return };
    // A Wayland output is reported added before the compositor has described it (no name, no
    // size); the `Changed` that follows opens it.
    if display.size.0 == 0 || display.size.1 == 0 {
        return;
    }
    if with(|screens| screens.iter().any(|s| same(&s.display, display))) {
        return;
    }
    let app = &maker.app;
    let target = display.id.clone().map_or(DisplayTarget::Primary, DisplayTarget::Id);
    // Panels get the height under the bar, whatever their card needs (see `panel::spec`).
    let height = (display.size.1 as f64 / display.scale) as f32 - theme::BAR_HEIGHT;
    let refresh = maker.refresh.clone();
    let side = |key, side, width| PanelAt { app, key, side, width, height, target: &target };
    let panels = Panels {
        calendar: side("shell:calendar", Side::Center, calendar::WIDTH).open(calendar::view, move || Calendar::new(refresh)),
        sound: side("shell:sound", Side::Right, theme::PANEL_WIDTH).open(sound::view, Sound::new),
        network: side("shell:network", Side::Right, theme::PANEL_WIDTH).open(network::view, NetworkPanel::new),
        bluetooth: side("shell:bluetooth", Side::Right, theme::PANEL_WIDTH).open(bluetooth::view, BluetoothPanel::new),
        power: side("shell:power", Side::Right, theme::PANEL_WIDTH).open(power::view, PowerPanel::new),
        tailscale: side("shell:tailscale", Side::Right, theme::PANEL_WIDTH).open(tailscale::view, TailscalePanel::new),
        picker: side("shell:picker", Side::Left, picker::WIDTH).open(picker::view, PickerPanel::new),
        host: side("shell:host", Side::Left, hosts::WIDTH).open(hosts::view, HostPanel::new),
        agents: side("shell:agents", Side::Left, agents::WIDTH).open(agents::view, AgentsPanel::new),
        tray: side("shell:tray", Side::Left, tray_menu::WIDTH).open(tray_menu::view, TrayMenu::new),
        notifications: side("shell:history", Side::Right, theme::PANEL_WIDTH).open(notes::center_view, Center::new),
    };

    let clock = LiveText::new(bar::time(&chrono::Local::now()));
    let bar = {
        let (target, name, clock, panels) = (target.clone(), display.name.clone(), clock.clone(), panels.clone());
        app.overlay(move || {
            // The width is the compositor's (`span_edge`); 0.0 is a placeholder.
            let spec = OverlaySpec::new("shell", (0.0, theme::BAR_HEIGHT), bar::view)
                .options(OverlayOptions { display: target, input: OverlayInput::All, ..Default::default() })
                .wayland_layer(WaylandLayer::Top)
                .exclusive_zone(ExclusiveZone::Reserve(theme::BAR_HEIGHT as u32))
                .span_edge(true)
                .window_backdrop(WindowBackdrop::Blur)
                .on_key(bar::on_key);
            (spec, Bar::new(name, clock, panels))
        })
    };

    // Each panel knows itself (to show and hide) and the bar it hangs from.
    panel::hang(&panels.calendar, &bar);
    panel::hang(&panels.sound, &bar);
    panel::hang(&panels.network, &bar);
    panel::hang(&panels.bluetooth, &bar);
    panel::hang(&panels.power, &bar);
    panel::hang(&panels.notifications, &bar);
    panel::hang(&panels.tray, &bar);
    panel::hang(&panels.tailscale, &bar);
    panel::hang(&panels.picker, &bar);
    panel::hang(&panels.host, &bar);
    panel::hang(&panels.agents, &bar);

    let osd = {
        let target = target.clone();
        app.overlay(move || (osd::spec(target), Osd::new()))
    };
    let popups = {
        let target = target.clone();
        app.overlay(move || (notes::popups_spec(target), Popups::new()))
    };
    let bubble = {
        let target = target.clone();
        app.overlay(move || (browser::spec(target), Bubble::new()))
    };
    let session = {
        let (target, name) = (target.clone(), display.name.clone());
        app.overlay(move || (session::spec(target), Session::new(name)))
    };
    session::hang(&session);

    let screen = Screen { display: display.clone(), target, bar, panels, osd, popups, bubble, session, clock };
    {
        // Caught up under the lock, so no push lands between the replay and the screen joining.
        let mut screens = SCREENS.lock().unwrap();
        let p = &screen.panels;
        catch_up(&screen.bar);
        catch_up(&p.calendar);
        catch_up(&p.sound);
        catch_up(&p.network);
        catch_up(&p.bluetooth);
        catch_up(&p.power);
        catch_up(&p.notifications);
        catch_up(&p.tray);
        catch_up(&p.tailscale);
        catch_up(&p.picker);
        catch_up(&p.host);
        catch_up(&p.agents);
        catch_up(&screen.osd);
        catch_up(&screen.popups);
        catch_up(&screen.bubble);
        catch_up(&screen.session);
        screens.push(screen.clone());
    }
    eprintln!("screens: opened {}", display.name.as_deref().unwrap_or("a display"));
    screen.bar.show();
}

/// Where a panel goes on the screen being made.
struct PanelAt<'a> {
    app: &'a AppHandle<()>,
    key: &'static str,
    side: Side,
    width: f32,
    height: f32,
    target: &'a DisplayTarget,
}

impl PanelAt<'_> {
    fn open<T: panel::Panel + Send>(self, view: fn(&T, &mut rune::Cx<T>) -> rune::El, init: impl FnOnce() -> T + Send + 'static) -> OverlayHandle<T> {
        let Self { key, side, width, height, .. } = self;
        let target = self.target.clone();
        self.app.overlay(move || (panel::spec(key, side, width, height, target, view), init()))
    }
}

/// Closes `display`'s overlays.
fn close(display: &Display) {
    let gone = {
        let mut screens = SCREENS.lock().unwrap();
        let Some(i) = screens.iter().position(|s| same(&s.display, display)) else { return };
        screens.remove(i)
    };
    gone.close();
    eprintln!("screens: closed {}", display.name.as_deref().unwrap_or("a display"));
    // Its open panel no longer covers anything.
    osd::panel(gone.name(), None);
    notes::covered(gone.name(), false);
}
