//! The capture overlay on one monitor (ScreenshotOverlay.qml), GNOME-style: a frozen frame of the
//! screen, dimmed outside what will be captured, and a toolbar (selection / screen / window,
//! photo / video, pointer, the capture button). What all monitors share lives in the module
//! above.
//!
//! Keys: esc closes, enter/space captures, s/c/w pick the mode, v toggles video, p the pointer.

use rune::{
    Color, Cursor, DisplayTarget, El, ExclusiveZone, Key, KeyEvent, KeyPolicy, OverlayHandle, OverlayInput, OverlayOptions,
    OverlayPlacement, OverlaySpec, Phase, PointerPress, Tx, WaylandLayer, col, el, row, text,
};

use super::geometry::{self, Drag, Rect};
use super::{Mode, Settings, Target};
use crate::icons::icon;
use crate::services::screenshot::{Monitor, Still};
use crate::theme::{self, P};

/// The dark glass of the toolbar and labels: more solid than panels, as there's no live blur
/// over the frozen frame.
fn toolbar_fill() -> Color {
    theme::srgb(0x0e1a1e, 0.88)
}
fn label_fill() -> Color {
    theme::srgb(0x0e1a1e, 0.85)
}
fn dim() -> Color {
    theme::srgb(0x000000, 0.45)
}

const MODES: [(Mode, &str, &str); 3] = [(Mode::Selection, "select", "Selection"), (Mode::Screen, "monitor", "Screen"), (Mode::Window, "windows", "Window")];

/// A whole monitor, over everything, ignoring the bar's space. Not "shell:…": the blur rule
/// would blur the whole screen behind an opaque frame. The focused monitor's takes the keyboard.
pub(super) fn spec(display: DisplayTarget, focused: bool) -> OverlaySpec<Overlay> {
    OverlaySpec::new("shell-screenshot", (1.0, 1.0), view)
        .options(OverlayOptions {
            display,
            placement: Some(OverlayPlacement::FullScreen),
            keys: if focused { KeyPolicy::Exclusive } else { KeyPolicy::None },
            input: OverlayInput::All,
            ..Default::default()
        })
        .wayland_layer(WaylandLayer::Overlay)
        .exclusive_zone(ExclusiveZone::Ignore)
        .on_key(on_key)
}

/// A press on the frame, and what it's doing to the selection.
#[derive(Clone, Copy)]
struct Press {
    start: (f32, f32),
    /// `None` outside selection mode.
    drag: Option<(Drag, Rect)>,
}

pub struct Overlay {
    pub me: Option<OverlayHandle<Overlay>>,
    pub monitor: Monitor,
    still: Still,
    /// The windows on show, in this monitor's coordinates.
    windows: Vec<Rect>,
    pub settings: Settings,
    /// The pointer was last on this monitor (only it highlights a window).
    pub here: bool,
    /// The selection, in this monitor's logical coordinates.
    sel: Option<Rect>,
    /// The window under the pointer (window mode).
    hovered: Option<Rect>,
    press: Option<Press>,
}

impl Overlay {
    pub(super) fn new(monitor: Monitor, still: Still, windows: Vec<Rect>, settings: Settings, sel: Option<Rect>) -> Self {
        let windows = windows.iter().map(|w| w.offset(-monitor.x, -monitor.y)).collect();
        Self { me: None, monitor, still, windows, settings, here: false, sel, hovered: None, press: None }
    }

    fn size(&self) -> (f32, f32) {
        (self.monitor.w, self.monitor.h)
    }

    /// What a capture would take right now, local coordinates.
    fn target(&self) -> Option<Rect> {
        match self.settings.mode {
            Mode::Screen => Some(Rect::new(0.0, 0.0, self.monitor.w, self.monitor.h)),
            Mode::Window if self.here => self.hovered,
            Mode::Window => None,
            Mode::Selection => self.sel,
        }
    }

    fn capture(&mut self) {
        let Some(target) = self.target() else { return };
        let Settings { mode, video, pointer } = self.settings;
        if mode == Mode::Selection {
            super::remember(&self.monitor.name, self.sel);
        }
        if !video {
            // Cut from the still taken as the overlay opened rather than grabbed again once
            // we're gone, so menus and hovers that close when the overlay takes focus still make
            // it in. The still's own scale: fractional scales make it 1.5 and the like.
            let scale = self.still.width as f32 / self.monitor.w.max(1.0);
            let height = (self.monitor.h * scale).round() as u32;
            let crop = geometry::crop(target, scale, (self.still.width, height));
            let path = if pointer { self.still.pointer_path.clone() } else { self.still.plain_path.clone() };
            super::save_frozen(path, crop);
            return;
        }
        super::record(match mode {
            Mode::Screen => Target::Output(self.monitor.name.clone()),
            _ => Target::Area(target.offset(self.monitor.x, self.monitor.y)),
        });
    }

    fn pointer_moved(&mut self, x: f32, y: f32) {
        if !self.here {
            self.here = true;
            super::pointer_on(&self.monitor.name);
        }
        if self.settings.mode == Mode::Window {
            self.hovered = geometry::window_at(&self.windows, x, y);
        }
    }

    fn dragged(&mut self, d: &rune::Drag) {
        let (x, y) = (d.x, d.y);
        match d.phase {
            Phase::Down => {
                let drag = (self.settings.mode == Mode::Selection).then(|| match geometry::handle_at(self.sel, x, y) {
                    Some(drag) => (drag, self.sel.unwrap_or_default()),
                    None => (Drag::New, Rect::new(x, y, 0.0, 0.0)),
                });
                self.press = Some(Press { start: (x, y), drag });
            }
            Phase::Move => {
                self.pointer_moved(x, y);
                if let Some(Press { start, drag: Some((drag, from)) }) = self.press {
                    self.sel = Some(geometry::dragged(drag, start, from, (x, y), self.size()));
                }
            }
            Phase::Up => {
                if self.press.take().is_none() {
                    return;
                }
                match self.settings.mode {
                    Mode::Selection => self.sel = geometry::settled(self.sel),
                    // Screen and window modes capture on click.
                    Mode::Window => {
                        self.hovered = geometry::window_at(&self.windows, x, y);
                        // A click with no move before it still counts as the pointer being here.
                        self.here = true;
                        super::pointer_on(&self.monitor.name);
                        self.capture();
                    }
                    Mode::Screen => self.capture(),
                }
            }
        }
    }
}

pub(crate) fn on_key(o: &mut Overlay, key: &KeyEvent, _: &mut Tx) -> bool {
    match &key.key {
        Key::Escape => super::close(),
        Key::Enter => o.capture(),
        Key::Text(t) => match t.to_lowercase().as_str() {
            " " => o.capture(),
            "s" => change(o, |s| s.mode = Mode::Selection),
            "c" => change(o, |s| s.mode = Mode::Screen),
            "w" => change(o, |s| s.mode = Mode::Window),
            "v" => change(o, |s| s.video = !s.video),
            "p" => change(o, |s| s.pointer = !s.pointer),
            _ => return false,
        },
        _ => return false,
    }
    true
}

/// Changes the toolbar's choices here at once, and on the other monitors' overlays.
fn change(o: &mut Overlay, f: impl Fn(&mut Settings)) {
    f(&mut o.settings);
    let settings = o.settings;
    super::set(|s| *s = settings);
}

/// An absolutely placed box over `r`.
fn at(r: Rect) -> El {
    el().absolute(r.x, r.y).size(r.w.max(0.0), r.h.max(0.0))
}

pub fn view(o: &Overlay, _: &mut rune::Cx<Overlay>) -> El {
    let (width, height) = o.size();
    let target = o.target();
    let Settings { mode, video, pointer } = o.settings;
    let frame = if pointer { &o.still.pointer } else { &o.still.plain };

    let mut root = el()
        .key("overlay")
        .hit()
        .w_full()
        .h_full()
        .clip_rounded(0.0)
        .cursor(if mode == Mode::Selection { Cursor::Crosshair } else { Cursor::Pointer })
        .on_drag(|o: &mut Overlay, d: &mut rune::Drag, tx: &mut Tx| {
            o.dragged(d);
            tx.instant();
        })
        .on_pointer_move(|o: &mut Overlay, p: PointerPress| o.pointer_moved(p.x, p.y))
        .child(el().absolute(0.0, 0.0).size(width, height).pixels(frame));

    // Dim everything outside the target (all of it when there's none yet).
    let cut = target.unwrap_or_default();
    for band in geometry::dim_bands(cut, width, height) {
        root = root.child(at(band).fill(dim()));
    }

    // Outline of the target (not for the whole screen).
    if target.is_some() && mode != Mode::Screen {
        root = root.child(at(Rect::new(cut.x - 1.0, cut.y - 1.0, cut.w + 2.0, cut.h + 2.0)).border(2.0, Color::WHITE));
    }

    if mode == Mode::Selection
        && let Some(sel) = o.sel
    {
        // Size of the selection, under it, while it isn't being dragged.
        if o.press.is_none() {
            root = root.child(
                row()
                    .absolute(sel.x, geometry::label_top(sel, 24.0, height))
                    .h(24.0)
                    .px(8.0)
                    .center_y()
                    .radius(12.0)
                    .fill(label_fill())
                    .child(text(geometry::size_label(sel)).font(theme::MONO).color(P.text)),
            );
        }
        // Corner handles.
        for (fx, fy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let (hx, hy) = (sel.x + sel.w * fx, sel.y + sel.h * fy);
            root = root.child(at(Rect::new(hx - 8.0, hy - 8.0, 16.0, 16.0)).radius(8.0).fill(Color::WHITE).border(1.0, theme::srgb(0x000000, 0.25)));
        }
    }

    // The controls are on the focused monitor only.
    if o.monitor.focused {
        root = root.child(close_button()).child(toolbar(mode, video, pointer, target.is_some()));
    }
    root
}

/// A lit (white) toolbar button: hovering and pressing it keep it light, so its dark icon stays
/// readable.
fn lit(button: El) -> El {
    button.fill(P.white).hover_fill(P.white.alpha(0.88)).press_fill(P.white.alpha(0.76))
}

/// A round or rounded button on the toolbar, resting at `fill`.
fn tool_button(key: &str, w: f32, h: f32, fill: Color) -> El {
    row()
        .key(key)
        .hit()
        .size(w, h)
        .radius(h.min(w) / 2.0)
        .center()
        .fill(fill)
        .hover_fill(P.fill_hover)
        .press_fill(P.fill_active)
        .cursor(Cursor::Pointer)
        .motion(theme::QUICK)
}

fn close_button() -> El {
    tool_button("close", 48.0, 48.0, label_fill())
        .pin(None, Some(24.0), Some(24.0), None)
        .border(1.0, P.glass_border)
        .child(icon("close", 20.0).color(P.text))
        .on_press(|_: &mut Overlay| super::close())
}

fn toolbar(mode: Mode, video: bool, pointer: bool, can_capture: bool) -> El {
    let modes = row().gap(8.0).children(MODES.iter().map(|&(m, name, label)| {
        let fill = if mode == m { P.fill_active } else { Color::TRANSPARENT };
        tool_button(label, 92.0, 72.0, fill)
            .radius(16.0)
            .child(col().center_y().gap(8.0).child(icon(name, 26.0).color(P.text)).child(text(label).font(theme::SMALL).color(P.text)))
            .on_press(move |o: &mut Overlay| change(o, |s| s.mode = m))
    }));

    // Photo / video.
    let kind = |key: &str, on: bool, name: &str, to_video: bool| {
        let ink = if on { P.ink } else { P.text };
        let button = tool_button(key, 40.0, 30.0, Color::TRANSPARENT);
        if on { lit(button) } else { button }
            .child(icon(name, 17.0).color(ink))
            .on_press(move |o: &mut Overlay| change(o, |s| s.video = to_video))
    };
    let kinds = row().h(36.0).px(2.0).gap(2.0).center_y().radius(18.0).fill(P.fill).child(kind("photo", !video, "photo", false)).child(kind("video", video, "video", true));

    // The capture button: a white ring around a disc (red for video).
    let disc = el().key("disc").size(48.0, 48.0).radius(24.0).fill(if video { P.warn } else { P.white });
    let mut shutter = row().key("shutter").hit().size(64.0, 64.0).center().radius(32.0).border(4.0, Color::WHITE).child(disc);
    shutter = if can_capture {
        shutter.cursor(Cursor::Pointer).press_scale(0.9).on_press(|o: &mut Overlay| o.capture())
    } else {
        shutter.opacity(0.5)
    };

    // Include the pointer (screenshots only; recordings always show it).
    let ink = if pointer { P.ink } else { P.text };
    let pointer_button = tool_button("pointer", 40.0, 40.0, P.fill);
    let mut pointer_button = if pointer { lit(pointer_button) } else { pointer_button }.child(icon("pointer", 17.0).color(ink));
    pointer_button = if video { pointer_button.opacity(0.4) } else { pointer_button.on_press(|o: &mut Overlay| change(o, |s| s.pointer = !s.pointer)) };

    let controls = row()
        .w_full()
        .h(64.0)
        .center()
        .child(el().pin(Some(0.0), Some(14.0), None, None).child(kinds))
        .child(shutter)
        .child(el().pin(None, Some(12.0), Some(0.0), None).child(pointer_button));

    // Presses on the toolbar don't start a selection underneath.
    let bar = col()
        .key("toolbar")
        .hit()
        .gap(14.0)
        .padding(16.0)
        .radius(28.0)
        .fill(toolbar_fill())
        .border(1.0, P.glass_border)
        .cursor(Cursor::Default)
        .on_drag(|_: &mut Overlay, _: &mut rune::Drag, _: &mut Tx| {})
        .child(modes)
        .child(controls);
    row().pin(Some(0.0), None, Some(0.0), Some(48.0)).justify_center().child(bar)
}
