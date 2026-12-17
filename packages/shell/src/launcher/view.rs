//! The launcher's card (the card in Launcher.qml): the search row with its mode chip, the current
//! mode's list or result, and a footer with the count and the keys. Only the card takes input
//! and is blurred behind; the rest of the surface is see-through and click-through.
//!
//! Lists are virtual rows that keep the selected row in view as it moves. Hovering a row
//! selects it, and the row's buttons (remove, open the fields) show on the selected row.

use std::borrow::Cow;

use rune::{Color, Cursor, DragItem, El, Family, Key, KeyEvent, SurfaceFit, SystemMaterial, TextStyle, Transition, Tx, col, el, row, text, text_input};

use super::{Launcher, MARGIN, Mode, Mods, Row, WIDTH, age, formula, tint};
use crate::icons::icon;
use crate::services::icons::Art;
use crate::services::launcher::clip;
use crate::services::launcher::passwords::Item;
use crate::theme::{self, P, srgb};
use crate::ui;

const CARD_RADIUS: f32 = 24.;
/// Rows and the 2px between them.
const ROW: f32 = 44.;
const TALL_ROW: f32 = 48.;
const SPACING: f32 = 2.;
const SPLIT_HEIGHT: f32 = 400.;
const LEFT_WIDTH: f32 = 290.;

const GEIST: Family = Family::Named("Geist");
const GEIST_MONO: Family = Family::Named("Geist Mono");
const SEARCH: TextStyle = TextStyle::new(20.0, 500.0).family(GEIST);
const SEARCH_MONO: TextStyle = TextStyle::new(20.0, 500.0).family(GEIST_MONO);
const NAME: TextStyle = TextStyle::new(14.0, 500.0).family(GEIST);
const DETAIL: TextStyle = TextStyle::new(14.0, 400.0).family(GEIST);
const CHIP: TextStyle = TextStyle::new(12.0, 600.0).family(GEIST);
const PATH: TextStyle = TextStyle::new(11.0, 500.0).family(GEIST_MONO);
const RESULT: TextStyle = TextStyle::new(32.0, 500.0).family(GEIST_MONO);
const PREVIEW: TextStyle = TextStyle::new(12.0, 400.0).family(GEIST_MONO);
const ITEM_TITLE: TextStyle = TextStyle::new(16.0, 600.0).family(GEIST);

pub fn view(l: &Launcher, _: &mut rune::Cx<Launcher>) -> El {
    // Room for the card's shadow.
    let surface = col().w_full().padding(MARGIN);
    if !l.card {
        return surface;
    }
    let mut body = col().w_full().child(search_row(l)).child(ui::divider());
    body = match l.mode {
        Mode::Clip | Mode::Pass => body.child(split(l)),
        _ => body.child(single(l)),
    };
    body = body.child(ui::divider()).child(footer(l));

    let mut card = col()
        .key("card")
        .hit()
        .w(WIDTH)
        .radius(CARD_RADIUS)
        .fill(P.glass)
        .border(1.0, P.glass_border)
        .shadow(10.0, 28.0, P.shadow)
        .clip_rounded(CARD_RADIUS)
        .on_key_preview(keys)
        // There the moment it's asked for; on the way out the whole card fades evenly, icons and
        // all. Hyprland doesn't animate the launcher's layer (its fade lost the translucent glass
        // long before the opaque icons), so this fade is the only one.
        .transition(Transition::asymmetric(Transition::identity(), Transition::opacity()))
        .on_layout_tx(|l: &mut Launcher, rect, tx| {
            l.card_laid_out(rect);
            tx.live_only();
        })
        .child(body);
    // Blurred while open; the closing frame drops the blur (see `Launcher::close`).
    if l.open {
        card = card.system_material(SystemMaterial::Glass);
    }
    if l.dragging {
        card = card.opacity(0.0).motion(theme::QUICK);
    }
    surface.child(card)
}

/// The keys the launcher takes before the search field does.
fn keys(l: &mut Launcher, key: &KeyEvent, _: &mut Tx) -> bool {
    let (len, caret) = (l.field.text.len(), l.field.range());
    let collapsed = caret.0 == caret.1;
    match &key.key {
        Key::Up => l.move_by(-1),
        Key::Down => l.move_by(1),
        Key::PageUp => l.move_by(-8),
        Key::PageDown => l.move_by(8),
        Key::Escape => l.escape(),
        Key::Enter => l.activate(None, Mods::from(key.mods)),
        // Tab never types into the field.
        Key::Tab => {
            l.fields_key(!key.mods.shift);
        }
        // ← at the start of the text and → at its end move between an item and its fields.
        Key::Left if collapsed && caret.0 == 0 && l.pw.item.is_some() => return l.fields_key(false),
        Key::Right if collapsed && caret.1 == len && l.pw.item.is_none() => return l.fields_key(true),
        Key::Backspace => return l.backspace_empty(),
        // Delete (at the end of the text, or with shift) removes a clipboard entry.
        Key::Delete if key.mods.shift || (collapsed && caret.1 == len) => return l.delete_key(),
        _ => return false,
    }
    true
}

// ---- Pieces

/// A tile with the first letter of `name`, for apps without an icon and 1Password items.
fn letter_tile(name: &str, size: f32, radius: f32) -> El {
    let letter: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    el().size(size, size)
        .radius(radius)
        .fill(srgb(tint(name), 1.0))
        .center()
        // A faint highlight along the top edge.
        .child(el().absolute(radius, 1.0).w((size - 2. * radius).max(0.)).h(1.0).fill(P.white.alpha(0.25)))
        .child(text(letter).font(TextStyle::new((size * 0.42).round(), 600.0).family(GEIST)).color(Color::WHITE))
}

/// A tinted square with a line icon (file types, clipboard kinds, the run row).
fn icon_tile(name: &str, bg: Color, size: f32, icon_size: f32, ink: Color) -> El {
    el().size(size, size).radius(8.0).fill(bg).center().child(icon(name, icon_size).color(ink))
}

fn picture(art: &Art, size: f32) -> El {
    el().size(size, size).pixels_fit(&art.pixels, SurfaceFit::Fit)
}

/// An app's icon from its desktop entry, or a letter tile when the theme has none.
fn app_icon(l: &Launcher, app: &super::apps::App, size: f32) -> El {
    match app.icon.as_ref().and_then(|n| l.icons.get(n)).and_then(Option::as_ref) {
        Some(art) => picture(art, size),
        None => letter_tile(&app.name, size, (size * 0.27).round()),
    }
}

/// A list row: lit while selected, hovering selects it, a click (with the modifiers enter
/// takes) activates it.
fn list_row(i: usize, selected: bool, height: f32) -> El {
    row()
        .hit()
        .w_full()
        .h(height)
        .px(10.0)
        .center_y()
        .gap(12.0)
        .radius(12.0)
        .fill(if selected { P.fill_hover } else { Color::TRANSPARENT })
        .motion(theme::QUICK)
        .cursor(Cursor::Pointer)
        .on_hover_change(move |l: &mut Launcher, inside, _| {
            if inside {
                l.hover(i);
            }
        })
        .on_press(move |l: &mut Launcher, tx: &mut Tx| l.activate(Some(i), Mods::from(tx.mods())))
}

fn one_line(label: impl Into<String>, style: TextStyle, color: Color) -> El {
    text(label.into()).font(style).color(color).truncate()
}

/// A name over a dim line, filling the row.
fn two_lines(top: El, bottom: El) -> El {
    col().grow(1.0).shrink().min_w(0.0).gap(2.0).child(top).child(bottom)
}

fn empty(label: &'static str) -> El {
    row().w_full().py(22.0).center().child(text(label).font(theme::BODY).color(P.text_dim))
}

/// A small round button on a row (remove, open the fields), which doesn't activate the row.
fn row_button(key: String, name: &str, size: f32, press: impl Fn(&mut Launcher) + 'static) -> El {
    el().key(key)
        .hit()
        .size(22.0, 22.0)
        .radius(11.0)
        .center()
        .hover_fill(P.fill_hover)
        .cursor(Cursor::Pointer)
        .child(icon(name, size).color(P.text))
        .on_press(move |l: &mut Launcher| press(l))
}

/// The current mode's rows, as a list at most `max` tall (or filling its parent), built by
/// `build`, the selected one kept in view.
fn list(l: &Launcher, key: &'static str, height: f32, max: Option<f32>, build: fn(&Launcher, usize) -> El) -> El {
    let n = l.rows_len();
    let rows = col()
        .key(format!("{key}-rows"))
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            n,
            height + SPACING,
            |l: &Launcher, i| Cow::Owned(l.row_key(i)),
            move |l: &Launcher, i| col().key(l.row_key(i)).w_full().h(height + SPACING).pb(SPACING).child(build(l, i)),
        )
        .reveal_selected(true)
        .virtual_selected_row(l.current_key().as_deref());
    let list = col().key(key).w_full().scroll(rune::ScrollSpec::default()).child(rows);
    match max {
        Some(max) => list.h((n as f32 * (height + SPACING)).min(max)),
        None => list.grow(1.0).min_h(0.0),
    }
}

// ---- The search row

fn search_row(l: &Launcher) -> El {
    let mono = matches!(l.mode, Mode::Run | Mode::Calc);
    let chip = (l.mode != Mode::Apps).then(|| {
        row()
            .key("chip")
            .h(26.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .fill(P.accent)
            .transition(Transition::scale(0.9).combined(Transition::opacity()))
            .child(text(l.mode_label()).font(CHIP).color(P.ink))
    });
    let style = if mono { SEARCH_MONO } else { SEARCH };
    // The line starts at the field's top: padding centres it in the field's height.
    let field = text_input(&l.field, style)
        .key("search")
        .label("Search")
        .single_line()
        .grow(1.0)
        .shrink()
        .h(30.0)
        .py(((30.0 - style.line_px()) / 2.0).max(0.0))
        .color(P.white)
        .placeholder(l.placeholder(), P.text_faint)
        .on_edit(|l: &mut Launcher| &mut l.field);
    row().w_full().h(62.0).px(20.0).center_y().gap(12.0).child(icon("search", 20.0).color(P.text.alpha(0.7))).children(chip).child(field)
}

// ---- Single-column modes: apps, run, calc, files

fn single(l: &Launcher) -> El {
    let mut column = col().w_full().padding(10.0).gap(6.0);
    match l.mode {
        Mode::Apps => {
            let recent = l.show_recent();
            if recent {
                column = column.child(ui::section("Recent")).child(recent_row(l)).child(ui::section("Applications"));
            }
            if l.rows_len() > 0 {
                column = column.child(list(l, "apps", ROW, Some(if recent { 226. } else { 440. }), app_row));
            }
        }
        Mode::Run => column = column.child(run_row(l)),
        Mode::Task => column = column.child(task_rows(l)),
        Mode::Calc => column = column.child(calc_box(l)),
        Mode::Files => {
            column = column.child(ui::section(l.files_heading()).pb(2.0));
            if l.rows_len() > 0 {
                column = column.child(list(l, "files", TALL_ROW, Some(440.), file_row));
            }
        }
        Mode::Clip | Mode::Pass => {}
    }
    if let Some(label) = l.empty_text() {
        column = column.child(empty(label));
    }
    column
}

/// The most used apps as big tiles, while the search is empty.
fn recent_row(l: &Launcher) -> El {
    let tiles = l.recent.iter().take(6).map(|&i| {
        let app = &l.apps[i];
        let id = app.id.clone();
        col()
            .key(format!("recent-{}", app.id))
            .hit()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .h(92.0)
            .radius(14.0)
            .hover_fill(P.white.alpha(0.09))
            .motion(theme::QUICK)
            .cursor(Cursor::Pointer)
            .items_center()
            .pt(10.0)
            .px(4.0)
            .gap(6.0)
            .child(app_icon(l, app, 48.0))
            .child(row().w_full().center().child(one_line(app.name.clone(), theme::SMALL, P.text.alpha(0.85))))
            .on_press(move |l: &mut Launcher| l.launch_app(id.clone()))
    });
    let fill = (l.recent.len().min(6)..6).map(|_| el().grow(1.0).shrink());
    row().w_full().pb(4.0).gap(4.0).children(tiles).children(fill)
}

fn app_row(l: &Launcher, i: usize) -> El {
    let Some(Row::App(app)) = l.row(i) else { return el() };
    let selected = l.current_index() == Some(i);
    list_row(i, selected, ROW)
        .child(app_icon(l, app, 30.0))
        .child(row().max_w(330.0).shrink().child(one_line(app.name.clone(), NAME, P.text)))
        .child(row().grow(1.0).shrink().min_w(0.0).child(one_line(app.detail.clone(), DETAIL, P.text.alpha(0.62))))
        .children(selected.then(|| ui::key_hint(&["↵"], "Open")))
}

fn run_row(l: &Launcher) -> El {
    let cmd = l.query.trim();
    let (label, color) = if cmd.is_empty() { ("Type a command".to_string(), P.text_faint) } else { (cmd.to_string(), P.text) };
    row()
        .w_full()
        .h(ROW)
        .px(10.0)
        .center_y()
        .gap(12.0)
        .radius(12.0)
        .fill(P.fill_hover)
        .child(icon_tile("terminal", srgb(0x2b3a3e, 1.0), 30.0, 16.0, P.text))
        .child(row().grow(1.0).shrink().min_w(0.0).child(one_line(label, TextStyle::new(14.0, 500.0).family(GEIST_MONO), color)))
        .child(ui::key_hint(&["↵"], "Run in shell"))
}

/// A task's repos, one row each: the selected one starts it.
fn task_rows(l: &Launcher) -> El {
    let prompt = l.query.trim();
    let current = l.current_index();
    col().key("repos").w_full().gap(4.0).children(crate::services::agents::repos().iter().enumerate().map(|(i, repo)| {
        let on = current == Some(i);
        let label = if prompt.is_empty() { format!("Type what Claude should do in {}", repo.name) } else { format!("Start in {}", repo.name) };
        let hint = on.then(|| ui::key_hint(&["↵"], "Start"));
        row()
            .key(format!("repo-{}", repo.name))
            .hit()
            .w_full()
            .h(ROW)
            .px(10.0)
            .center_y()
            .gap(12.0)
            .radius(12.0)
            .fill(if on { P.fill_hover } else { rune::Color::TRANSPARENT })
            .hover_fill(P.fill_hover)
            .cursor(Cursor::Pointer)
            .motion(theme::QUICK)
            .child(icon_tile("sparkle", srgb(0x3a2f4a, 1.0), 30.0, 16.0, P.text))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(1.0)
                    .child(one_line(label, theme::BODY, if prompt.is_empty() { P.text_faint } else { P.text }))
                    .child(one_line(repo.path.clone(), theme::SMALL, P.text_dim)),
            )
            .children(hint)
            .on_press(move |l: &mut Launcher| l.activate(Some(i), Mods::default()))
    }))
}

/// The calculator's result, big: typeset when qalc's LaTeX could be read, as text otherwise,
/// with the decimal value under an exact one.
fn calc_box(l: &Launcher) -> El {
    let calc = l.calc.as_ref();
    let ok = calc.is_some_and(|c| c.ok);
    let query = l.query.trim();
    // The card's width less the margins and the hint beside the result.
    let room = WIDTH - 2. * 10. - 2. * 4. - 20. - 16. - 20. - 70.;
    let result = match (&l.math, calc) {
        (Some(math), _) => formula::view(math, 34., P.white, room),
        (None, Some(calc)) => text(calc.text.clone()).font(RESULT).color(if calc.ok { P.white } else { P.text.alpha(0.5) }).w_full(),
        (None, None) => el().h(40.0),
    };
    let approx = calc.map(|c| c.approx.as_str()).unwrap_or_default();
    // Equations come with their own: "x ≈ 1,414213562 or x ≈ −1,414213562".
    let approx = if approx.is_empty() {
        None
    } else if approx.contains('≈') {
        Some(approx.to_string())
    } else {
        Some(format!("≈ {approx}"))
    };
    let mono_dim = |label: String| text(label).font(theme::MONO).color(P.text_dim);
    row()
        .w_full()
        .mx(4.0).my(4.0)
        .py(18.0)
        .px(20.0)
        .gap(16.0)
        .center_y()
        .radius(16.0)
        .fill(P.fill)
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(4.0)
                .child(mono_dim(if query.is_empty() { " ".into() } else { query.to_string() }))
                .child(result)
                .children(approx.map(mono_dim)),
        )
        .child(ui::key_hint(&["↵"], "Copy").opacity(if ok { 1.0 } else { 0.4 }))
}

fn file_tint(kind: &str) -> Color {
    srgb(
        match kind {
            "folder" => 0x3f78b8,
            "image" => 0x8c5cb0,
            "code" => 0x2f8f7f,
            "archive" => 0x7a6a4a,
            "video" => 0xb0753f,
            _ => 0xb0533f,
        },
        1.0,
    )
}

/// Shortens `text` in the middle to about `max` characters.
fn elide_middle(text: &str, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let head = (max - 1) / 2;
    let tail = max - 1 - head;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

/// A file: click opens (with the modifiers enter takes), dragging drags it out.
fn file_row(l: &Launcher, i: usize) -> El {
    let Some(Row::File(file)) = l.row(i) else { return el() };
    let selected = l.current_index() == Some(i);
    let now = chrono::Local::now().timestamp();
    let mut row_el = list_row(i, selected, TALL_ROW)
        .child(icon_tile(file.kind, file_tint(file.kind), 30.0, 16.0, P.text))
        .child(two_lines(one_line(file.name.clone(), NAME, P.text), one_line(elide_middle(&file.dir, 70), PATH, P.text.alpha(0.6))));
    if crate::shelf::holds(&file.path) {
        row_el = row_el.child(row().h(20.0).px(8.0).center_y().radius(10.0).fill(P.accent.alpha(0.26)).child(text("On shelf").font(theme::TINY).color(P.text)));
    }
    row_el = if selected {
        row_el.child(icon("grip", 14.0).color(P.text.alpha(0.5))).child(ui::key_hint(&["↵"], "Open"))
    } else {
        row_el.child(text(age(file.mtime, now)).font(theme::SMALL).color(P.text.alpha(0.6)))
    };
    let path = file.path.clone();
    row_el
        .drag_out(move |_: &Launcher| Some(DragItem::new().file(path.clone())))
        .on_drag_start(|l: &mut Launcher, _| l.drag_started())
        .on_drag_end(|l: &mut Launcher, _, _| l.drag_ended())
}

// ---- Split modes: clipboard and passwords, the list on the left and detail on the right

fn split(l: &Launcher) -> El {
    let mut left = col().w(LEFT_WIDTH).h_full().pt(10.0).pb(10.0).pl(10.0).pr(6.0);
    if l.rows_len() > 0 {
        left = left.child(if l.mode == Mode::Clip { list(l, "clip", TALL_ROW, None, clip_row) } else { list(l, "pass", TALL_ROW, None, pass_row) });
    }
    if let Some(label) = l.empty_text() {
        left = left.child(empty(label));
    }
    let right = match l.mode {
        Mode::Clip => match l.current() {
            Some(Row::Clip(entry)) => clip_preview(l, entry),
            _ => el().grow(1.0),
        },
        _ => {
            let item = l.pw.item.as_ref().or(match l.current() {
                Some(Row::Pass(item)) => Some(item),
                _ => None,
            });
            match item {
                Some(item) => pass_detail(l, item),
                None => col()
                    .grow(1.0)
                    .h_full()
                    .center()
                    .children(l.pw.authorizing.then(|| text("Waiting for 1Password to authorize…").font(theme::BODY).color(P.text_dim))),
            }
        }
    };
    row().w_full().h(SPLIT_HEIGHT).child(left).child(el().w(1.0).h_full().fill(P.divider)).child(right)
}

fn clip_row(l: &Launcher, i: usize) -> El {
    let Some(Row::Clip(entry)) = l.row(i) else { return el() };
    let selected = l.current_index() == Some(i);
    let kind = if matches!(entry.kind.as_str(), "text" | "link" | "code" | "image") { entry.kind.as_str() } else { "text" };
    let removed = entry.clone();
    // Click pastes like enter; shift+click only copies.
    list_row(i, selected, TALL_ROW)
        .child(icon_tile(kind, P.white.alpha(0.1), 28.0, 15.0, P.text.alpha(0.85)))
        .child(two_lines(one_line(entry.title.clone(), theme::BODY, P.text), one_line(l.clip_meta(entry).to_string(), theme::TINY, P.text.alpha(0.6))))
        .children(selected.then(|| row_button(format!("remove-{}", entry.id), "close", 11.0, move |l| l.clip_remove(removed.clone()))))
}

fn clip_preview(l: &Launcher, entry: &clip::Entry) -> El {
    let content = if entry.kind == "image" {
        match l.clip.thumbs.get(&entry.id) {
            Some(art) => el().w_full().h_full().pixels_fit(&art.pixels, SurfaceFit::Fit),
            None => el(),
        }
    } else {
        let body = l.clip.texts.get(&entry.id).unwrap_or(&entry.text);
        text(body.replace('\t', "    ")).font(PREVIEW.lh(12. * 1.45)).color(P.text).w_full()
    };
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .child(col().grow(1.0).min_h(0.0).w_full().radius(14.0).fill(srgb(0x000000, 0.22)).clip_rounded(14.0).padding(14.0).child(content))
        .child(ui::small(l.clip_meta(entry).to_string(), P.text.alpha(0.62)))
}

/// "LOGIN" → its username; other categories by name ("secure note").
fn item_subtitle(item: &Item) -> String {
    if item.category == "LOGIN" { item.user.clone() } else { item.category.to_lowercase().replacen('_', " ", 1) }
}

fn pass_row(l: &Launcher, i: usize) -> El {
    let selected = l.current_index() == Some(i);
    match l.row(i) {
        Some(Row::Field(field)) => {
            let title = if field.is_otp() { "One-time code".to_string() } else { field.label.clone() };
            let (value, secret) = match &field.value {
                None => ("••••••••".to_string(), true),
                Some(v) => (v.split_whitespace().collect::<Vec<_>>().join(" "), false),
            };
            list_row(i, selected, TALL_ROW).child(two_lines(one_line(title, NAME, P.text), one_line(value, if secret { PATH } else { theme::TINY }, P.text.alpha(0.6))))
        }
        Some(Row::Pass(item)) => {
            let opened = item.clone();
            // Click takes the password, like enter; the modifiers mean the same.
            list_row(i, selected, TALL_ROW)
                .child(letter_tile(&item.title, 30.0, 8.0))
                .child(two_lines(one_line(item.title.clone(), NAME, P.text), one_line(item_subtitle(item), theme::TINY, P.text.alpha(0.6))))
                .children(selected.then(|| row_button(format!("fields-{}", item.id), "chevron-right", 12.0, move |l| l.show_fields(opened.clone()))))
        }
        _ => el(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum FieldLook {
    Plain,
    Strong,
    Link,
}

/// One field of the detail pane; clicking takes it (shift: copy only).
fn pass_field(key: String, title: &str, value: String, secret: bool, look: FieldLook, keys: &[&str], take: impl Fn(&mut Launcher, bool) + 'static) -> El {
    let bg = match look {
        FieldLook::Strong => P.white.alpha(0.1),
        FieldLook::Link => Color::TRANSPARENT,
        FieldLook::Plain => P.white.alpha(0.06),
    };
    let ink = if look == FieldLook::Link { P.accent } else { P.text };
    row()
        .key(key)
        .hit()
        .w_full()
        .h(54.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(bg)
        .hover_fill(P.fill_hover)
        .motion(theme::QUICK)
        .cursor(Cursor::Pointer)
        .on_press(move |l: &mut Launcher, tx: &mut Tx| take(l, !tx.mods().shift))
        .child(two_lines(text(title.to_string()).font(theme::TINY).color(P.text_dim), one_line(value, if secret { theme::MONO } else { theme::BODY }, ink)))
        .children((!keys.is_empty()).then(|| ui::key_hint(keys, "")))
}

/// The selected item (or the item whose fields are listed): its title and what can be taken.
fn pass_detail(l: &Launcher, item: &Item) -> El {
    let take = |what: &'static str| {
        let item = item.clone();
        move |l: &mut Launcher, paste: bool| l.take_pass(item.clone(), what, paste)
    };
    let subtitle = if item.vault_name.is_empty() { item.category.to_lowercase().replacen('_', " ", 1) } else { item.vault_name.clone() };
    let url = item.urls.split(' ').next().unwrap_or_default().to_string();
    let mut detail = col().grow(1.0).shrink().min_w(0.0).h_full().padding(16.0).gap(12.0).child(
        row()
            .w_full()
            .pb(6.0)
            .gap(12.0)
            .center_y()
            .child(letter_tile(&item.title, 44.0, 12.0))
            .child(two_lines(one_line(item.title.clone(), ITEM_TITLE, P.text), ui::small(subtitle, P.text.alpha(0.62)))),
    );
    if !item.user.is_empty() {
        detail = detail.child(pass_field(format!("user-{}", item.id), "Username", item.user.clone(), false, FieldLook::Plain, &["ctrl", "↵"], take("username")));
    }
    detail = detail.child(pass_field(format!("password-{}", item.id), "Password", "••••••••••••".into(), true, FieldLook::Strong, &["↵"], take("password")));
    if l.pw.has_otp(item) == Some(true) {
        detail = detail.child(pass_field(format!("otp-{}", item.id), "One-time code", "••• •••".into(), true, FieldLook::Plain, &["alt", "↵"], take("otp")));
    }
    if !url.is_empty() {
        let shown = url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string();
        detail = detail.child(pass_field(format!("url-{}", item.id), "Website", shown, false, FieldLook::Link, &[], move |l, _| l.open_url(url.clone())));
    }
    detail
}

// ---- The footer

fn footer(l: &Launcher) -> El {
    let status = text(l.status()).font(theme::SMALL).color(if l.status_is_error() { P.warn_text } else { P.text_dim }).truncate();
    let wipe = (l.mode == Mode::Clip && !l.clip.entries.is_empty()).then(|| ui::pill("wipe", "Wipe").h(22.0).on_press(|l: &mut Launcher| l.clip_wipe()));
    row()
        .w_full()
        .h(40.0)
        .px(16.0)
        .gap(14.0)
        .center_y()
        .child(row().max_w(280.0).shrink().child(status))
        .children(wipe)
        .child(el().grow(1.0))
        .children(l.hints().into_iter().map(|(keys, what)| ui::key_hint(keys, what)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn eliding() {
        assert_eq!(super::elide_middle("short", 10), "short");
        assert_eq!(super::elide_middle("abcdefghij", 5), "ab…ij");
    }

    #[test]
    fn subtitles() {
        let item = |category: &str| crate::services::launcher::passwords::Item {
            id: "i".into(),
            title: "T".into(),
            category: category.into(),
            vault: "v".into(),
            vault_name: String::new(),
            user: "me".into(),
            urls: String::new(),
        };
        assert_eq!(super::item_subtitle(&item("LOGIN")), "me");
        assert_eq!(super::item_subtitle(&item("SECURE_NOTE")), "secure note");
    }

    #[test]
    fn scope_names() {
        assert_eq!(super::super::Scope::Downloads.name(), "downloads");
    }
}
