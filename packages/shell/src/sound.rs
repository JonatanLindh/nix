//! The sound panel, opened from the bar's volume icon: what's playing, the output's level and
//! the chain sound takes to it, EasyEffects, and the output and input devices.
//!
//! A panel (see `panel`) at the bar's right. The services own the truth: a slider or mute
//! button calls into `services::audio`, which shows the change at once (to the bar too) and
//! sends it on to PipeWire. Keys: Up/Down nudge the output's volume, M mutes it, Escape closes.

use std::time::{Duration, Instant};

use rune::{Color, Drag, El, Key, KeyEvent, Phase, Tx, col, el, row, text};

use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::audio::{self, Device};
use crate::services::easyeffects;
use crate::services::media::{self, Track};
use crate::theme::{self, P};
use crate::ui::{self, Choice};

/// The card's content width: what sliders lay out at.
const INNER: f32 = theme::PANEL_WIDTH - 2.0 * theme::PANEL_PADDING;

/// The dropdown that's unfolded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    Output,
    Input,
    Preset,
}

pub struct Sound {
    pub host: Host<Sound>,
    /// `None` while there's no sound server.
    pub audio: Option<audio::State>,
    /// `None` while EasyEffects isn't running.
    pub effects: Option<easyeffects::State>,
    /// EasyEffects is being started or stopped (until the service says how it went).
    pub effects_busy: bool,
    pub track: Option<Track>,
    pub picker: Option<Picker>,
    /// Where a drag on the progress bar is (0–1), shown until it's let go and the seek made.
    pub seeking: Option<f32>,
}

impl Sound {
    pub fn new() -> Self {
        Self { host: Host::new(Kind::Sound, Side::Right), audio: None, effects: None, effects_busy: false, track: None, picker: None, seeking: None }
    }

    fn toggle_picker(&mut self, which: Picker) {
        self.picker = (self.picker != Some(which)).then_some(which);
    }

    /// Whether the elapsed time is moving on screen, so the view needs a tick each second.
    pub fn ticking(&self) -> bool {
        self.host.open && self.track.as_ref().is_some_and(|t| t.playing && t.has_progress())
    }

    fn output(&self) -> Option<&Device> {
        self.audio.as_ref()?.output.as_ref()
    }
}

impl Panel for Sound {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    /// Opens with the state last read; this catches changes made in EasyEffects itself.
    fn opening(&mut self) {
        easyeffects::refresh();
    }

    fn reset(&mut self) {
        self.picker = None;
        self.seeking = None;
    }

    fn key(&mut self, key: &KeyEvent, _: &mut Tx) -> bool {
        match &key.key {
            Key::Up => audio::nudge(true),
            Key::Down => audio::nudge(false),
            Key::Text(t) if t.eq_ignore_ascii_case("m") => {
                if let Some(output) = self.output() {
                    audio::toggle_mute(output.id);
                }
            }
            _ => return false,
        }
        true
    }
}

pub fn view(s: &Sound, _: &mut rune::Cx<Sound>) -> El {
    panel::surface(&s.host, |blur| {
        let card = ui::glass_card(blur).child(row().w_full().pl(6.0).h(28.0).center_y().child(text("Sound").font(theme::TITLE).color(P.text)));
        match &s.audio {
            Some(state) => card.child(body(s, state)).child(ui::footer_divider()).child(footer(state)),
            None => card.child(row().pl(6.0).child(text("No sound server").font(theme::BODY).color(P.text_dim))),
        }
    })
}

fn body(s: &Sound, state: &audio::State) -> El {
    let mut body = col().w_full().gap(12.0);
    if let Some(track) = &s.track {
        body = body.child(now_playing(s, track));
    }

    // Output: level, mute, and where sound goes on its way to the device.
    if let Some(output) = &state.output {
        let mut chain = row().w_full().flex_wrap().gap(6.0).child(ui::chip("Apps", false, true));
        for filter in &state.filters {
            // A bypassed EasyEffects passes sound through untouched.
            let lit = filter != "EasyEffects" || s.effects.as_ref().is_some_and(|e| !e.bypass);
            chain = chain.child(arrow()).child(ui::chip(filter, lit, false));
        }
        chain = chain.child(arrow()).child(ui::chip(&output.label, false, false));
        let quiet = if output.muted { "volume-mute" } else { "volume-low" };
        body = body.child(
            ui::tile()
                .child(level_header("output", "Output", output, "volume", "volume-mute"))
                .child(level("output-level", output, INNER - 2.0 * ui::TILE_PADDING, quiet))
                .child(chain),
        );
    }

    // Also while it's stopped, to start it again.
    if state.easyeffects || easyeffects::installed() {
        body = body.child(easyeffects_tile(s));
    }

    body = body.child(col().w_full().gap(6.0).child(ui::section("Output device")).child(device_picker(s, &state.sinks, state.output.as_ref(), Picker::Output)));

    if !state.sources.is_empty() {
        let mut input = col().w_full().gap(8.0);
        input = match &state.input {
            Some(source) => input.child(level_header("input", "Input", source, "mic", "mic-off")),
            None => input.child(ui::section("Input")),
        };
        input = input.child(device_picker(s, &state.sources, state.input.as_ref(), Picker::Input));
        if let Some(source) = &state.input {
            input = input.child(level("input-level", source, INNER, if source.muted { "mic-off" } else { "mic" }));
        }
        body = body.child(input);
    }
    body
}

/// "EasyEffects…" and "Sound settings…": each opens its program and closes the panel.
fn footer(state: &audio::State) -> El {
    let link = |key: &str, label: &str, argv: &'static [&'static str]| {
        ui::footer_link(key, label).on_press(move |s: &mut Sound| {
            ui::launch(argv);
            panel::close(s);
        })
    };
    row()
        .w_full()
        .center_y()
        .children(state.easyeffects.then(|| link("easyeffects-app", "EasyEffects…", &["easyeffects"])))
        .child(el().grow(1.0))
        .child(link("sound-settings", "Sound settings…", &["pavucontrol"]))
}

/// "Output   65  🔊": the level as a number, and a mute button showing the state.
fn level_header(key: &str, title: &str, device: &Device, on_icon: &str, muted_icon: &str) -> El {
    let value = if device.muted { "Muted".to_string() } else { ((device.volume * 100.0).round() as u32).to_string() };
    let id = device.id;
    let mute = ui::circle_button(&format!("{key}-mute"), if device.muted { muted_icon } else { on_icon }).on_press(move |_: &mut Sound| audio::toggle_mute(id));
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .pl(6.0)
        .child(row().grow(1.0).child(text(title).font(theme::SMALL).color(P.text_dim)))
        .child(ui::mono(value))
        .child(mute)
}

fn level(key: &str, device: &Device, width: f32, quiet_icon: &'static str) -> El {
    let id = device.id;
    let fill = if device.muted { P.white.alpha(0.35) } else { P.white };
    ui::split_slider(key, device.volume, width, quiet_icon, fill, move |_: &mut Sound, value| audio::set_volume(id, value))
}

fn arrow() -> El {
    row().h(22.0).center_y().child(icon("chevron-right", 12.0).color(P.text.alpha(0.62)))
}

fn device_picker(s: &Sound, devices: &[Device], current: Option<&Device>, which: Picker) -> El {
    let choices = devices.iter().map(|d| Choice { label: d.label.clone(), icon: Some(d.icon) }).collect();
    let current = current.and_then(|c| devices.iter().position(|d| d.id == c.id));
    let ids: Vec<_> = devices.iter().map(|d| d.id).collect();
    ui::dropdown(
        &format!("{which:?}").to_lowercase(),
        choices,
        current,
        s.picker == Some(which),
        true,
        move |s: &mut Sound| s.toggle_picker(which),
        move |s: &mut Sound, i| {
            audio::set_default(ids[i]);
            s.picker = None;
        },
    )
}

/// While EasyEffects runs: the switch (on means effects apply; off bypasses them), the output
/// preset, and a button that stops the service. While it doesn't: a button that starts it.
fn easyeffects_tile(s: &Sound) -> El {
    let on = s.effects.as_ref().is_some_and(|e| !e.bypass);
    let running = s.effects.is_some();
    let title = row().grow(1.0).center_y().gap(8.0).child(text("EasyEffects").font(theme::STRONG).color(P.text));
    let mut header = row().w_full().center_y().gap(6.0).pl(4.0);
    header = match (s.effects_busy, running) {
        (true, _) => header.child(title.child(ui::small(if running { "Stopping…" } else { "Starting…" }, P.text_dim))),
        (false, true) => header
            .child(title)
            .child(ui::circle_button("easyeffects-stop", "power").help("Stop EasyEffects").on_press(|s: &mut Sound| {
                s.effects_busy = true;
                easyeffects::stop();
            }))
            .child(ui::switch("easyeffects", on, move |_: &mut Sound| easyeffects::set_bypass(on))),
        (false, false) => header.child(title.child(ui::small("Off", P.text_dim))).child(ui::pill("easyeffects-start", "Start").on_press(|s: &mut Sound| {
            s.effects_busy = true;
            easyeffects::start();
        })),
    };
    let mut tile = ui::tile().child(header);
    if !running {
        return tile;
    }
    if let Some(effects) = s.effects.as_ref().filter(|e| !e.presets.is_empty()) {
        let choices = effects.presets.iter().map(|p| Choice { label: p.clone(), icon: None }).collect();
        let current = effects.presets.iter().position(|p| *p == effects.preset);
        let presets = effects.presets.clone();
        tile = tile.child(ui::dropdown(
            "preset",
            choices,
            current,
            s.picker == Some(Picker::Preset),
            on,
            |s: &mut Sound| s.toggle_picker(Picker::Preset),
            move |s: &mut Sound, i| {
                easyeffects::load(presets[i].clone());
                s.picker = None;
            },
        ));
    }
    tile
}

/// Cover art, title and artist, the transport buttons, and the track's progress, which can be
/// clicked or dragged to seek.
fn now_playing(s: &Sound, track: &Track) -> El {
    let art = match &track.art {
        Some(image) => el().size(46.0, 46.0).radius(10.0).pixels(image.pixels()),
        None => row().size(46.0, 46.0).center().radius(10.0).fill(P.white.alpha(0.1)).child(icon("music", 20.0).color(P.text.alpha(0.6))),
    };
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .child(text(track.title.as_str()).font(theme::STRONG).color(P.text).truncate())
        .children((!track.artist.is_empty()).then(|| text(track.artist.as_str()).font(theme::SMALL).color(P.text_dim).truncate()));
    let player = track.player.clone();
    let transport = row()
        .child(transport("prev", "prev", track.can_go_previous, &player, media::previous))
        .child(transport("play", if track.playing { "pause" } else { "play" }, true, &player, media::play_pause))
        .child(transport("next", "next", track.can_go_next, &player, media::next));
    let card = col()
        .key("now-playing")
        .w_full()
        .gap(10.0)
        .padding(10.0)
        .radius(16.0)
        .fill(P.fill)
        .child(row().w_full().center_y().gap(12.0).child(art).child(words).child(transport));
    match track.length.filter(|_| track.has_progress()) {
        Some(length) => card.pb(8.0).child(progress(s, track, length)),
        None => card,
    }
}

/// A big round transport button that sends `action` to `player`; dimmed and inert when the
/// player says it can't.
fn transport<F>(key: &str, name: &str, enabled: bool, player: &str, action: fn(String) -> F) -> El
where
    F: Future<Output = ()> + Send + 'static,
{
    let button = ui::circle_button(key, name).size(32.0, 32.0).radius(16.0);
    if !enabled {
        return button.opacity(0.4).inert();
    }
    let player = player.to_string();
    button.on_press(move |_: &mut Sound| crate::runtime::detach(action(player.clone())))
}

/// The line, filled as far as the track has played, with a knob while it can seek. A press or
/// drag shows where it would go; the seek is made on release, so a drag doesn't send the
/// player a stream of them.
fn progress(s: &Sound, track: &Track, length: Duration) -> El {
    let elapsed = match s.seeking {
        Some(fraction) => length.mul_f32(fraction),
        None => track.position_at(Instant::now()).unwrap_or_default(),
    };
    let fraction = s.seeking.unwrap_or_else(|| (elapsed.as_secs_f64() / length.as_secs_f64()) as f32).clamp(0.0, 1.0);
    let ink = if track.can_seek { P.white } else { P.white.alpha(0.6) };
    let line = |key: &str, grow: f32, color: Color| el().key(key).grow(grow).h(4.0).radius(2.0).fill(color);
    let mut bar = row().key("seek").grow(1.0).h(16.0).center_y().child(line("played", fraction, ink));
    if track.can_seek {
        bar = bar
            .child(el().key("knob").size(10.0, 10.0).radius(5.0).fill(ink).mx(-3.0))
            .hit()
            .cursor(rune::Cursor::Pointer)
            .on_drag(move |s: &mut Sound, d: &mut Drag, _: &mut Tx| {
                let at = (d.x / d.w.max(1.0)).clamp(0.0, 1.0);
                match d.phase {
                    Phase::Down | Phase::Move => s.seeking = Some(at),
                    Phase::Up => seek(s, at),
                }
            });
    }
    bar = bar.child(line("unplayed", 1.0 - fraction, P.track));
    row().w_full().center_y().gap(8.0).child(ui::mono(clock(elapsed))).child(bar).child(ui::mono(clock(length)))
}

/// Seeks to `fraction` of the track, and shows it there until the player confirms.
fn seek(s: &mut Sound, fraction: f32) {
    s.seeking = None;
    let Some(track) = &mut s.track else { return };
    let Some(length) = track.length.filter(|_| track.can_seek) else { return };
    let to = length.mul_f32(fraction.clamp(0.0, 1.0));
    crate::runtime::detach(media::seek(track, to));
    track.assume_seeked(to, Instant::now());
}

/// "3:07", or "1:02:09" past an hour.
fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_format() {
        assert_eq!(clock(Duration::from_secs_f64(59.9)), "0:59");
        assert_eq!(clock(Duration::from_secs(187)), "3:07");
        assert_eq!(clock(Duration::from_secs(3729)), "1:02:09");
    }
}
