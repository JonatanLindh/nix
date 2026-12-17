//! The Tailscale panel: the switch, this device, the exit node, what's served or funnelled (and
//! adding to it), and the other devices. Opened from the network panel (with a way back), the
//! bar's funnel icon, or `shell msg tailscale`. Clicking an address or URL copies it.

use std::time::Duration;

use rune::{Color, El, TextEdit, Tx, col, el, row, text, text_input};

use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::tailscale::{self, FUNNEL_PORTS, Peer, Serve};
use crate::theme::{self, P};
use crate::ui;

/// How long a copied value's row says "Copied".
const COPIED_FOR: Duration = Duration::from_millis(1500);
/// Devices listed, at most.
const PEERS: usize = 8;

pub struct TailscalePanel {
    pub host: Host<TailscalePanel>,
    pub ts: tailscale::State,
    /// The last command's failure.
    error: Option<String>,
    /// The form for a new entry is open.
    adding: bool,
    new_port: &'static str,
    /// Public is always an explicit choice.
    new_public: bool,
    target: TextEdit,
    path: TextEdit,
    exit_open: bool,
    /// Value most recently copied, and which copy it was (for the reset).
    copied: Option<(String, u64)>,
    copies: u64,
}

impl TailscalePanel {
    pub fn new() -> Self {
        Self {
            host: Host::new(Kind::Tailscale, Side::Right),
            ts: tailscale::State::default(),
            error: None,
            adding: false,
            new_port: FUNNEL_PORTS[0],
            new_public: false,
            target: TextEdit::new(""),
            path: TextEdit::new(""),
            exit_open: false,
            copied: None,
            copies: 0,
        }
    }

    /// Runs `tailscale <args>`, showing its error if it fails.
    fn run(&mut self, args: Vec<String>) {
        self.error = None;
        let Some(me) = self.host.me.clone() else { return };
        crate::runtime::detach(async move {
            let result = tailscale::run_command(args).await;
            me.update(move |s, _| s.error = result.err());
        });
    }

    fn copy(&mut self, value: String) {
        ui::launch(&["wl-copy", "--", &value]);
        self.copies += 1;
        let copy = self.copies;
        self.copied = Some((value, copy));
        let Some(me) = self.host.me.clone() else { return };
        std::thread::spawn(move || {
            std::thread::sleep(COPIED_FOR);
            me.update(move |s, _| {
                if s.copied.as_ref().is_some_and(|(_, c)| *c == copy) {
                    s.copied = None;
                }
            });
        });
    }

    fn was_copied(&self, value: &str) -> bool {
        self.copied.as_ref().is_some_and(|(t, _)| t == value)
    }

    fn set_adding(&mut self, adding: bool, tx: &mut Tx) {
        self.adding = adding;
        if adding {
            self.new_port = FUNNEL_PORTS[0];
            self.new_public = false;
            self.target = TextEdit::new("");
            self.path = TextEdit::new("");
            tx.focus_when_shown("serve-target", false);
        }
    }

    fn submit(&mut self) {
        let target = self.target.text.trim().to_string();
        if target.is_empty() {
            return;
        }
        let path = self.path.text.trim().to_string();
        let path = if path.is_empty() { "/".into() } else { path };
        let args = tailscale::serve_args(self.new_port, &target, self.new_public, &path);
        self.adding = false;
        self.run(args);
    }
}

impl Panel for TailscalePanel {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    fn opening(&mut self) {
        // State is pushed, so this is only for a fresh look.
        tailscale::refresh();
    }

    fn reset(&mut self) {
        self.error = None;
        self.adding = false;
        self.exit_open = false;
    }
}

pub fn view(s: &TailscalePanel, _: &mut rune::Cx<TailscalePanel>) -> El {
    panel::surface(&s.host, |blur| {
        let ts = &s.ts;
        let mut header = panel::header_with_back(&s.host, "Tailscale");
        if ts.available {
            let up = ts.up();
            header = header.child(ui::switch("tailscale", up, move |s: &mut TailscalePanel| s.run(tailscale::up_args(!up))));
        }
        let footer = row().w_full().child(ui::footer_link("tailscale-admin", "Admin console…").on_press(|s: &mut TailscalePanel| {
            ui::launch(&["xdg-open", "https://login.tailscale.com/admin/machines"]);
            panel::close(s);
        }));
        ui::glass_card(blur).child(header).child(body(s)).child(ui::footer_divider()).child(footer)
    })
}

fn body(s: &TailscalePanel) -> El {
    let ts = &s.ts;
    let mut body = col().w_full().gap(10.0);
    if let Some(error) = &s.error {
        body = body.child(row().px(6.0).child(ui::small(error.clone(), P.warn_text)));
    }
    if !ts.up() {
        return body.child(row().w_full().center().py(18.0).px(6.0).child(text(ts.down_reason()).font(theme::BODY).color(P.text_dim)));
    }

    if let Some(me) = &ts.me {
        let copied = s.was_copied(&me.ip);
        let ip = me.ip.clone();
        body = body.child(
            ui::tile().child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.0)
                    .child(ui::badge("tailscale", 34.0, true))
                    .child(
                        col()
                            .grow(1.0)
                            .shrink()
                            .gap(2.0)
                            .child(
                                row()
                                    .gap(4.0)
                                    .center_y()
                                    .child(text(me.name.clone()).font(theme::STRONG).color(P.text).truncate())
                                    .child(ui::small("· this device", P.text.alpha(0.6))),
                            )
                            .child(if copied { ui::small("Copied", P.accent) } else { mono(me.ip.clone(), P.text.alpha(0.75)) }),
                    )
                    .child(ui::circle_button("copy-ip", if copied { "check" } else { "copy" }).on_press(move |s: &mut TailscalePanel| s.copy(ip.clone()))),
            ),
        );
    }

    let exits: Vec<Peer> = ts.exit_options().cloned().collect();
    if !exits.is_empty() {
        body = body.child(ui::section("Exit node")).child(exit_picker(s, exits, ts.exit_node().is_some()));
    }

    let adding = s.adding;
    body = body.child(
        row()
            .w_full()
            .center_y()
            .child(row().grow(1.0).child(ui::section("Serving")))
            .child(
                ui::button("add", if adding { P.fill_active } else { P.fill })
                    .h(24.0)
                    .radius(12.0)
                    .px(12.0)
                    .child(ui::small(if adding { "Cancel" } else { "+ Add" }, P.text))
                    .on_press(move |s: &mut TailscalePanel, tx: &mut Tx| s.set_adding(!adding, tx)),
            ),
    );
    if !ts.serves.is_empty() {
        body = body.child(col().w_full().gap(2.0).children(ts.serves.iter().enumerate().map(|(i, serve)| serve_row(s, i, serve))));
    } else if !adding {
        body = body.child(row().pl(10.0).child(ui::small("Nothing served", P.text_faint)));
    }
    if adding {
        body = body.child(add_form(s));
    }

    if !ts.peers.is_empty() {
        body = body.child(ui::section("Devices")).child(col().w_full().gap(2.0).children(ts.peers.iter().take(PEERS).map(|p| peer_row(s, p))));
    }
    body
}

/// The exit node in use, unfolding into the choices: none, or a device offering to be one.
/// Offline ones can't be picked. Stays open after a pick, so neighbouring ones can be tried in
/// turn.
fn exit_picker(s: &TailscalePanel, exits: Vec<Peer>, routing: bool) -> El {
    let current = exits.iter().position(|p| p.exit_active).map_or(0, |i| i + 1);
    let mut choices = vec![("None".to_string(), "Direct", None, true)];
    choices.extend(exits.iter().map(|p| (p.node.name.clone(), if p.online { "Online" } else { "Offline" }, Some(p.node.ip.clone()), p.online)));
    let open = s.exit_open;
    let head = ui::button("exit-head", if open { P.fill_active } else { P.fill })
        .w_full()
        .h(38.0)
        .radius(12.0)
        .px(12.0)
        .gap(10.0)
        .child(row().grow(1.0).shrink().child(text(choices[current].0.clone()).font(theme::BODY).color(P.text).truncate()))
        .children(routing.then(|| ui::small("Routing all traffic", P.text_dim)))
        .child(icon(if open { "chevron-down" } else { "chevron-right" }, 13.0).color(P.text_dim))
        .on_press(|s: &mut TailscalePanel| s.exit_open = !s.exit_open);
    let mut picker = col().key("exit").w_full().gap(4.0).child(head);
    if open {
        let options = col()
            .key("exit-options")
            .w_full()
            .gap(2.0)
            .padding(4.0)
            .radius(14.0)
            .fill(P.white.alpha(0.06))
            .border(1.0, P.glass_border)
            .transition(rune::Transition::offset(0.0, -4.0).combined(rune::Transition::opacity()))
            .children(choices.into_iter().enumerate().map(|(i, (name, note, ip, enabled))| {
                let mut option = ui::button(format!("exit-{i}"), Color::TRANSPARENT)
                    .w_full()
                    .h(34.0)
                    .radius(9.0)
                    .px(10.0)
                    .gap(10.0)
                    .child(icon("check", 16.0).color(if i == current { P.accent } else { Color::TRANSPARENT }))
                    .child(row().grow(1.0).shrink().child(text(name).font(theme::BODY).color(P.text).truncate()))
                    .child(text(note).font(theme::TINY).color(P.text_faint));
                if enabled {
                    option = option.on_press(move |s: &mut TailscalePanel| s.run(tailscale::exit_node_args(ip.as_deref())));
                } else {
                    option = option.opacity(0.45).inert();
                }
                option
            }));
        picker = picker.child(options);
    }
    picker
}

/// Something served: click copies its URL; the chip flips it between the tailnet and the
/// internet; the cross takes it down.
fn serve_row(s: &TailscalePanel, i: usize, serve: &Serve) -> El {
    let words = if s.was_copied(&serve.url) {
        ui::small("Copied", P.accent)
    } else {
        let path = if serve.path == "/" { "" } else { &serve.path };
        row()
            .child(mono(format!(":{}{path} ", serve.port), P.text))
            .child(mono("→ ".to_string(), P.text.alpha(0.5)))
            .child(mono(tailscale::short_target(&serve.target).to_string(), P.text))
    };
    let public_text = theme::srgb(0xffc58a, 1.0);
    let flip = serve.clone();
    let chip = ui::button(format!("serve-who-{i}"), if serve.funnel { P.mic.alpha(0.28) } else { P.fill_hover })
        .h(22.0)
        .radius(11.0)
        .px(9.0)
        .child(text(if serve.funnel { "Public" } else { "Tailnet" }).font(theme::TINY).color(if serve.funnel { public_text } else { P.text }))
        .on_press(move |s: &mut TailscalePanel| s.run(tailscale::serve_args(&flip.port, &flip.target, !flip.funnel, &flip.path)));
    let remove = serve.clone();
    let close = ui::button(format!("serve-off-{i}"), Color::TRANSPARENT)
        .size(24.0, 24.0)
        .px(0.0)
        .radius(12.0)
        .center()
        .child(icon("close", 12.0).color(P.text))
        .on_press(move |s: &mut TailscalePanel| s.run(tailscale::remove_args(&remove)));
    let url = serve.url.clone();
    ui::button(format!("serve-{i}"), Color::TRANSPARENT)
        .w_full()
        .h(40.0)
        .radius(10.0)
        .px(8.0)
        .gap(8.0)
        .child(row().grow(1.0).shrink().clip_rounded(0.0).child(words))
        .child(chip)
        .child(close)
        .on_press(move |s: &mut TailscalePanel| s.copy(url.clone()))
}

/// A new entry: port, what to serve, at which path, and to whom.
fn add_form(s: &TailscalePanel) -> El {
    let port = FUNNEL_PORTS.iter().position(|p| *p == s.new_port).unwrap_or(0);
    let field = |name: &'static str, control: El| {
        row().w_full().center_y().gap(12.0).child(el().w(36.0).child(ui::small(name, P.text_dim))).child(row().grow(1.0).shrink().child(control))
    };
    let input = |edit: &TextEdit, key: &'static str, placeholder: &'static str, field: fn(&mut TailscalePanel) -> &mut TextEdit| {
        text_input(edit, theme::BODY)
            .key(key)
            .label(placeholder)
            .single_line()
            .grow(1.0)
            .h(32.0)
            .px(10.0)
            // The line starts at the field's top: padding centres it in the field's height.
            .py(((32.0 - theme::BODY.line_px()) / 2.0).max(0.0))
            .radius(9.0)
            .fill(P.fill)
            .color(P.text)
            .placeholder(placeholder, P.text_faint)
            .on_edit(field)
            .on_submit(|s: &mut TailscalePanel, _: &mut Tx| s.submit())
    };
    ui::tile()
        .key("add-form")
        .gap(8.0)
        .transition(rune::Transition::offset(0.0, -4.0).combined(rune::Transition::opacity()))
        .child(field("Port", segmented("port", &FUNNEL_PORTS, port, |s: &mut TailscalePanel, i| s.new_port = FUNNEL_PORTS[i])))
        .child(field("To", input(&s.target, "serve-target", "3000, localhost:8080, /some/dir", |s| &mut s.target)))
        .child(field("Path", input(&s.path, "serve-path", "/", |s| &mut s.path)))
        .child(field(
            "Who",
            row()
                .grow(1.0)
                .gap(8.0)
                .child(row().grow(1.0).child(segmented("who", &["Tailnet", "Public"], usize::from(s.new_public), |s: &mut TailscalePanel, i| s.new_public = i == 1)))
                .child(
                    ui::button("add-serve", P.accent)
                        .h(32.0)
                        .radius(16.0)
                        .px(12.0)
                        .gap(6.0)
                        .hover_fill(P.accent.alpha(0.85))
                        .child(icon("check", 13.0).color(P.ink))
                        .child(ui::small("Add", P.ink))
                        .on_press(|s: &mut TailscalePanel| s.submit()),
                ),
        ))
}

/// Another device: click copies its Tailscale address (the 100.x one it shows), which works
/// where MagicDNS doesn't. Keyed by that address too: devices shared to you can share a name.
fn peer_row(s: &TailscalePanel, peer: &Peer) -> El {
    let end = if s.was_copied(&peer.node.ip) {
        ui::small("Copied", P.accent)
    } else if peer.online {
        mono(peer.node.ip.clone(), P.text.alpha(0.6))
    } else {
        ui::small("offline", P.text.alpha(0.6))
    };
    let ip = peer.node.ip.clone();
    ui::button(format!("peer-{}", peer.node.ip), Color::TRANSPARENT)
        .w_full()
        .h(40.0)
        .radius(10.0)
        .px(10.0)
        .gap(12.0)
        .child(el().size(8.0, 8.0).radius(4.0).fill(if peer.online { P.online } else { P.text.alpha(0.3) }))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .child(text(peer.node.name.clone()).font(theme::BODY).color(if peer.online { P.text } else { P.text.alpha(0.55) }).truncate()),
        )
        .child(end)
        .on_press(move |s: &mut TailscalePanel| s.copy(ip.clone()))
}

/// Small monospace text, for addresses and ports.
fn mono(value: String, color: Color) -> El {
    text(value).font(theme::MONO).color(color)
}

/// One of `options`, picked with a click; the lit segment glides to the one picked.
fn segmented(key: &'static str, options: &[&str], current: usize, pick: fn(&mut TailscalePanel, usize)) -> El {
    row().key(key).grow(1.0).h(32.0).padding(3.0).gap(2.0).radius(12.0).fill(P.fill).children(options.iter().enumerate().map(|(i, option)| {
        let on = i == current;
        let lit = on.then(|| {
            el().key(format!("{key}-lit"))
                .matched(format!("{key}-lit"))
                .matched_in_place()
                .matched_motion(theme::GLIDE)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(9.0)
                .fill(P.fill_active)
        });
        let segment = ui::button(format!("{key}-{i}"), Color::TRANSPARENT)
            .grow(1.0)
            .h(26.0)
            .radius(9.0)
            .px(6.0)
            .center()
            .children(lit)
            .child(ui::small(option.to_string(), if on { P.white } else { P.text_dim }).key(format!("{key}-{i}-label")));
        // The picked one takes no clicks, so it keeps its fill under the pointer.
        if on { segment.hover_fill(Color::TRANSPARENT).press_fill(Color::TRANSPARENT).inert() } else { segment.on_press(move |s: &mut TailscalePanel| pick(s, i)) }
    }))
}
