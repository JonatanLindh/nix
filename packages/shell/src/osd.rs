//! The on-screen display: a glass pill (icon, 5% steps, number) at the bottom of the focused
//! monitor for a moment after the volume, mute or brightness changes, whatever changed it (keys,
//! the bar's wheel, another app).
//!
//! Only changes of a value it has already seen count, so startup and switching the output device
//! stay quiet. It stays out of the way while the bar's panel with the matching slider (sound,
//! power) is open there, and takes no input at all. One overlay per monitor; the model decides
//! which one shows.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use rune::{
    DisplayTarget, El, ExclusiveZone, OverlayInput, OverlayOptions, OverlaySpec, ScreenEdge, Transition, WaylandLayer, el,
    row, text,
};

use crate::icons::icon;
use crate::panel::Kind as PanelKind;
use crate::services::audio::{self, DeviceId};
use crate::services::brightness;
use crate::theme::{self, P};

const WIDTH: f32 = 380.0;
const HEIGHT: f32 = 58.0;
const SEGMENTS: usize = 20;
/// Changes are ignored this long after startup or a device change: those jump the value too.
const SETTLE: Duration = Duration::from_millis(1500);
/// On screen this long after the last change.
const SHOWN: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Volume,
    Brightness,
}

/// What it shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    kind: Kind,
    percent: u32,
    muted: bool,
}

/// One monitor's pill.
#[derive(Default)]
pub struct Osd {
    reading: Option<Reading>,
    /// On its way out (`leave`): the pill is drawn without its blur, then goes.
    leaving: bool,
}

impl Osd {
    pub fn new() -> Self {
        Self::default()
    }
}

struct Model {
    armed: bool,
    /// Bumped by each settle and each show, so only the latest timer acts.
    settles: u64,
    shows: u64,
    /// The output as last seen: device, percent, muted.
    output: Option<(DeviceId, u32, bool)>,
    /// The backlight as last seen: device, percent.
    backlight: Option<(String, u32)>,
    shown: Option<Reading>,
    focused: Option<String>,
    /// The panel open on each monitor's bar.
    panels: BTreeMap<String, PanelKind>,
    has_backlight: bool,
    /// The monitor whose pill is showing.
    showing: Option<Option<String>>,
}

static MODEL: Mutex<Model> = Mutex::new(Model {
    armed: false,
    settles: 0,
    shows: 0,
    output: None,
    backlight: None,
    shown: None,
    focused: None,
    panels: BTreeMap::new(),
    has_backlight: false,
    showing: None,
});

/// Centred at the bottom, over everything, ignoring exclusive zones; never takes input.
pub fn spec(display: DisplayTarget) -> OverlaySpec<Osd> {
    OverlaySpec::new("shell:osd", (WIDTH, HEIGHT), view)
        .options(OverlayOptions { display, input: OverlayInput::None, ..Default::default() })
        .edge(ScreenEdge::Bottom)
        .margin(96.0)
        .wayland_layer(WaylandLayer::Overlay)
        .exclusive_zone(ExclusiveZone::Ignore)
}

/// Starts listening, after a moment for the services' first readings.
pub fn install() {
    settle();
}

/// Ignores changes for a moment.
fn settle() {
    let settle = {
        let mut m = MODEL.lock().unwrap();
        m.armed = false;
        m.settles += 1;
        m.settles
    };
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        let mut m = MODEL.lock().unwrap();
        if m.settles == settle {
            m.armed = true;
        }
    });
}

/// The sound server's state changed.
pub fn audio(state: Option<&audio::State>) {
    let now = state.and_then(|s| Some((s.output.as_ref()?.id, s.percent(), s.muted())));
    let before = std::mem::replace(&mut MODEL.lock().unwrap().output, now);
    match (before, now) {
        (Some((was, ..)), Some((id, ..))) if was != id => settle(),
        (Some(before), Some((_, percent, muted))) if before != now.unwrap() => show(Reading { kind: Kind::Volume, percent, muted }),
        (None, Some(_)) => settle(),
        _ => {}
    }
}

/// The backlight changed.
pub fn brightness(state: Option<&brightness::State>) {
    // Without its maximum the percentage means nothing.
    let now = state.filter(|s| s.max > 1).map(|s| (s.device.clone(), s.percent()));
    let before = {
        let mut m = MODEL.lock().unwrap();
        m.has_backlight = state.is_some();
        std::mem::replace(&mut m.backlight, now.clone())
    };
    match (before, now) {
        (Some((was, _)), Some((device, _))) if was != device => settle(),
        (Some(before), Some(now)) if before != now => show(Reading { kind: Kind::Brightness, percent: now.1, muted: false }),
        _ => {}
    }
}

/// Focus moved to `monitor`.
pub fn focused(monitor: Option<String>) {
    MODEL.lock().unwrap().focused = monitor;
    sync();
}

/// The panel open on `monitor`'s bar changed.
pub fn panel(monitor: Option<String>, open: Option<PanelKind>) {
    let Some(monitor) = monitor else { return };
    {
        let mut m = MODEL.lock().unwrap();
        match open {
            Some(kind) => m.panels.insert(monitor, kind),
            None => m.panels.remove(&monitor),
        };
        if m.shown.is_some_and(|r| m.covered(r.kind)) {
            m.shown = None;
        }
    }
    sync();
}

impl Model {
    /// The real slider is on screen already.
    fn covered(&self, kind: Kind) -> bool {
        let open = self.focused.as_ref().and_then(|f| self.panels.get(f));
        match kind {
            Kind::Volume => open == Some(&PanelKind::Sound),
            Kind::Brightness => open == Some(&PanelKind::Power) && self.has_backlight,
        }
    }
}

fn show(reading: Reading) {
    let show = {
        let mut m = MODEL.lock().unwrap();
        if !m.armed || m.covered(reading.kind) {
            return;
        }
        m.shown = Some(reading);
        m.shows += 1;
        m.shows
    };
    sync();
    std::thread::spawn(move || {
        std::thread::sleep(SHOWN);
        {
            let mut m = MODEL.lock().unwrap();
            if m.shows != show {
                return;
            }
            m.shown = None;
        }
        sync();
    });
}

/// The pill on the focused monitor while something is shown; its reading in every overlay.
fn sync() {
    let overlays = crate::screens::with(|screens| screens.iter().map(|s| (s.name(), s.osd.clone())).collect::<Vec<_>>());
    let (want, reading, changed) = {
        let mut m = MODEL.lock().unwrap();
        let want = m.shown.map(|_| m.focused.clone().or_else(|| overlays.first().and_then(|(n, _)| n.clone())));
        let changed = m.showing != want;
        m.showing = want.clone();
        (want, m.shown, changed)
    };
    for (monitor, overlay) in &overlays {
        let here = want.as_ref() == Some(monitor);
        // Kept while leaving, so the pill fades out as it was.
        overlay.update(move |o, tx| {
            if here {
                o.leaving = false;
            } else if changed {
                o.leaving = true;
            }
            if let Some(reading) = reading.filter(|_| here) {
                // The meter springs between steps; showing it springs nothing.
                if o.reading.is_none() {
                    tx.instant();
                }
                o.reading = Some(reading);
            }
        });
        if changed {
            if here {
                overlay.show();
            } else {
                crate::leave::leave(overlay.clone(), |o| o.leaving, |o| o.reading = None, |_| {});
            }
        }
    }
}

/// How many of the meter's segments are lit for `percent`.
fn lit(percent: u32) -> usize {
    let value = (percent.min(100) as f32 / 100.0).clamp(0.0, 1.0);
    (0..SEGMENTS).filter(|i| (i + 1) as f32 / SEGMENTS as f32 <= value + 0.0001).count()
}

fn view(s: &Osd, _: &mut rune::Cx<Osd>) -> El {
    let blur = !s.leaving;
    let Some(reading) = s.reading else { return el() };
    let ink = if reading.muted { P.text_dim } else { P.text };
    let name = match reading.kind {
        _ if reading.muted => "volume-mute",
        Kind::Volume => "volume",
        Kind::Brightness => "sun",
    };
    let on = lit(reading.percent);
    // 20 segments in 5% steps; muted dims the lit ones.
    let meter = row().grow(1.0).gap(3.0).children((0..SEGMENTS).map(|i| {
        let radius = if i == 0 || i == SEGMENTS - 1 { 7.0 } else { 3.0 };
        let color = match (i < on, reading.muted) {
            (true, false) => P.white,
            (true, true) => P.white.alpha(0.32),
            (false, _) => P.track,
        };
        el().key(format!("seg-{i}")).grow(1.0).h(18.0).radius(radius).fill(color).motion(theme::QUICK)
    }));
    let number = row()
        .w(48.0)
        .justify_end()
        .child(text(if reading.muted { "Muted".to_string() } else { reading.percent.to_string() }).font(theme::BODY).color(ink));
    let pill = row()
        .key("pill")
        .w_full()
        .h_full()
        .center_y()
        .gap(14.0)
        .pl(18.0)
        .pr(20.0)
        .radius(HEIGHT / 2.0)
        .fill(P.glass)
        .border(1.0, P.glass_border)
        .transition(Transition::offset(0.0, 12.0).combined(Transition::opacity()))
        .child(icon(name, 20.0).color(ink))
        .child(meter)
        .child(number);
    if blur { pill.system_material(rune::SystemMaterial::Glass) } else { pill }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lights_segments() {
        assert_eq!(lit(0), 0);
        assert_eq!(lit(4), 0);
        assert_eq!(lit(5), 1);
        assert_eq!(lit(52), 10);
        assert_eq!(lit(100), 20);
        assert_eq!(lit(150), 20);
    }
}
