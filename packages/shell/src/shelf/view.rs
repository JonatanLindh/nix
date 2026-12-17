//! The shelf's card: the items, the tools for them, the shares' cards and a status line.

use std::collections::HashMap;

use rune::{Color, Cursor, DragItem, El, SystemMaterial, Transition, col, el, row, text};

use super::{MARGIN, Shelf, WIDTH};
use crate::icons::icon;
use crate::services::shelf::{Action, Item, Job, LinkQr, Options, Peer, Qr};
use crate::theme::{self, P};
use crate::ui;

const CARD_RADIUS: f32 = 18.0;

pub fn view(s: &Shelf, _: &mut rune::Cx<Shelf>) -> El {
    // Room for the shadow; at the left, the bar's own inset.
    let surface = col().w_full().pt(theme::PANEL_GAP).pl(theme::BAR_PADDING).pr(MARGIN).pb(MARGIN);
    if !s.card {
        return surface;
    }
    surface.child(card(s))
}

fn card(s: &Shelf) -> El {
    let mut body = col().w_full().gap(2.0).child(header(s));
    if s.items.is_empty() {
        body = body.child(row().w_full().center().py(18.0).px(8.0).child(ui::small("Drop files here from any app", P.text_dim)));
    } else {
        let places = places(&s.items);
        for item in &s.items {
            body = body.child(item_row(item, s.selected.contains(&item.path), places.get(&item.path).cloned()));
        }
        if s.items.len() > 1 {
            body = body.child(drag_all(&s.items));
        }
        body = body.child(tools(s));
    }
    // Outside the items: a share runs on after the shelf is cleared, and stops from here.
    let shares = &s.shares;
    if let Some(job) = shares.wormhole.as_ref().filter(|_| shares.wormhole_card) {
        body = body.child(wormhole_card(job, shares.wormhole_sending, shares.wormhole_copied));
    }
    if let Some(job) = shares.funnel.as_ref().filter(|_| shares.funnel_card) {
        body = body.child(funnel_card(job));
    }
    if let Some(status) = &s.status {
        body = body.child(status_line(&status.text, status.error, !s.busy.is_empty()));
    }

    let enter = Transition::offset(0.0, -10.0).combined(Transition::opacity()).combined(Transition::scale(0.98));
    let mut card = col()
        .key("card")
        .hit()
        .w(WIDTH)
        .padding(8.0)
        .radius(CARD_RADIUS)
        .fill(P.glass)
        .border(1.0, P.glass_border)
        .shadow(10.0, 28.0, P.shadow)
        .transition(enter)
        .on_drop_files(|s: &mut Shelf, paths: &[std::path::PathBuf], _| {
            let paths = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
            s.dropped(None, paths);
        })
        .on_drop_hover(|s: &mut Shelf, over, _| s.drop_hover = over)
        .child(body);
    // "Drop to add" over everything while files hover.
    if s.drop_hover {
        card = card.child(
            row()
                .key("drop-hint")
                .pin(Some(6.0), Some(6.0), Some(6.0), Some(6.0))
                .center()
                .radius(13.0)
                .fill(theme::srgb(0x162428, 0.92))
                .border(1.5, P.accent)
                .transition(Transition::opacity())
                .child(text("Drop to add to the shelf").font(theme::BODY).color(P.text)),
        );
    }
    // Blurred while shown; the hiding frame drops the blur (see `Shelf::hide`).
    if s.shown.is_some() { card.system_material(SystemMaterial::Glass) } else { card }
}

fn header(s: &Shelf) -> El {
    let count = s.items.len();
    let title = row()
        .grow(1.0)
        .center_y()
        .gap(5.0)
        .child(text("Shelf").font(theme::STRONG).color(P.text))
        .child(text(format!("· {count}")).font(theme::BODY).color(P.text.alpha(0.6)));
    let mut header = row().w_full().center_y().gap(8.0).px(6.0).py(4.0).child(icon("inbox", 16.0).color(P.text)).child(title);
    if count > 0 {
        // Results are deleted with the rest; say so.
        let temps = s.items.iter().filter(|i| i.temp).count();
        let label = if temps > 0 { format!("Clear · deletes {temps}") } else { "Clear".into() };
        header = header.child(ui::button("clear", Color::TRANSPARENT).child(ui::small(label, P.text_dim)).on_press(|s: &mut Shelf| s.clear()));
    }
    header.child(
        ui::button("hide", Color::TRANSPARENT).size(26.0, 26.0).radius(13.0).px(0.0).center().child(icon("close", 12.0).color(P.text_dim)).on_press(|s: &mut Shelf| s.hide()),
    )
}

/// Each kind's icon sits on its own tint.
fn tint(kind: &str) -> Color {
    theme::srgb(
        match kind {
            "folder" => 0x3f78b8,
            "image" => 0x8c5cb0,
            "code" => 0x2f8f7f,
            "archive" => 0x7a6a4a,
            "video" => 0xb0753f,
            "link" => 0x3f8f5a,
            "text" => 0x6a7a8a,
            _ => 0xb0533f,
        },
        1.0,
    )
}

/// What dragging `item` out carries: its file, and a link's address as well.
fn drag_item(item: &Item) -> DragItem {
    let drag = DragItem::new().file(&item.path);
    match &item.url {
        Some(url) => drag.url_with_title(url, &item.name),
        None => drag,
    }
}

/// One item: drags out as its file, click selects, × (shown on hover) removes.
fn item_row(item: &Item, picked: bool, place: Option<String>) -> El {
    let tile = row().size(26.0, 26.0).center().radius(7.0).fill(tint(&item.kind)).child(icon(&item.kind, 15.0).color(P.white));
    let mut content = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(tile)
        .child(text(item.name.clone()).font(theme::BODY).color(P.text).truncate().shrink())
        .children(place.map(|p| ui::small(p, P.text_dim)))
        .child(el().grow(1.0));
    if item.temp {
        content = content.child(temp_badge());
    }
    let (path, remove_path) = (item.path.clone(), item.path.clone());
    let drag = drag_item(item);
    let row_el = ui::button(format!("item-{}", item.path), if picked { P.fill_active } else { Color::TRANSPARENT })
        .w_full()
        .h(40.0)
        .radius(10.0)
        .px(8.0)
        .border(1.0, if picked { P.accent.alpha(0.7) } else { Color::TRANSPARENT })
        .child(content)
        .on_press(move |s: &mut Shelf| s.select(path.clone()))
        .drag_out(move |_: &Shelf| Some(drag.clone()));
    let remove = ui::button(format!("remove-{}", item.path), P.fill)
        .size(22.0, 22.0)
        .radius(11.0)
        .px(0.0)
        .center()
        .child(icon(if item.temp { "trash" } else { "close" }, if item.temp { 13.0 } else { 11.0 }).color(P.text))
        .on_press(move |s: &mut Shelf| s.remove(remove_path.clone()));
    // The × over the row's right end, while the row is hovered.
    let remove = row().pin(None, Some(0.0), Some(6.0), Some(0.0)).center_y().group_opacity(0.0, 1.0).child(remove);
    el().key(format!("row-{}", item.path)).w_full().hover_group().child(row_el).child(remove)
}

fn temp_badge() -> El {
    row().h(18.0).px(7.0).center_y().radius(9.0).fill(P.fill).border(1.0, P.glass_border).child(text("Temp").font(theme::TINY).color(P.text_dim))
}

fn drag_all(items: &[Item]) -> El {
    let drag = items.iter().fold(DragItem::new(), |d, i| d.file(&i.path));
    let n = items.len();
    el().w_full().py(4.0).child(
        row()
            .key("drag-all")
            .hit()
            .w_full()
            .h(36.0)
            .center()
            .gap(8.0)
            .radius(10.0)
            .border(1.0, P.text.alpha(0.22))
            .hover_fill(P.fill)
            .cursor(Cursor::Grab)
            .motion(theme::QUICK)
            .child(icon("grip", 15.0).color(P.text_dim))
            .child(text(format!("Drag all {n}")).font(theme::BODY).color(P.text_dim))
            .drag_out(move |_: &Shelf| Some(drag.clone())),
    )
}

/// Tools for the targets: up to six tiles, the rest behind "More".
fn tools(s: &Shelf) -> El {
    let targets = s.targets().len();
    let heading = if !s.selected.is_empty() {
        format!("For {targets} selected file{}", if targets == 1 { "" } else { "s" })
    } else if targets == 1 {
        "For this file".into()
    } else {
        format!("For all {targets} files")
    };
    let (inline, rest) = if s.actions.len() > 6 {
        let mut inline = s.actions[..5].to_vec();
        inline.push(Action { id: "more", label: "More", icon: "more", options: None });
        (inline, &s.actions[5..])
    } else {
        (s.actions.clone(), &[][..])
    };
    let mut tiles = col().w_full().gap(4.0);
    for chunk in inline.chunks(3) {
        let mut line = row().w_full().gap(4.0);
        for action in chunk {
            line = line.child(tool_tile(s, action.clone()));
        }
        // Short rows keep the tiles' width.
        for _ in chunk.len()..3 {
            line = line.child(el().grow(1.0).flex_basis(0.0));
        }
        tiles = tiles.child(line);
    }
    let mut section = col()
        .w_full()
        .gap(4.0)
        .py(6.0)
        .child(el().w_full().px(4.0).child(ui::divider()))
        .child(row().px(8.0).pt(6.0).pb(2.0).child(ui::small(heading, P.text_dim)))
        .child(tiles);
    match s.open.as_deref() {
        Some("more") => {
            for action in rest {
                section = section.child(menu_row(action));
            }
        }
        Some("taildrop") => section = section.child(taildrop(s)),
        Some("qr") => {
            if let Some(qr) = &s.link_qr {
                section = section.child(link_qr_card(qr));
            }
        }
        Some(id) => {
            if let Some((id, options)) = s.actions.iter().find(|a| a.id == id).and_then(|a| a.options.as_ref().map(|o| (a.id, o))) {
                section = section.child(choices(id, options));
            }
        }
        None => {}
    }
    section
}

fn tool_tile(s: &Shelf, action: Action) -> El {
    let working = s.busy.iter().any(|b| b == action.id);
    let ink = P.text.alpha(if working { 0.42 } else { 0.85 });
    ui::button(format!("tool-{}", action.id), ui::rest(s.is_on(action.id)))
        .grow(1.0)
        .flex_basis(0.0)
        .h(52.0)
        .radius(12.0)
        .px(0.0)
        .center()
        .child(col().center_y().gap(4.0).child(icon(action.icon, 17.0).color(ink)).child(text(action.label).font(theme::TINY).color(ink)))
        .on_press(move |s: &mut Shelf| s.activate(action.clone()))
}

/// A compact list row, for the tools behind "More".
fn menu_row(action: &Action) -> El {
    let ink = P.text.alpha(0.85);
    let action = action.clone();
    ui::button(format!("more-{}", action.id), Color::TRANSPARENT)
        .w_full()
        .h(32.0)
        .radius(9.0)
        .gap(10.0)
        .child(icon(action.icon, 17.0).color(ink))
        .child(text(action.label).font(theme::BODY).color(ink))
        .on_press(move |s: &mut Shelf| s.activate(action.clone()))
}

/// The Taildrop targets: your own devices, the offline ones greyed out.
fn taildrop(s: &Shelf) -> El {
    let heading = if s.peers_loading {
        "Looking for devices…"
    } else if s.peers.is_empty() {
        "No devices to send to"
    } else {
        "Send with Taildrop to"
    };
    col().w_full().gap(2.0).pt(4.0).child(row().px(8.0).py(2.0).child(text(heading).font(theme::TINY).color(P.text.alpha(0.6)))).children(s.peers.iter().map(peer_row))
}

fn peer_row(peer: &Peer) -> El {
    let dot = if peer.online { P.online } else { P.text.alpha(0.3) };
    let mut content = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .child(row().size(18.0, 18.0).center().child(el().size(8.0, 8.0).radius(4.0).fill(dot)))
        .child(text(peer.name.clone()).font(theme::BODY).color(if peer.online { P.text } else { P.text.alpha(0.4) }).truncate().grow(1.0).shrink());
    if !peer.online {
        content = content.child(text("Offline").font(theme::TINY).color(P.text.alpha(0.5)));
    }
    let key = format!("peer-{}", peer.name);
    // An offline device can't take files: no hover, no click.
    if !peer.online {
        return row().key(key).w_full().h(32.0).px(8.0).center_y().child(content);
    }
    let name = peer.name.clone();
    ui::button(key, Color::TRANSPARENT).w_full().h(32.0).radius(9.0).child(content).on_press(move |s: &mut Shelf| s.taildrop(name.clone()))
}

/// A card under the tools: a faint fill, rounded.
fn share_card() -> El {
    col().w_full().mt(6.0).padding(12.0).radius(14.0).fill(P.white.alpha(0.07))
}

/// A link's (or note's) address as a QR, to open it on a phone.
fn link_qr_card(qr: &LinkQr) -> El {
    share_card().key("link-qr").child(col().w_full().center_y().gap(10.0).child(qr_code(&qr.qr, 136.0, 8.0)).child(fine_mono(qr.text.clone())))
}

/// Wormhole: the code and its QR until the other side has it.
fn wormhole_card(job: &Job, sending: bool, copied: bool) -> El {
    let code = job.code.clone().unwrap_or_default();
    let words = col()
        .grow(1.0)
        .shrink()
        .gap(4.0)
        .child(text("Wormhole code").font(theme::TINY).color(P.text.alpha(0.6)))
        .child(text(code.clone()).font(theme::MONO_CODE).color(P.text))
        .child(text("Scan with a wormhole app, or type the code").font(theme::TINY).color(P.text.alpha(0.55)).wrap());
    let top = row().w_full().gap(12.0).child(qr_code(&job.qr, 96.0, 6.0)).child(words);
    let copy = ui::button("wormhole-copy", theme::srgb(0x000000, 0.22))
        .w_full()
        .h(32.0)
        .radius(9.0)
        .gap(8.0)
        .child(text(format!("wormhole receive {code}")).font(theme::MONO_SMALL).color(P.text.alpha(0.8)).truncate().grow(1.0).shrink())
        .child(text(if copied { "Copied" } else { "Copy" }).font(theme::TINY).color(P.text.alpha(0.6)))
        .on_press(|s: &mut Shelf| s.copy_wormhole());
    // A dot with a soft halo while it waits or sends.
    let dot = row().size(13.0, 13.0).center().radius(6.5).fill(P.accent.alpha(0.28)).child(el().size(7.0, 7.0).radius(3.5).fill(P.accent));
    let id = job.id.clone();
    let state = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(dot)
        .child(ui::small(if sending { "Sending…" } else { "Waiting for the other side…" }, P.text_dim).grow(1.0))
        .child(ui::pill("wormhole-cancel", "Cancel").on_press(move |s: &mut Shelf| s.cancel(id.clone())));
    share_card().key("wormhole").child(col().w_full().gap(8.0).child(top).child(copy).child(state))
}

/// Funnel: the public link and its QR until stopped.
fn funnel_card(job: &Job) -> El {
    let id = job.id.clone();
    let buttons = row()
        .gap(6.0)
        .child(ui::pill("funnel-copy", "Copy link").on_press(|s: &mut Shelf| s.copy_funnel()))
        .child(ui::pill("funnel-stop", "Stop sharing").on_press(move |s: &mut Shelf| s.cancel(id.clone())));
    share_card().key("funnel").child(
        col()
            .w_full()
            .center_y()
            .gap(10.0)
            .child(qr_code(&job.qr, 136.0, 8.0))
            .child(fine_mono(job.url.clone().unwrap_or_default()))
            .child(buttons)
            .child(text("Public via Tailscale Funnel until you stop it").font(theme::TINY).color(P.text.alpha(0.55))),
    )
}

/// An address in the cards: small monospace, one line, centred.
fn fine_mono(address: String) -> El {
    row().w_full().justify_center().child(text(address).font(theme::MONO_SMALL).color(P.text.alpha(0.8)).truncate().shrink())
}

/// A QR code on a light card, `side` points square with `pad` of quiet zone at least: dark runs
/// laid on a whole-point module grid, centred, so the edges stay crisp.
fn qr_code(qr: &Qr, side: f32, pad: f32) -> El {
    let modules = qr.size.max(1) as f32;
    let inner = side - 2.0 * pad;
    let module = (inner / modules).floor().max(1.0);
    let offset = pad + ((inner - module * modules) / 2.0).floor();
    let runs = qr.runs().iter().map(|run| {
        el().absolute(offset + run.x as f32 * module, offset + run.y as f32 * module).size(run.len as f32 * module, module).fill(P.ink)
    });
    el().size(side, side).radius(if side > 100.0 { 12.0 } else { 10.0 }).fill(P.white).children(runs)
}

/// The options of convert / resize, as pills.
fn choices(id: &'static str, options: &Options) -> El {
    let pills = options.items.iter().map(|choice| {
        let option = choice.id;
        ui::button(format!("choice-{option}"), P.fill)
            .h(26.0)
            .radius(13.0)
            .px(10.0)
            .child(ui::small(choice.label, P.text))
            .on_press(move |s: &mut Shelf| s.run(id.into(), option.into()))
    });
    col().w_full().gap(4.0).px(4.0).child(row().px(8.0).py(4.0).child(ui::small(options.label, P.text_dim))).child(row().w_full().gap(6.0).flex_wrap().children(pills))
}

fn status_line(message: &str, error: bool, working: bool) -> El {
    let dot = if error { P.warn } else { P.accent.alpha(if working { 0.5 } else { 1.0 }) };
    row()
        .key("status")
        .w_full()
        .center_y()
        .gap(8.0)
        .px(8.0)
        .pt(6.0)
        .pb(2.0)
        .child(el().size(6.0, 6.0).radius(3.0).fill(dot))
        .child(ui::small(message.to_string(), if error { P.warn_text } else { P.text.alpha(0.75) }).wrap().grow(1.0).shrink())
}

/// Where items that share a name live, by path: just enough of their folder to tell them apart
/// ("Downloads", "a/src", "~"). Results are told apart by their "Temp" badge already.
fn places(items: &[Item]) -> HashMap<String, String> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut groups: HashMap<&str, Vec<&str>> = HashMap::new();
    for item in items.iter().filter(|i| !i.temp) {
        groups.entry(&item.name).or_default().push(&item.path);
    }
    let mut out = HashMap::new();
    for paths in groups.into_values().filter(|p| p.len() > 1) {
        let dirs: Vec<Vec<&str>> = paths
            .iter()
            .map(|p| {
                let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
                parts[..parts.len().saturating_sub(1)].to_vec()
            })
            .collect();
        let tail = |d: &[&str], k: usize| d[d.len().saturating_sub(k)..].join("/");
        for (n, path) in paths.iter().enumerate() {
            let d = &dirs[n];
            // The fewest trailing folders no other item's path ends in the same way.
            let mut k = 1;
            while k < d.len() && dirs.iter().enumerate().any(|(m, o)| m != n && tail(o, k) == tail(d, k)) {
                k += 1;
            }
            let dir = format!("/{}", d.join("/"));
            let place = if dir == home {
                "~".to_string()
            } else if k >= d.len() {
                dir
            } else {
                tail(d, k)
            };
            out.insert(path.to_string(), place);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &str) -> Item {
        let name = path.rsplit('/').next().unwrap().to_string();
        Item { path: path.into(), name, kind: "file".into(), temp: false, url: None }
    }

    #[test]
    fn places_tell_same_names_apart() {
        let items = [item("/home/u/a/src/x.rs"), item("/home/u/b/src/x.rs"), item("/home/u/y.txt")];
        let places = places(&items);
        assert_eq!(places.get("/home/u/a/src/x.rs").map(String::as_str), Some("a/src"));
        assert_eq!(places.get("/home/u/b/src/x.rs").map(String::as_str), Some("b/src"));
        assert!(!places.contains_key("/home/u/y.txt"));
    }
}
