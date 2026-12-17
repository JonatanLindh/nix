//! Pinned hosts on the bar (`services::hosts`): a pill each, between the clock and the status
//! icons, and the panel a pill opens.
//!
//! A pill is the host's icon, bright while it's online and faint while not, with the phone's
//! battery beside it and a spinner while the shell wakes it or sends to it. Click opens its
//! panel under it; right click does the obvious thing (wake a sleeping host, a terminal on an
//! awake one, ping the phone); files dropped on it are sent there.

use rune::{El, Tx, col, el, row, text};

use crate::bar::Bar;
use crate::icons::icon;
use crate::panel::{self, Kind, Panel, Side};
use crate::runtime::detach;
use crate::services::hosts::{self, Busy, Live};
use crate::theme::{self, P};
use crate::ui;

pub const WIDTH: f32 = 340.0;

/// The pills, or nothing when no host is pinned (or only this one).
pub fn pills(s: &Bar) -> Option<El> {
    let shown: Vec<&'static hosts::Host> = s.hosts.shown().collect();
    if shown.is_empty() {
        return None;
    }
    // A divider before the status icons, as before caffeine.
    let divider = el().ml(4.0).mr(4.0).w(1.0).h(16.0).fill(P.bar_divider);
    Some(row().key("hosts").center_y().gap(2.0).children(shown.into_iter().map(|h| pill(s, h))).child(divider))
}

fn pill(s: &Bar, h: &'static hosts::Host) -> El {
    let live = &s.hosts;
    let up = live.online(h) || live.connected(h);
    let busy = live.busy.get(&h.name);
    let open = s.panel == Some(Kind::Host) && s.host_open.as_deref() == Some(h.name.as_str());
    let dropping = s.host_drop.as_deref() == Some(h.name.as_str());
    let rest = if dropping {
        P.accent.alpha(0.32)
    } else if busy.is_some() {
        P.accent.alpha(0.16)
    } else {
        ui::rest(open)
    };
    let color = if busy.is_some() {
        P.accent
    } else if up {
        P.text
    } else {
        P.text.alpha(0.4)
    };
    let battery = live.phone(h).filter(|p| p.reachable).and_then(|p| p.battery).map(|(percent, charging)| {
        let low = percent <= 20 && !charging;
        text(format!("{percent}%")).key(format!("host-{}-battery", h.name)).font(theme::SMALL).color(if low { P.warn_text } else { P.text.alpha(0.8) })
    });
    let spinner = busy.map(|_| icon("refresh", 11.0).color(P.accent).key(format!("host-{}-spin", h.name)).looping(rune::LoopSpec::rotation(1.0)));
    let failed = (live.failed.contains_key(&h.name) && busy.is_none()).then(|| {
        el().key(format!("host-{}-failed", h.name)).absolute(18.0, 3.0).size(7.0, 7.0).radius(3.5).fill(P.warn).transition(rune::Transition::scale(0.3).combined(rune::Transition::opacity()))
    });
    let name = h.name.clone();
    let (quick, dropped, hover, layout) = (name.clone(), name.clone(), name.clone(), name.clone());
    ui::button(format!("host-{name}"), rest)
        .px(7.0)
        .gap(5.0)
        .child(icon(h.icon(), 16.0).color(color).key(format!("host-{name}-icon")))
        .children(battery)
        .children(spinner)
        .children(failed)
        .on_layout_tx(move |s: &mut Bar, rect, tx: &mut Tx| {
            s.host_x.insert(layout.clone(), rect[0]);
            tx.live_only();
        })
        .on_press(move |s: &mut Bar| s.host_panel(name.clone()))
        .on_secondary_press(move |_: &mut Bar, _, _: &mut Tx| quick_action(&quick))
        .on_drop_files(move |s: &mut Bar, paths: &[std::path::PathBuf], _| {
            s.host_drop = None;
            let files = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            detach(hosts::send(dropped.clone(), files));
        })
        .on_drop_hover(move |s: &mut Bar, over, _| {
            if over {
                s.host_drop = Some(hover.clone());
            } else if s.host_drop.as_deref() == Some(hover.as_str()) {
                s.host_drop = None;
            }
        })
}

/// Right click: wake a sleeping host, a terminal on an awake one, a ping to the phone.
pub fn quick_action(name: &str) {
    let Some(h) = hosts::find(name) else { return };
    let live = hosts::live();
    if live.busy.contains_key(name) {
        return;
    }
    if h.is_phone() {
        if live.connected(h) {
            detach(hosts::phone(name.to_string(), "ping"));
        }
    } else if live.online(h) {
        hosts::terminal(h);
    } else if h.wake.is_some() {
        detach(hosts::wake(name.to_string()));
    }
}

/// The panel of one host: how it is, and what can be done with it.
pub struct HostPanel {
    pub host: panel::Host<HostPanel>,
    /// The host shown.
    pub selected: String,
    pub live: Live,
    /// The address was just copied.
    copied: bool,
}

impl HostPanel {
    pub fn new() -> Self {
        Self { host: panel::Host::new(Kind::Host, Side::Left), selected: String::new(), live: Live::default(), copied: false }
    }

    /// Shows `name`, under its pill at `x` along the bar.
    pub fn show(&mut self, name: String, x: f32) {
        if self.selected != name {
            self.copied = false;
        }
        self.selected = name;
        if let Some(me) = &self.host.me {
            me.set_align(rune::Align::Start, (x - panel::MARGIN).max(0.0));
        }
        if !self.host.open {
            panel::open(self);
        }
    }

    fn copy(&mut self, value: String) {
        ui::launch(&["wl-copy", "--", &value]);
        self.copied = true;
        let Some(me) = self.host.me.clone() else { return };
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1500));
            me.update(|s, _| s.copied = false);
        });
    }
}

impl Panel for HostPanel {
    fn host(&self) -> &panel::Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut panel::Host<Self> {
        &mut self.host
    }

    fn opening(&mut self) {
        crate::services::tailscale::refresh();
    }

    fn reset(&mut self) {
        self.copied = false;
    }
}

pub fn view(s: &HostPanel, _: &mut rune::Cx<HostPanel>) -> El {
    panel::surface(&s.host, |blur| {
        let card = ui::glass_card(blur);
        let Some(h) = hosts::find(&s.selected) else {
            return card.child(ui::empty("No such host"));
        };
        card.child(body(s, h))
    })
}

fn body(s: &HostPanel, h: &'static hosts::Host) -> El {
    let live = &s.live;
    let phone = live.phone(h);
    let up = live.online(h) || live.connected(h);
    let mut body = col().w_full().gap(10.0);

    // Who it is and how it is, with its Tailscale address to copy.
    let title = phone.map(|p| p.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| h.name.clone());
    let ip = live.peer(h).map(|p| p.node.ip.clone()).filter(|ip| !ip.is_empty());
    let status = match (&ip, live.status(h)) {
        _ if s.copied => "Address copied".to_string(),
        (Some(ip), status) if status == "Online" => format!("Online · {ip}"),
        (_, status) => status,
    };
    let mut who = row().w_full().center_y().gap(8.0).child(row().grow(1.0).shrink().child(ui::titled(h.icon(), up, title, status)));
    if let Some(ip) = ip {
        who = who.child(ui::circle_button("copy-ip", if s.copied { "check" } else { "copy" }).on_press(move |s: &mut HostPanel| s.copy(ip.clone())));
    }
    body = body.child(ui::tile().key("who").child(who));

    if let Some(error) = live.failed.get(&h.name) {
        body = body.child(row().key("error").px(6.0).child(ui::small(error.clone(), P.warn_text)));
    }

    if h.is_phone() {
        body = body.child(phone_tile(s, h).key("phone"));
    }

    let busy = live.busy.get(&h.name);
    let name = h.name.clone();
    let mut actions: Vec<El> = Vec::new();
    if h.is_phone() {
        let connected = live.connected(h);
        let on = |key: &str, glyph: &str, label: &str, action: &'static str| {
            let name = name.clone();
            action_button(key, glyph, label, connected).on_press(move |_: &mut HostPanel| detach(hosts::phone(name.clone(), action)))
        };
        actions.push(on("ping", "bell", "Ping", "ping"));
        actions.push(on("clipboard", "copy", "Send clipboard", "clipboard"));
        actions.push(on("browse", "folder", "Browse files", "browse"));
        actions.push(on("ring", "volume", "Find phone", "ring"));
        actions.push(action_button("sms", "send", "Messages", true).on_press(|s: &mut HostPanel| {
            ui::launch(&["uwsm-app", "--", "kdeconnect-sms"]);
            panel::close(s);
        }));
    } else {
        if h.wake.is_some() {
            let waking = busy == Some(&Busy::Waking);
            let label = if waking { "Waking…" } else { "Wake" };
            let wake = name.clone();
            actions.push(action_button("wake", "power", label, !up && busy.is_none()).on_press(move |_: &mut HostPanel| detach(hosts::wake(wake.clone()))));
        }
        actions.push(action_button("terminal", "terminal", "Terminal", up).on_press(move |s: &mut HostPanel| {
            hosts::terminal(h);
            panel::close(s);
        }));
        actions.push(action_button("files", "folder", "Files", up).on_press(move |s: &mut HostPanel| {
            hosts::files(h);
            panel::close(s);
        }));
    }
    body = body.child(grid(actions).key(format!("actions-{}", h.name)));

    let hint = if h.is_phone() {
        "Drop files on its bar icon to send them to the phone"
    } else if h.wake.is_some() {
        "Drop files on its bar icon to wake it and send them"
    } else {
        "Drop files on its bar icon to send them by Taildrop"
    };
    body.child(row().key("hint").w_full().px(6.0).child(ui::small(hint, P.text_faint)))
}

/// The phone's KDE Connect side: battery and signal, or why there's none.
fn phone_tile(s: &HostPanel, h: &'static hosts::Host) -> El {
    let Some(phone) = s.live.phone(h) else {
        return ui::tile().child(ui::small("KDE Connect doesn't know this phone (is kdeconnectd running?)", P.text_dim));
    };
    if !phone.paired {
        let line = if phone.pair_requested { "Accept the pairing request on the phone" } else { "Not paired with KDE Connect" };
        let name = h.name.clone();
        return ui::tile().child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(row().grow(1.0).shrink().child(ui::small(line, P.text_dim)))
                .children((!phone.pair_requested && phone.reachable).then(|| ui::pill("pair", "Pair").on_press(move |_: &mut HostPanel| detach(hosts::phone(name.clone(), "pair"))))),
        );
    }
    if !phone.reachable {
        return ui::tile().child(ui::small("Not connected over KDE Connect", P.text_dim));
    }
    let mut line = row().w_full().center_y().gap(14.0);
    if let Some((percent, charging)) = phone.battery {
        let color = if percent <= 20 && !charging { P.warn_text } else { P.text };
        line = line.child(
            row()
                .center_y()
                .gap(6.0)
                .child(battery_glyph(percent, charging))
                .child(text(format!("{percent}%")).font(theme::BODY).color(color))
                .children(charging.then(|| ui::small("charging", P.text_dim))),
        );
    }
    if let Some((kind, bars)) = &phone.signal {
        line = line.child(row().center_y().gap(6.0).child(signal_bars(*bars)).child(ui::small(kind.clone(), P.text_dim)));
    }
    ui::tile().child(line)
}

/// A small battery, filled to `percent`.
fn battery_glyph(percent: i32, charging: bool) -> El {
    let faint = P.text.alpha(0.5);
    let fill = if charging {
        P.online
    } else if percent <= 20 {
        P.warn
    } else {
        P.text
    };
    let level = (14.0 * percent.clamp(0, 100) as f32 / 100.0).round().max(2.0);
    el().size(21.0, 10.0)
        .child(el().absolute(0.0, 0.0).size(18.0, 10.0).radius(3.0).border(1.0, faint))
        .child(el().absolute(2.0, 2.0).size(level, 6.0).radius(1.5).fill(fill))
        .child(el().absolute(19.0, 3.0).size(2.0, 4.0).radius(1.0).fill(faint))
}

/// Four bars, `lit` of them bright.
fn signal_bars(lit: i32) -> El {
    row().h(12.0).gap(2.0).children((1..=4).map(|i| {
        let h = 3.0 + 3.0 * (i - 1) as f32;
        col().h(12.0).justify_end().child(el().w(3.0).h(h).radius(1.0).fill(if i <= lit { P.text } else { P.text.alpha(0.25) }))
    }))
}

/// A big button with an icon over its label; dimmed and inert while it can't be used.
fn action_button(key: &str, glyph: &str, label: &str, enabled: bool) -> El {
    let b = ui::button(format!("action-{key}"), P.fill)
        .grow(1.0)
        .h(44.0)
        .radius(12.0)
        .px(12.0)
        .gap(10.0)
        .child(icon(glyph, 16.0).color(P.text))
        .child(row().grow(1.0).shrink().child(text(label.to_string()).font(theme::BODY).color(P.text).truncate()));
    if enabled { b } else { b.opacity(0.4).inert() }
}

/// Buttons two to a row.
fn grid(mut buttons: Vec<El>) -> El {
    let mut rows = Vec::new();
    while !buttons.is_empty() {
        let rest = buttons.split_off(buttons.len().min(2));
        let mut line = row().w_full().gap(8.0);
        let lone = buttons.len() == 1;
        for b in buttons {
            line = line.child(b);
        }
        if lone {
            // Keeps a lone button half wide.
            line = line.child(el().grow(1.0).px(12.0));
        }
        rows.push(line);
        buttons = rest;
    }
    col().w_full().gap(8.0).children(rows)
}
