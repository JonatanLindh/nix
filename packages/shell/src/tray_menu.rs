//! A tray item's menu (its DBusMenu), as a glass card under its icon. Submenus are shown inline,
//! indented under their label.
//!
//! One panel per bar for every tray item: opening it for another item moves it under that icon
//! (`OverlayHandle::set_align`) and shows that item's menu.

use rune::{Align, El, col, row, text};

use crate::icons::icon;
use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::tray::{self, Entry, Item};
use crate::theme::{self, P};
use crate::ui;

pub const WIDTH: f32 = 260.0;

pub struct TrayMenu {
    pub host: Host<TrayMenu>,
    pub items: Vec<Item>,
    /// The item whose menu it is.
    pub address: Option<String>,
}

impl TrayMenu {
    pub fn new() -> Self {
        Self { host: Host::new(Kind::Tray, Side::Left), items: Vec::new(), address: None }
    }

    /// Shows `address`'s menu under its icon, whose left edge is `x` along the bar; or closes the
    /// menu if it's that item's and open.
    pub fn toggle_for(&mut self, address: String, x: f32) {
        if self.host.open && self.address.as_deref() == Some(&address) {
            panel::close(self);
            return;
        }
        // Menus built lazily fill in when told they're about to show.
        if let Some(path) = self.items.iter().find(|i| i.address == address).and_then(|i| i.menu.as_ref()).map(|m| m.path.clone()) {
            crate::runtime::detach(tray::menu_opening(address.clone(), path));
        }
        self.address = Some(address);
        if let Some(me) = &self.host.me {
            // The card's left edge under the icon's, its margin to the left of that.
            me.set_align(Align::Start, (x - panel::MARGIN).max(0.0));
        }
        if !self.host.open {
            panel::open(self);
        }
    }
}

impl Panel for TrayMenu {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }
}

pub fn view(s: &TrayMenu, _: &mut rune::Cx<TrayMenu>) -> El {
    panel::surface(&s.host, |blur| {
        let menu = s.address.as_ref().and_then(|a| s.items.iter().find(|i| &i.address == a)).and_then(|i| i.menu.as_ref());
        let list = match (menu, &s.address) {
            (Some(menu), Some(address)) if !menu.entries.is_empty() => entries(col().w_full().gap(1.0), &menu.entries, address, &menu.path, 0),
            _ => col().w_full().child(row().px(10.0).py(6.0).child(ui::small("No menu", P.text_dim))),
        };
        ui::glass_card(blur).padding(6.0).radius(14.0).child(list)
    })
}

fn entries(mut list: El, items: &[Entry], address: &str, path: &str, depth: u16) -> El {
    for entry in items {
        if entry.separator {
            list = list.child(row().w_full().px(8.0).py(4.0).child(ui::divider()));
            continue;
        }
        let indent = f32::from(depth) * 14.0;
        if !entry.children.is_empty() {
            // A submenu: its label as a heading, its entries under it.
            list = list.child(
                row()
                    .w_full()
                    .center_y()
                    .py(6.0)
                    .pr(10.0)
                    .pl(10.0 + indent)
                    .child(row().grow(1.0).child(ui::small(entry.label.clone(), P.text_dim)))
                    .child(icon("chevron-down", 12.0).color(P.text_faint)),
            );
            list = entries(list, &entry.children, address, path, depth + 1);
            continue;
        }
        list = list.child(entry_row(entry, address, path, indent));
    }
    list
}

fn entry_row(entry: &Entry, address: &str, path: &str, indent: f32) -> El {
    let ink = if entry.enabled { P.text } else { P.text_faint };
    let mark = match entry.checked {
        Some(true) => Some(icon("check", 14.0).color(ink)),
        Some(false) => Some(rune::el().w(14.0)),
        None => None,
    };
    let mut button = ui::button(format!("entry-{}", entry.id), rune::Color::TRANSPARENT)
        .w_full()
        .h(28.0)
        .radius(8.0)
        .pl(10.0 + indent)
        .pr(10.0)
        .gap(8.0)
        .children(mark)
        .child(text(entry.label.clone()).font(theme::BODY).color(ink).truncate());
    if entry.enabled {
        let (address, path, id) = (address.to_string(), path.to_string(), entry.id);
        button = button.on_press(move |s: &mut TrayMenu| {
            crate::runtime::detach(tray::activate_entry(address.clone(), path.clone(), id));
            panel::close(s);
        });
    } else {
        button = button.inert();
    }
    button
}
