//! The network panel, opened from the bar's network icon: wired links, the Wi-Fi network in
//! use, the others in range (a new secured one asks for its password in place), Tailscale's
//! switch, and ports exposed to the LAN (forwarded to a Tailscale device, say).

use rune::{Color, El, Key, KeyEvent, TextEdit, Tx, col, el, row, text, text_input};

use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::lan_expose::{self, Forward};
use crate::services::network::{self, Network, Wired};
use crate::services::tailscale;
use crate::theme::{self, P};
use crate::ui;

pub struct NetworkPanel {
    pub host: Host<NetworkPanel>,
    /// `None` until NetworkManager answers.
    pub net: Option<network::State>,
    pub tailscale: tailscale::State,
    /// The network asking for a password, and what's typed.
    asking: Option<String>,
    password: TextEdit,
    connecting: Option<String>,
    failed: Option<String>,
    /// A rescan was asked for and is (probably) still running: NetworkManager doesn't say when
    /// one ends, so it counts as running for [`SCAN_TIME`].
    scanning: bool,
    /// Ports forwarded to the LAN.
    pub forwards: Vec<Forward>,
    expose: ExposeForm,
}

/// A new forward to the LAN: the device picked (its Tailscale address), its port (or
/// `host:port` for anything else), and the port on the LAN (the same if empty).
#[derive(Default)]
struct ExposeForm {
    open: bool,
    device: Option<String>,
    port: TextEdit,
    lan_port: TextEdit,
    error: Option<String>,
}

/// About how long NetworkManager takes to scan.
const SCAN_TIME: std::time::Duration = std::time::Duration::from_secs(4);

impl NetworkPanel {
    pub fn new() -> Self {
        Self {
            host: Host::new(Kind::Network, Side::Right),
            net: None,
            tailscale: tailscale::State::default(),
            asking: None,
            password: TextEdit::new("").secure(),
            connecting: None,
            failed: None,
            scanning: false,
            forwards: Vec::new(),
            expose: ExposeForm::default(),
        }
    }

    fn set_exposing(&mut self, open: bool, tx: &mut Tx) {
        self.expose = ExposeForm { open, ..ExposeForm::default() };
        if open {
            tx.focus_when_shown("expose-port", false);
        }
    }

    /// The forward the form describes, or why there isn't one.
    fn new_forward(&self) -> Result<Forward, &'static str> {
        let port = self.expose.port.text.trim();
        let (host, target_port) = if port.contains(':') {
            lan_expose::parse_target(port).ok_or("Not a host:port")?
        } else {
            let device = self.expose.device.clone().ok_or("Pick a device, or type host:port")?;
            (device, port.parse().ok().filter(|&p| p > 0).ok_or("Not a port")?)
        };
        let lan_port = match self.expose.lan_port.text.trim() {
            "" => target_port,
            p => p.parse().ok().filter(|&p| p > 0).ok_or("Not a LAN port")?,
        };
        if self.forwards.iter().any(|f| f.port == lan_port) {
            return Err("That LAN port is already exposed");
        }
        Ok(Forward::new(lan_port, host, target_port))
    }

    fn expose(&mut self) {
        let forward = match self.new_forward() {
            Ok(f) => f,
            Err(e) => {
                self.expose.error = Some(e.into());
                return;
            }
        };
        self.expose = ExposeForm::default();
        // Shown straight away, as starting; the list from systemd replaces it.
        self.forwards.push(forward.clone());
        self.forwards.sort_by_key(|f| f.port);
        self.run(lan_expose::start(forward));
    }

    fn unexpose(&mut self, forward: Forward) {
        if let Some(f) = self.forwards.iter_mut().find(|f| f.port == forward.port) {
            f.status = lan_expose::Status::Stopping;
        }
        self.run(lan_expose::stop(forward));
    }

    /// Runs a start or stop; a failure shows under the section's heading.
    fn run(&mut self, job: impl Future<Output = Result<(), String>> + Send + 'static) {
        let Some(me) = self.host.me.clone() else { return };
        crate::runtime::detach(async move {
            let result = job.await;
            me.update(move |s, _| s.expose.error = result.err());
        });
    }

    /// Asks NetworkManager to scan `interface` again, and shows that it's scanning.
    fn rescan(&mut self, interface: String) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        let me = self.host.me.clone();
        crate::runtime::detach(async move {
            network::rescan(interface).await;
            // Made here, on the runtime: a tokio timer can't be created on the UI thread.
            tokio::time::sleep(SCAN_TIME).await;
            if let Some(me) = me {
                me.update(|s, _| s.scanning = false);
            }
        });
    }

    /// Shows the password field under `ssid` (and types into it), or hides it.
    fn ask(&mut self, ssid: String, tx: &mut Tx) {
        self.failed = None;
        self.password = TextEdit::new("").secure();
        self.asking = (self.asking.as_deref() != Some(&ssid)).then_some(ssid);
        if self.asking.is_some() {
            tx.focus_when_shown("password", false);
        }
    }

    fn submit(&mut self) {
        let password = self.password.text.to_string();
        if let Some(ssid) = self.asking.clone()
            && !password.is_empty()
        {
            self.connect(ssid, Some(password));
        }
    }

    /// Connects, with a password for a new secured network; the outcome comes back to the row.
    fn connect(&mut self, ssid: String, password: Option<String>) {
        self.asking = None;
        self.password = TextEdit::new("").secure();
        self.failed = None;
        self.connecting = Some(ssid.clone());
        let Some(me) = self.host.me.clone() else { return };
        crate::runtime::detach(async move {
            let result = network::connect(ssid.clone(), password).await;
            me.update(move |s, _| {
                if s.connecting.as_deref() == Some(&ssid) {
                    s.connecting = None;
                }
                if let Err(e) = &result {
                    eprintln!("network: connecting to {ssid}: {e}");
                    s.failed = Some(ssid.clone());
                }
            });
        });
    }
}

/// The rescan button. NetworkManager's scan can't be stopped, so while one runs it takes no
/// presses.
fn rescan_button(scanning: bool, interface: String) -> El {
    let button = ui::scan_button("rescan", "Scan", scanning);
    if scanning { button } else { button.on_press(move |s: &mut NetworkPanel| s.rescan(interface.clone())) }
}

impl Panel for NetworkPanel {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    fn opening(&mut self) {
        // Networks come and go; a fresh list as it opens.
        if let Some(wifi) = self.net.as_ref().and_then(|n| n.wifi.as_ref()).filter(|w| w.enabled) {
            crate::runtime::detach(network::rescan(wifi.interface.clone()));
        }
        lan_expose::refresh();
    }

    fn reset(&mut self) {
        self.asking = None;
        self.password = TextEdit::new("").secure();
        self.failed = None;
        self.expose = ExposeForm::default();
    }

    fn key(&mut self, key: &KeyEvent, _: &mut Tx) -> bool {
        // Escape in the password field closes the field, not the panel.
        if key.key == Key::Escape && self.asking.is_some() {
            self.asking = None;
            return true;
        }
        if key.key == Key::Escape && self.expose.open {
            self.expose.open = false;
            return true;
        }
        false
    }
}

pub fn view(s: &NetworkPanel, _: &mut rune::Cx<NetworkPanel>) -> El {
    panel::surface(&s.host, |blur| {
        let net = s.net.clone().unwrap_or_default();
        let mut header = ui::header(if net.wifi.is_some() { "Wi-Fi" } else { "Network" });
        if let Some(wifi) = &net.wifi {
            let enabled = wifi.enabled;
            header = header.child(ui::switch("wifi", enabled, move |_: &mut NetworkPanel| crate::runtime::detach(network::set_wifi(!enabled))));
        }
        ui::glass_card(blur).child(header).child(body(s, &net)).child(ui::footer_divider()).child(
            row().w_full().child(ui::footer_link("network-settings", "Network settings…").on_press(|s: &mut NetworkPanel| {
                ui::launch(&["nm-connection-editor"]);
                panel::close(s);
            })),
        )
    })
}

fn body(s: &NetworkPanel, net: &network::State) -> El {
    let mut body = col().w_full().gap(10.0);
    // Wired links are shown when up, plugged in, or when there's no Wi-Fi to show instead.
    for link in net.wired.iter().filter(|w| w.connected || w.has_link || net.wifi.is_none()) {
        body = body.child(wired(link));
    }

    if let Some(wifi) = &net.wifi {
        if !wifi.enabled {
            body = body.child(ui::empty("Wi-Fi is off"));
        } else {
            if let Some(current) = &wifi.current {
                body = body.child(connected(current, wifi.ip.as_deref(), &wifi.interface));
            }
            let interface = wifi.interface.clone();
            body = body.child(
                row()
                    .w_full()
                    .center_y()
                    .child(row().grow(1.0).child(ui::section(if wifi.current.is_some() { "Other networks" } else { "Networks" })))
                    .child(rescan_button(s.scanning, interface)),
            );
            let mut list = col().key("networks").w_full().gap(2.0);
            for network in &wifi.others {
                list = list.child(other(s, network));
            }
            if wifi.others.is_empty() {
                list = list.child(row().px(10.0).py(6.0).child(ui::small("Looking for networks…", P.text_dim)));
            }
            body = body.child(list);
        }
    }

    if s.tailscale.available {
        body = body.child(tailscale_tile(&s.tailscale));
    }
    if s.tailscale.up() || !s.forwards.is_empty() {
        body = body.child(exposed(s, net));
    }
    body
}

/// Ports forwarded to the LAN, and the form for a new one.
fn exposed(s: &NetworkPanel, net: &network::State) -> El {
    let open = s.expose.open;
    let mut section = col().key("exposed").w_full().gap(6.0).child(
        row()
            .w_full()
            .center_y()
            .child(row().grow(1.0).child(ui::section("Exposed to LAN")))
            .child(
                ui::button("expose", if open { P.fill_active } else { P.fill })
                    .h(24.0)
                    .radius(12.0)
                    .px(12.0)
                    .child(ui::small(if open { "Cancel" } else { "+ Expose" }, P.text))
                    .on_press(move |s: &mut NetworkPanel, tx: &mut Tx| s.set_exposing(!open, tx)),
            ),
    );
    if let Some(error) = &s.expose.error {
        section = section.child(row().px(10.0).child(ui::small(error.clone(), P.warn_text).wrap()));
    }
    // Where the LAN reaches this machine.
    let lan_ip = net.wired.iter().find(|w| w.connected).and_then(|w| w.ip.clone()).or_else(|| net.wifi.as_ref().and_then(|w| w.ip.clone()));
    if !s.forwards.is_empty() {
        section = section.child(col().w_full().gap(2.0).children(s.forwards.iter().map(|f| forward_row(s, f, lan_ip.as_deref()))));
    } else if !open {
        section = section.child(row().pl(10.0).child(ui::small("Nothing exposed", P.text_faint)));
    }
    if open {
        section = section.child(expose_form(s));
    }
    section
}

/// A forward: where the LAN reaches it, where it goes (by device name where it's one), and
/// a cross that stops it.
fn forward_row(s: &NetworkPanel, f: &Forward, lan_ip: Option<&str>) -> El {
    let target = s.tailscale.peers.iter().find(|p| p.node.ip == f.host).map_or(f.host.as_str(), |p| p.node.name.as_str());
    let words = row()
        .child(ui::mono(format!("{}:{} ", lan_ip.unwrap_or(""), f.port)).color(P.text))
        .child(ui::mono("→ ").color(P.text.alpha(0.5)))
        .child(ui::mono(format!("{target}:{}", f.target_port)).color(P.text));
    let note = match f.status {
        lan_expose::Status::Running => None,
        lan_expose::Status::Starting => Some(("Starting…", P.text_dim)),
        lan_expose::Status::Stopping => Some(("Stopping…", P.text_dim)),
        lan_expose::Status::Failed => Some(("Failed", P.warn_text)),
    };
    let remove = f.clone();
    row()
        .key(format!("forward-{}", f.port))
        .w_full()
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(if f.status == lan_expose::Status::Running { P.online } else { P.text.alpha(0.3) }))
        .child(row().grow(1.0).shrink().clip_rounded(0.0).child(words))
        .children(note.map(|(note, color)| text(note).font(theme::TINY).color(color)))
        .child(
            ui::button(format!("unexpose-{}", f.port), Color::TRANSPARENT)
                .size(24.0, 24.0)
                .px(0.0)
                .radius(12.0)
                .center()
                .child(icon("close", 12.0).color(P.text))
                .on_press(move |s: &mut NetworkPanel| s.unexpose(remove.clone())),
        )
}

/// The device (online Tailscale ones, as chips), its port, and the port on the LAN.
fn expose_form(s: &NetworkPanel) -> El {
    let field = |name: &'static str, control: El| {
        row().w_full().center_y().gap(12.0).child(el().w(36.0).child(ui::small(name, P.text_dim))).child(row().grow(1.0).shrink().child(control))
    };
    let input = |edit: &TextEdit, key: &'static str, placeholder: &'static str, field: fn(&mut NetworkPanel) -> &mut TextEdit| {
        text_input(edit, theme::BODY)
            .key(key)
            .label(placeholder)
            .single_line()
            .grow(1.0)
            .h(32.0)
            .px(10.0)
            .py(((32.0 - theme::BODY.line_px()) / 2.0).max(0.0))
            .radius(9.0)
            .fill(P.fill)
            .color(P.text)
            .placeholder(placeholder, P.text_faint)
            .on_edit(field)
            .on_submit(|s: &mut NetworkPanel, _: &mut Tx| s.expose())
    };
    let devices = row().key("expose-devices").grow(1.0).flex_wrap().gap(6.0).children(s.tailscale.peers.iter().filter(|p| p.online).map(|p| {
        let picked = s.expose.device.as_deref() == Some(p.node.ip.as_str());
        let ip = p.node.ip.clone();
        ui::button(format!("expose-device-{}", p.node.ip), if picked { P.white.alpha(0.32) } else { P.white.alpha(0.1) })
            .h(24.0)
            .radius(12.0)
            .px(10.0)
            .child(ui::small(p.node.name.clone(), P.text))
            .on_press(move |s: &mut NetworkPanel| {
                s.expose.device = (s.expose.device.as_deref() != Some(ip.as_str())).then(|| ip.clone());
            })
    }));
    ui::tile()
        .key("expose-form")
        .gap(8.0)
        .transition(rune::Transition::offset(0.0, -4.0).combined(rune::Transition::opacity()))
        .child(field("To", devices))
        .child(field("Port", input(&s.expose.port, "expose-port", "8096, or host:port", |s| &mut s.expose.port)))
        .child(field(
            "LAN",
            row()
                .grow(1.0)
                .gap(8.0)
                .child(input(&s.expose.lan_port, "expose-lan-port", "same port", |s| &mut s.expose.lan_port))
                .child(
                    ui::button("expose-add", P.accent)
                        .h(32.0)
                        .radius(16.0)
                        .px(12.0)
                        .gap(6.0)
                        .hover_fill(P.accent.alpha(0.85))
                        .child(icon("check", 13.0).color(P.ink))
                        .child(ui::small("Expose", P.ink))
                        .on_press(|s: &mut NetworkPanel| s.expose()),
                ),
        ))
}

/// Tailscale's switch and state.
fn tailscale_tile(ts: &tailscale::State) -> El {
    let up = ts.up();
    let status_color = if ts.needs_login() { P.warn_text } else { P.text_dim };
    ui::tile().padding(10.0).child(
        row()
            .w_full()
            .center_y()
            .gap(12.0)
            .child(ui::badge("tailscale", 34.0, up))
            // Its name opens its own panel, with a way back here; the hover fill reaches a little
            // past the words.
            .child(
                ui::button("tailscale-open", rune::Color::TRANSPARENT)
                    .grow(1.0)
                    .shrink()
                    .h(38.0)
                    .ml(-6.0)
                    .px(6.0)
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(1.0)
                            .child(row().center_y().gap(2.0).child(text("Tailscale").font(theme::STRONG).color(P.text)).child(icon("chevron-right", 14.0).color(P.text_dim)))
                            .child(ui::small(ts.summary(), status_color)),
                    )
                    .on_press(|s: &mut NetworkPanel| s.host.swap(Kind::Tailscale)),
            )
            .child(ui::switch("tailscale", up, move |_: &mut NetworkPanel| {
                crate::runtime::detach(async move {
                    let _ = tailscale::run_command(tailscale::up_args(!up)).await;
                })
            })),
    )
}

/// A network in range: saved or open ones connect straight away, a new secured one asks for its
/// password first, in a field that unfolds under it.
fn other(s: &NetworkPanel, network: &Network) -> El {
    let ssid = network.ssid.clone();
    let note = if s.connecting.as_deref() == Some(&ssid) {
        Some(("Connecting…", P.text_dim))
    } else if s.failed.as_deref() == Some(&ssid) {
        Some(("Failed", P.warn_text))
    } else if network.known {
        Some(("Saved", P.text_dim))
    } else {
        None
    };
    let mut trailing = Vec::new();
    if let Some((note, color)) = note {
        trailing.push(text(note).font(theme::TINY).color(color));
    }
    if network.secured {
        trailing.push(icon("lock", 14.0).color(P.text_dim));
    }
    let asks = network.secured && !network.known;
    let picked = ssid.clone();
    let row_el = ui::list_row(format!("net-{ssid}"), Some(network.icon()), ssid.clone(), trailing).on_press(move |s: &mut NetworkPanel, tx: &mut Tx| {
        if asks {
            s.ask(picked.clone(), tx);
        } else {
            s.connect(picked.clone(), None);
        }
    });
    let mut column = col().key(format!("netcol-{ssid}")).w_full().child(row_el);
    if s.asking.as_deref() == Some(&ssid) {
        let field = text_input(&s.password, theme::BODY)
            .key("password")
            .label("Password")
            .single_line()
            .grow(1.0)
            .h(32.0)
            .px(10.0)
            // The line starts at the field's top: padding centres it in the field's height.
            .py(((32.0 - theme::BODY.line_px()) / 2.0).max(0.0))
            .radius(9.0)
            .fill(P.fill)
            .color(P.text)
            .placeholder("Password", P.text_faint)
            .on_edit(|s: &mut NetworkPanel| &mut s.password)
            .on_submit(|s: &mut NetworkPanel, _: &mut Tx| s.submit());
        let join = ui::button("join", P.accent)
            .size(32.0, 32.0)
            .px(0.0)
            .radius(9.0)
            .center()
            .hover_fill(P.accent.alpha(0.85))
            .child(icon("check", 16.0).color(P.ink))
            .on_press(|s: &mut NetworkPanel| s.submit());
        column = column.child(
            row()
                .key("asking")
                .w_full()
                .center_y()
                .gap(8.0)
                .pl(40.0)
                .pr(10.0)
                .pt(4.0)
                .pb(8.0)
                .transition(rune::Transition::offset(0.0, -4.0).combined(rune::Transition::opacity()))
                .child(field)
                .child(join),
        );
    }
    column
}

fn wired(link: &Wired) -> El {
    let status = if link.connected {
        match link.speed_mbps {
            Some(s) if s >= 1000 => format!("Connected · {} Gb/s", s as f32 / 1000.0),
            Some(s) => format!("Connected · {s} Mb/s"),
            None => "Connected".into(),
        }
    } else if link.has_link {
        "Not connected".into()
    } else {
        "Cable unplugged".into()
    };
    let mut tile = ui::tile().key(format!("wired-{}", link.interface)).child(ui::titled("ethernet", link.connected, "Wired", status));
    if link.connected {
        tile = tile.child(details(link.ip.clone(), link.interface.clone()));
    }
    tile
}

/// The address and something more under a connected link.
fn details(ip: Option<String>, extra: String) -> El {
    row().gap(16.0).pl(46.0).children(ip.map(ui::mono)).child(ui::mono(extra))
}

fn connected(network: &Network, ip: Option<&str>, interface: &str) -> El {
    let mut status = vec!["Connected".to_string()];
    status.extend(network.band().map(str::to_string));
    if network.secured {
        status.push("Secured".into());
    }
    let interface = interface.to_string();
    ui::tile()
        .key("wifi-current")
        .child(ui::titled(network.icon(), true, network.ssid.clone(), status.join(" · ")).child(
            ui::pill("disconnect", "Disconnect").on_press(move |_: &mut NetworkPanel| crate::runtime::detach(network::disconnect(interface.clone()))),
        ))
        .child(details(ip.map(str::to_string), format!("Signal {}%", network.strength)))
}

