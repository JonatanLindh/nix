//! The desktop shell, on rune (upstream rune `dev`, pinned in nix/rune.nix):
//! the bar and its panels, notifications, the OSD, the session menu, the launcher, the shelf and
//! the screenshot tool.
//!
//! Every surface is a rune overlay (a layer-shell surface on Wayland) with its own state, made
//! per display as displays come and go (`screens`). Services run on threads and push into the
//! overlays through `screens::set`; each overlay's view is a pure function of its state.
//!
//! `cargo run --release --bin shell`

mod agents;
mod bar;
mod bluetooth;
mod browser;
mod calendar;
mod commands;
mod mcp;
mod query;
mod hosts;
mod icons;
mod launcher;
mod leave;
mod lock;
mod network;
mod notifications;
mod osd;
mod panel;
mod picker;
mod power;
mod runtime;
mod screens;
mod screenshot;
mod services;
mod session;
mod shelf;
mod sound;
mod theme;
mod tailscale;
mod tray_menu;
mod ui;

use std::sync::Arc;
use std::time::Duration;

use rune::{App, AppSpec, WindowSpec, el};

use bar::Bar;
use bluetooth::BluetoothPanel;
use network::NetworkPanel;
use power::PowerPanel;
use calendar::Calendar;
use services::{agenda, audio, battery, brightness, caffeine, clock, easyeffects, hyprland, ipc, media, power_profiles, privacy, tray};
use sound::Sound;

fn main() {
    // `shell msg <command> [args...]`: tell the running shell, and stop.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [msg, command, rest @ ..] = args.as_slice()
        && msg == "msg"
    {
        if let Err(e) = ipc::send(command, rest) {
            eprintln!("shell isn't running: {e}");
            std::process::exit(1);
        }
        return;
    }
    // `shell mcp`: an MCP server on stdio for Claude Code, talking to the running shell.
    if args.first().map(String::as_str) == Some("mcp") {
        mcp::serve();
        return;
    }
    // `shell browser-hook`: Claude Code's hook on its browser tools (`services::browser`).
    if args.first().map(String::as_str) == Some("browser-hook") {
        services::browser::hook(args.get(1).map(String::as_str) == Some("post"));
    }
    if ipc::running() {
        eprintln!("shell is already running (SHELL_SOCKET picks another socket)");
        std::process::exit(1);
    }

    rune::run_windows(|displays| {
        // No window of its own: the app is its overlays, a set per display (`screens`).
        let app = App::new(AppSpec::new("shell", (1.0, 1.0), || (), |_, _| el())).windowless().on_displays(screens::displays_changed);
        let (refresh, requests) = agenda::requests();
        screens::start(app.handle(), refresh, displays);

        // Data that merely refreshed lands without animation (`screens::set`); what the user
        // did, or should notice, animates (`screens::set_animated`).
        agenda::watch(requests, |agenda| screens::set("agenda", |s| &s.panels.calendar, move |c: &mut Calendar| c.agenda = agenda.clone()));
        launcher::install(app.handle().overlay(|| (launcher::spec(), launcher::Launcher::new())));
        stop_on_signals();
        shelf::install(app.handle().overlay(|| (shelf::spec(), shelf::Shelf::new())));
        services::picker::watch(|state| {
            let for_panels = state.clone();
            screens::set_animated("picker", |s| &s.bar, move |b: &mut Bar| b.picker = state.clone());
            screens::set_animated("picker", |s| &s.panels.picker, move |p: &mut picker::PickerPanel| p.state = for_panels.clone());
        });
        osd::install();
        lock::install();
        notifications::start(|snap| {
            lock::info(|i| i.unread = snap.unread());
            notifications::view::show(snap.clone());
            let for_centers = snap.clone();
            screens::set_animated("notifications", |s| &s.bar, move |b: &mut Bar| b.notes = snap.clone());
            screens::set_animated("notifications", |s| &s.panels.notifications, move |c: &mut notifications::view::Center| c.snap = for_centers.clone());
        });
        let seen = commands::Seen::default();
        let commands = commands::Commands { seen: seen.clone() };
        runtime::forward(ipc::watch(), move |message| commands.run(message));

        let focus = seen.clone();
        hyprland::watch(move |state| {
            let focused = state.monitors.iter().find(|m| m.focused).map(|m| m.name.clone());
            focus.focused(focused.clone());
            notifications::view::focused(focused.clone());
            osd::focused(focused.clone());
            shelf::focused(focused);
            // Workspace switches are what the user did, so they animate (the lit pill glides).
            let state = Arc::new(state);
            screens::set_animated("hypr", |s| &s.bar, move |b: &mut Bar| b.hypr = state.clone());
        });
        battery::watch(|state| {
            lock::info(|i| i.battery = state.as_ref().map(|b| (b.percent, b.charging)));
            let for_panels = state.clone();
            screens::set("battery", |s| &s.bar, move |b: &mut Bar| b.battery = state.clone());
            screens::set("battery", |s| &s.panels.power, move |p: &mut PowerPanel| p.battery = for_panels.clone());
        });
        runtime::forward(services::network::watch(), |state| {
            let for_panels = state.clone();
            screens::set("network", |s| &s.bar, move |b: &mut Bar| b.network = Some(state.clone()));
            screens::set("network", |s| &s.panels.network, move |p: &mut NetworkPanel| p.net = Some(for_panels.clone()));
        });
        runtime::forward(services::lan_expose::watch(), |forwards| {
            screens::set("lan-expose", |s| &s.panels.network, move |p: &mut NetworkPanel| p.forwards = forwards.clone());
        });
        runtime::forward(services::bluetooth::watch(), |state| {
            let for_panels = state.clone();
            screens::set("bluetooth", |s| &s.bar, move |b: &mut Bar| b.bluetooth = state.clone());
            screens::set("bluetooth", |s| &s.panels.bluetooth, move |p: &mut BluetoothPanel| p.set_state(for_panels.clone()));
        });
        services::agents::start(|state| {
            lock::info(|i| i.agents = state.needs_you());
            let for_panels = state.clone();
            screens::set_animated("agents", |s| &s.bar, move |b: &mut Bar| b.agents = state.clone());
            screens::set_animated("agents", |s| &s.panels.agents, move |p: &mut agents::AgentsPanel| p.agents = for_panels.clone());
        });
        services::browser::start(|state| {
            browser::sync(&state);
            screens::set_animated("browser", |s| &s.bar, move |b: &mut Bar| b.browser = state.clone());
        });
        services::hosts::start(|live| {
            let for_panels = live.clone();
            screens::set_animated("hosts", |s| &s.bar, move |b: &mut Bar| b.hosts = live.clone());
            screens::set_animated("hosts", |s| &s.panels.host, move |p: &mut hosts::HostPanel| p.live = for_panels.clone());
        });
        runtime::forward(services::tailscale::watch(), |state| {
            services::hosts::tailscale(state.clone());
            let (for_network, for_own) = (state.clone(), state.clone());
            screens::set("tailscale", |s| &s.bar, move |b: &mut Bar| b.tailscale = state.clone());
            screens::set("tailscale", |s| &s.panels.network, move |p: &mut NetworkPanel| p.tailscale = for_network.clone());
            screens::set("tailscale", |s| &s.panels.tailscale, move |p: &mut tailscale::TailscalePanel| p.ts = for_own.clone());
        });
        runtime::forward(tray::watch(), |items| {
            let for_menus = items.clone();
            screens::set("tray", |s| &s.bar, move |b: &mut Bar| b.tray = items.clone());
            screens::set("tray", |s| &s.panels.tray, move |m: &mut tray_menu::TrayMenu| m.items = for_menus.clone());
        });
        brightness::watch_shown(|state| {
            osd::brightness(state.as_ref());
            screens::set("brightness", |s| &s.panels.power, move |p: &mut PowerPanel| p.brightness = state.clone());
        });
        // Recording starting or stopping, a profile picked, caffeine switched: these animate.
        runtime::forward_unbounded(privacy::watch(), |state| screens::set_animated("privacy", |s| &s.bar, move |b: &mut Bar| b.privacy = state.clone()));
        power_profiles::watch_shown(|state| {
            let for_panels = state.clone();
            screens::set_animated("profiles", |s| &s.bar, move |b: &mut Bar| b.power = state.clone());
            screens::set_animated("profiles", |s| &s.panels.power, move |p: &mut PowerPanel| p.profiles = for_panels.clone());
        });
        caffeine::watch(|on| {
            screens::set_animated("caffeine", |s| &s.bar, move |b: &mut Bar| b.caffeine = on);
            screens::set_animated("caffeine", |s| &s.panels.power, move |p: &mut PowerPanel| p.caffeine = on);
        });

        // Sound reaches the bars (their icon) and the panels; a dragged slider lands at once.
        audio::watch(|state| {
            osd::audio(state.as_ref());
            let for_panels = state.clone();
            screens::set("audio", |s| &s.bar, move |b: &mut Bar| b.audio = state.clone());
            screens::set("audio", |s| &s.panels.sound, move |s: &mut Sound| s.audio = for_panels.clone());
        });
        easyeffects::watch(|state| screens::set("effects", |s| &s.panels.sound, move |s: &mut Sound| {
            s.effects = state.clone();
            s.effects_busy = false;
        }));
        runtime::forward(media::watch(), move |track| {
            seen.track(track.clone());
            lock::info(|i| i.track.clone_from(&track));
            screens::set("track", |s| &s.panels.sound, move |s: &mut Sound| s.track = track.clone());
        });
        tick_elapsed();

        let mut today = String::new();
        clock::watch(move |now| {
            let time = bar::time(&now);
            lock::tick(&time);
            screens::with(|screens| {
                for s in screens {
                    s.clock.set(time.as_str());
                }
            });
            let date = bar::date(&now);
            if date != today {
                today = date.clone();
                screens::set("date", |s| &s.bar, move |b: &mut Bar| b.date = date.clone());
            }
        });

        let mut windows = vec![WindowSpec::from_app("host", app).boxed()];
        if std::env::var_os("SHELL_PREVIEW").is_some() {
            windows.push(calendar_preview().boxed());
            windows.push(sound_preview().boxed());
            windows.push(network_preview().boxed());
            windows.push(bluetooth_preview().boxed());
            windows.push(power_preview().boxed());
            windows.push(tailscale_preview().boxed());
            windows.push(host_preview().boxed());
            windows.push(lock::preview().boxed());
            windows.push(launcher_preview().boxed());
            windows.push(shelf_preview().boxed());
            windows.push(screenshot::preview().boxed());
        }
        windows
    });
}

/// On SIGTERM (systemd stopping the shell) or SIGINT: stop the shelf's shares first, so no
/// Funnel link stays public with nothing serving or stopping it, then exit.
fn stop_on_signals() {
    runtime::detach(async {
        use tokio::signal::unix::{SignalKind, signal};
        let (Ok(mut term), Ok(mut int)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
            return eprintln!("can't listen for signals: shares won't be stopped on exit");
        };
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
        services::shelf::shutdown().await;
        std::process::exit(0);
    });
}

/// The shelf as a window, shown, with made-up items, for `--window shelf --snap/--script/--tree`.
/// Its tools are the real ones for those items; nothing runs unless a script presses one.
fn shelf_preview() -> WindowSpec<shelf::Shelf> {
    use services::shelf::Item;
    let items = || {
        let item = |path: &str, kind: &str, temp: bool, url: Option<&str>| Item {
            path: path.into(),
            name: url.map_or_else(|| path.rsplit('/').next().unwrap_or(path).to_string(), |u| u.trim_start_matches("https://").to_string()),
            kind: kind.into(),
            temp,
            url: url.map(Into::into),
        };
        shelf::Shelf::for_preview(vec![
            item("/home/user/Pictures/holiday.png", "image", false, None),
            item("/home/user/a/src/main.rs", "code", false, None),
            item("/home/user/b/src/main.rs", "code", false, None),
            item("/home/user/Documents", "folder", false, None),
            item("/home/user/.local/state/shelf/files/example.url", "link", true, Some("https://example.org")),
        ])
    };
    let size = (shelf::WIDTH + theme::BAR_PADDING + shelf::MARGIN, 700.0);
    WindowSpec::new("shelf", AppSpec::new("shelf", size, items, shelf::view))
}

/// The launcher as a window, open, for `--snap`/`--script`/`--tree`
/// (`SHELL_PREVIEW=1 target/debug/shell --window launcher ...`). It reads the real apps, so a
/// script can type and move through them; nothing launches unless a script presses Enter.
fn launcher_preview() -> WindowSpec<launcher::Launcher> {
    let size = (launcher::WIDTH + 2.0 * launcher::MARGIN, 620.0 + 2.0 * launcher::MARGIN);
    let mut spec = AppSpec::new("launcher", size, launcher::Launcher::for_preview, launcher::view::view);
    spec.poll = Some(launcher::poll);
    WindowSpec::new("launcher", spec)
}

/// Redraws the sound panels each second while one shows a playing track: the elapsed time is
/// estimated from the last reported position, so nothing else would move it. Panels that are
/// closed or idle take no commit (`update_if`).
fn tick_elapsed() {
    std::thread::Builder::new()
        .name("elapsed".into())
        .spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                for sound in &screens::each(|s| &s.panels.sound) {
                    sound.update_if(|s, tx| {
                        let ticking = s.ticking();
                        if ticking {
                            tx.instant();
                        }
                        ticking
                    });
                }
            }
        })
        .expect("spawn the elapsed-time ticker");
}

/// The calendar's own view in an ordinary window, open on a fixed day, for rune's headless
/// tooling (overlays aren't exposed to it). A debug build takes the flags:
///
/// `SHELL_PREVIEW=1 target/debug/shell --window calendar --snap cal.png --settle`
fn calendar_preview() -> WindowSpec<Calendar> {
    let init = || {
        let mut c = Calendar::new(agenda::requests().0);
        c.host.open = true;
        c.host.card = true;
        c.today = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).expect("a date");
        c.month = c.today;
        c.selected = c.today;
        c
    };
    let size = (calendar::WIDTH + 2.0 * panel::MARGIN, 640.0);
    let mut spec = AppSpec::new("calendar", size, init, calendar::view);
    spec.on_key = Some(panel::on_key::<Calendar>);
    WindowSpec::new("calendar", spec)
}

/// The sound panel with made-up devices, for the same tooling (`--window sound`). It doesn't
/// touch the real sound server: its sliders call into a service that isn't running.
fn sound_preview() -> WindowSpec<Sound> {
    let init = || {
        let device = |id, label: &str, volume, icon| audio::Device { id: audio::DeviceId(id), label: label.into(), volume, muted: false, icon };
        let speakers = device(1, "Speakers", 0.65, "speaker");
        let headphones = device(2, "Headphones", 0.4, "headphones");
        let mic = device(3, "Microphone", 0.8, "mic");
        let mut s = Sound::new();
        s.host.open = true;
        s.host.card = true;
        s.audio = Some(audio::State {
            sinks: vec![headphones, speakers.clone()],
            sources: vec![mic.clone()],
            output: Some(speakers),
            input: Some(mic),
            filters: vec!["EasyEffects".into()],
            easyeffects: true,
            capturing: Vec::new(),
        });
        s.effects = Some(easyeffects::State { bypass: false, presets: vec!["Loudness".into(), "Flat".into()], preset: "Loudness".into() });
        s
    };
    let mut spec = AppSpec::new("sound", (theme::PANEL_WIDTH + panel::MARGIN + 8.0, 720.0), init, sound::view);
    spec.on_key = Some(panel::on_key::<Sound>);
    WindowSpec::new("sound", spec)
}

/// A side panel as a plain window, open, for `--window NAME --snap`; `fill` gives it made-up data.
fn side_preview<T: panel::Panel>(name: &'static str, init: fn() -> T, view: fn(&T, &mut rune::Cx<T>) -> rune::El) -> WindowSpec<T> {
    let spec = AppSpec::new(name, (theme::PANEL_WIDTH + panel::MARGIN + 8.0, 640.0), init, view);
    WindowSpec::new(name, spec)
}

fn opened<T: panel::Panel>(mut p: T) -> T {
    let host = p.host_mut();
    host.open = true;
    host.card = true;
    p
}

fn network_preview() -> WindowSpec<NetworkPanel> {
    use services::network::{Network, State, Wifi, Wired};
    side_preview("network", || {
        let net = |ssid: &str, strength, secured, known| Network { ssid: ssid.into(), strength, secured, known, frequency: Some(5180) };
        let mut p = NetworkPanel::new();
        p.net = Some(State {
            wired: vec![Wired { interface: "enp5s0".into(), connected: true, has_link: true, speed_mbps: Some(1000), ip: Some("192.168.1.20".into()) }],
            wifi: Some(Wifi {
                interface: "wlan0".into(),
                enabled: true,
                current: Some(net("Home", 82, true, true)),
                ip: Some("192.168.1.21".into()),
                others: vec![net("Office", 64, true, true), net("Café", 41, false, false), net("Neighbour", 22, true, false)],
            }),
        });
        p.tailscale.available = true;
        p.tailscale.backend = "Running".into();
        p.forwards = vec![services::lan_expose::Forward {
            status: services::lan_expose::Status::Running,
            ..services::lan_expose::Forward::new(8096, "100.110.60.46", 8096)
        }];
        opened(p)
    }, network::view)
}

fn bluetooth_preview() -> WindowSpec<BluetoothPanel> {
    use services::bluetooth::{Device, State};
    side_preview("bluetooth", || {
        let dev = |n: u8, name: &str, icon, connected, paired, battery| Device { address: bluer::Address::new([0, 0, 0, 0, 0, n]), name: name.into(), icon, connected, paired, battery };
        let mut p = BluetoothPanel::new();
        p.state = Some(State {
            powered: true,
            discovering: true,
            devices: vec![
                dev(1, "WH-1000XM5", "headphones", true, true, Some(72)),
                dev(2, "MX Master 3", "mouse", false, true, None),
                dev(3, "Keychron K2", "keyboard", false, true, None),
                dev(4, "JBL Flip 6", "speaker", false, false, None),
            ],
        });
        opened(p)
    }, bluetooth::view)
}

fn power_preview() -> WindowSpec<PowerPanel> {
    use services::power_profiles::{Profile, State};
    side_preview("power", || {
        let mut p = PowerPanel::new();
        p.battery = Some(services::battery::State { percent: 64, charging: true, on_ac: true, seconds_left: 3900 });
        p.brightness = Some(services::brightness::State { device: "intel_backlight".into(), max: 100, current: 60 });
        p.profiles = Some(State { active: Profile::Balanced, profiles: vec![Profile::PowerSaver, Profile::Balanced, Profile::Performance] });
        p.caffeine = true;
        opened(p)
    }, power::view)
}

fn tailscale_preview() -> WindowSpec<tailscale::TailscalePanel> {
    use services::tailscale::{Node, Peer, State};
    side_preview("tailscale", || {
        let node = |name: &str, ip: &str| Node { name: name.into(), dns: format!("{name}.tail.ts.net"), ip: ip.into() };
        let mut p = tailscale::TailscalePanel::new();
        p.ts = State {
            available: true,
            backend: "Running".into(),
            me: Some(node("desktop", "100.64.0.1")),
            peers: vec![
                Peer { node: node("laptop", "100.64.0.2"), online: true, exit_option: true, exit_active: false, last_seen: None },
                Peer { node: node("phone", "100.64.0.3"), online: false, exit_option: false, exit_active: false, last_seen: None },
            ],
            serves: Vec::new(),
        };
        p.host.from = Some(panel::Kind::Network);
        opened(p)
    }, tailscale::view)
}

/// A host's panel with made-up state, for `--window hosts`. Shows the host `SHELL_PREVIEW_HOST`
/// names (from the hosts config, `SHELL_HOSTS`), the first pinned one otherwise. Its buttons are
/// real: nothing runs unless a script presses one.
fn host_preview() -> WindowSpec<hosts::HostPanel> {
    use services::kdeconnect::Phone;
    use services::tailscale::{Node, Peer, State};
    let init = || {
        let mut p = hosts::HostPanel::new();
        let pinned = services::hosts::pinned();
        p.selected = std::env::var("SHELL_PREVIEW_HOST").ok().or_else(|| pinned.first().map(|h| h.name.clone())).unwrap_or_default();
        let node = |name: &str, ip: &str| Node { name: name.into(), dns: format!("{name}.tail.ts.net"), ip: ip.into() };
        let seen = chrono::Utc::now() - chrono::Duration::hours(3);
        p.live.ts = State {
            available: true,
            backend: "Running".into(),
            me: Some(node("preview", "100.64.0.9")),
            peers: pinned
                .iter()
                .enumerate()
                .map(|(i, h)| Peer { node: node(&h.peer, &format!("100.64.0.{}", i + 1)), online: i % 2 == 1, exit_option: false, exit_active: false, last_seen: (i % 2 == 0).then_some(seen) })
                .collect(),
            serves: Vec::new(),
        };
        for h in pinned {
            if let Some(id) = &h.kdeconnect {
                p.live.phones.insert(id.clone(), Phone { name: "Pixel 7 Pro".into(), reachable: true, paired: true, pair_requested: false, battery: Some((51, false)), signal: Some(("LTE".into(), 3)) });
            }
        }
        opened(p)
    };
    let spec = AppSpec::new("hosts", (hosts::WIDTH + 2.0 * panel::MARGIN, 520.0), init, hosts::view);
    WindowSpec::new("hosts", spec)
}
