//! The Bluetooth panel, opened from the bar's Bluetooth icon: connected devices with their
//! battery, the paired ones to connect to, and a scan for new ones nearby to pair.

use std::collections::HashSet;

use bluer::Address;
use rune::{El, col, el, row, text};

use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::bluetooth::{self, Device, Scan};
use crate::theme::{self, P};
use crate::ui;

pub struct BluetoothPanel {
    pub host: Host<BluetoothPanel>,
    /// `None` while there's no adapter.
    pub state: Option<bluetooth::State>,
    /// Our scan, while one runs; it stops when the panel closes.
    scan: Option<Scan>,
    connecting: HashSet<Address>,
    pairing: HashSet<Address>,
    /// What the switch was last set to, shown until the adapter gets there (or fails to).
    switching: Option<bool>,
}

impl BluetoothPanel {
    pub fn new() -> Self {
        Self { host: Host::new(Kind::Bluetooth, Side::Right), state: None, scan: None, connecting: HashSet::new(), pairing: HashSet::new(), switching: None }
    }

    pub fn set_state(&mut self, state: Option<bluetooth::State>) {
        if state.as_ref().map(|s| s.powered) == self.switching {
            self.switching = None;
        }
        self.state = state;
    }

    fn switch(&mut self, on: bool) {
        // One change at a time: a press while it switches would race it.
        if self.switching.is_some() {
            return;
        }
        self.switching = Some(on);
        let action = async move {
            if bluetooth::set_powered(on).await.is_ok() {
                // The new state is on its way; don't show the old one in between.
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
        };
        self.after(action, |s| s.switching = None);
    }

    fn toggle_scan(&mut self) {
        let scanning = self.state.as_ref().is_some_and(|s| s.discovering);
        self.scan = if scanning { None } else { Some(bluetooth::scan()) };
    }

    fn connect(&mut self, address: Address) {
        if self.connecting.insert(address) {
            self.after(bluetooth::connect(address), move |s| {
                s.connecting.remove(&address);
            });
        }
    }

    fn pair(&mut self, address: Address) {
        if self.pairing.insert(address) {
            self.after(bluetooth::pair(address), move |s| {
                s.pairing.remove(&address);
            });
        }
    }

    /// Runs `action`, then `done` on the panel.
    fn after(&self, action: impl Future + Send + 'static, done: impl FnOnce(&mut Self) + Send + 'static) {
        let Some(me) = self.host.me.clone() else { return };
        crate::runtime::detach(async move {
            action.await;
            me.update(move |s, _| done(s));
        });
    }
}

impl Panel for BluetoothPanel {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    fn reset(&mut self) {
        self.scan = None;
    }
}

/// The dim note at the end of a row ("Pair", "Connecting…").
fn note(label: &str) -> El {
    ui::small(label, P.text.alpha(0.62))
}

pub fn view(s: &BluetoothPanel, _: &mut rune::Cx<BluetoothPanel>) -> El {
    panel::surface(&s.host, |blur| {
        let mut header = ui::header("Bluetooth");
        if let Some(state) = &s.state {
            let on = s.switching.unwrap_or(state.powered);
            header = header.child(ui::switch("bluetooth", on, move |s: &mut BluetoothPanel| s.switch(!on)));
        }
        let body = match &s.state {
            Some(state) if state.powered => body(s, state),
            Some(_) if s.switching == Some(true) => ui::empty("Switching on…"),
            Some(_) => ui::empty("Bluetooth is off"),
            None => ui::empty("No Bluetooth adapter"),
        };
        ui::glass_card(blur).child(header).child(body).child(ui::footer_divider()).child(
            row().w_full().child(ui::footer_link("bluetooth-settings", "Bluetooth settings…").on_press(|s: &mut BluetoothPanel| {
                ui::launch(&["blueman-manager"]);
                panel::close(s);
            })),
        )
    })
}

fn body(s: &BluetoothPanel, state: &bluetooth::State) -> El {
    let mut body = col().w_full().gap(10.0);
    let connected: Vec<_> = state.devices.iter().filter(|d| d.connected).collect();
    if !connected.is_empty() {
        body = body.child(col().w_full().gap(8.0).children(connected.into_iter().map(connected_tile)));
    }

    let paired: Vec<_> = state.devices.iter().filter(|d| !d.connected && d.paired).collect();
    if !paired.is_empty() {
        let list = col().w_full().gap(2.0).children(paired.into_iter().map(|device| {
            let address = device.address;
            let trailing = s.connecting.contains(&address).then(|| note("Connecting…"));
            device_row(device, trailing, false).on_press(move |s: &mut BluetoothPanel| s.connect(address))
        }));
        body = body.child(ui::section("Paired")).child(list);
    }

    let scanning = state.discovering;
    body = body.child(row().w_full().center_y().child(row().grow(1.0).child(ui::section("Nearby"))).child(scan_button(scanning)));
    if scanning {
        let list = col().w_full().gap(2.0).children(state.devices.iter().filter(|d| !d.connected && !d.paired).map(|device| {
            let address = device.address;
            let pairing = s.pairing.contains(&address);
            device_row(device, Some(note(if pairing { "Pairing…" } else { "Pair" })), pairing)
                .on_press(move |s: &mut BluetoothPanel| s.pair(address))
        }));
        body = body.child(list);
    }
    body
}

/// A connected device: its name, battery and a way to disconnect.
fn connected_tile(device: &Device) -> El {
    let detail = match device.battery {
        Some(percent) => format!("{percent}% · Connected"),
        None => "Connected".into(),
    };
    let status = row().center_y().gap(6.0).children(device.battery.map(battery_glyph)).child(ui::small(detail, P.text_dim));
    let address = device.address;
    row()
        .key(format!("bt-on-{address}"))
        .w_full()
        .h(54.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(16.0)
        .fill(P.fill)
        .child(ui::badge(device.icon, 34.0, true))
        .child(col().grow(1.0).shrink().gap(2.0).child(text(device.name.clone()).font(theme::STRONG).color(P.text).truncate()).child(status))
        .child(ui::pill(&format!("disconnect-{address}"), "Disconnect").on_press(move |_: &mut BluetoothPanel| crate::runtime::detach(bluetooth::disconnect(address))))
}

/// A device in a list, its icon in a circle, with a note at the end.
fn device_row(device: &Device, trailing: Option<El>, dimmed: bool) -> El {
    let row_el = ui::button(format!("bt-{}", device.address), rune::Color::TRANSPARENT)
        .w_full()
        .h(40.0)
        .radius(10.0)
        .px(10.0)
        .gap(12.0)
        .child(ui::badge(device.icon, 28.0, false))
        .child(row().grow(1.0).shrink().child(text(device.name.clone()).font(theme::BODY).color(P.text).truncate()))
        .children(trailing);
    if dimmed { row_el.opacity(0.45) } else { row_el }
}

/// The scan toggle: "Stop" while it scans, as a press then stops it.
fn scan_button(scanning: bool) -> El {
    ui::scan_button("scan", if scanning { "Stop" } else { "Scan" }, scanning).on_press(|s: &mut BluetoothPanel| s.toggle_scan())
}

/// A small battery, filled to the charge.
fn battery_glyph(percent: u8) -> El {
    let level = (13.0 * percent as f32 / 100.0).round().max(2.0);
    el().size(20.0, 10.0)
        .child(el().absolute(0.0, 0.0).size(17.0, 10.0).radius(3.0).border(1.0, P.text_dim))
        .child(el().absolute(2.0, 2.0).size(level, 6.0).radius(1.5).fill(P.text_dim))
        .child(el().absolute(18.0, 3.5).size(2.0, 3.0).radius(1.0).fill(P.text_dim))
}
