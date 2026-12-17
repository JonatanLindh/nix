//! The calendar, opened from the clock: a month grid with ISO week numbers, and under it the
//! selected day's events and the next few after them. Six weeks always, so the grid's height
//! never changes between months.
//!
//! A panel (see `panel`) centred under the bar. Keys: arrows move the selection, Page Up/Down
//! change month, Home goes to today, Escape closes.

use std::sync::Arc;

use chrono::{Datelike, Duration, Local, Months, NaiveDate, NaiveDateTime, NaiveTime};
use rune::{Edge, El, Key, KeyEvent, Transition, Tx, col, el, row, text};

use crate::panel::{self, Host, Kind, Panel, Side};
use crate::services::agenda::{Agenda, Event, Refresh};
use crate::theme::{self, P};
use crate::ui;

/// The card's width.
pub const WIDTH: f32 = 380.0;
const WEEK_COLUMN: f32 = 26.0;
const CELL: f32 = 34.0;
/// How many events "Upcoming" lists.
const UPCOMING: usize = 5;

pub struct Calendar {
    pub host: Host<Calendar>,
    pub agenda: Arc<Agenda>,
    pub refresh: Refresh,
    pub today: NaiveDate,
    /// The first of the month on show.
    pub month: NaiveDate,
    pub selected: NaiveDate,
    /// The way the month last moved (+1 forward), so the grid slides the right way.
    pub step: i32,
}

impl Calendar {
    pub fn new(refresh: Refresh) -> Self {
        let today = Local::now().date_naive();
        Self {
            host: Host::new(Kind::Calendar, Side::Center),
            agenda: Arc::default(),
            refresh,
            today,
            month: first_of(today),
            selected: today,
            step: 1,
        }
    }

    fn select(&mut self, day: NaiveDate) {
        self.step = if day < self.selected { -1 } else { 1 };
        self.selected = day;
        // A day from the next or previous month brings that month up.
        self.month = first_of(day);
    }

    fn shift_month(&mut self, by: i32) {
        self.step = by.signum();
        self.month = shift(self.month, by);
        // Keep the selection in view: same day of the month where there is one.
        self.selected = self.month.with_day(self.selected.day()).unwrap_or_else(|| last_of(self.month));
    }
}

impl Panel for Calendar {
    fn host(&self) -> &Host<Self> {
        &self.host
    }

    fn host_mut(&mut self) -> &mut Host<Self> {
        &mut self.host
    }

    /// Opens on today, catching up with the feeds if they're stale.
    fn opening(&mut self) {
        self.reset();
        self.refresh.opened();
    }

    fn reset(&mut self) {
        self.today = Local::now().date_naive();
        self.month = first_of(self.today);
        self.selected = self.today;
    }

    fn key(&mut self, key: &KeyEvent, _: &mut Tx) -> bool {
        let day = |d: i64| self.selected + Duration::days(d);
        match key.key {
            Key::Left => self.select(day(-1)),
            Key::Right => self.select(day(1)),
            Key::Up => self.select(day(-7)),
            Key::Down => self.select(day(7)),
            Key::PageUp => self.shift_month(-1),
            Key::PageDown => self.shift_month(1),
            Key::Home => self.select(self.today),
            _ => return false,
        }
        true
    }
}

fn first_of(day: NaiveDate) -> NaiveDate {
    day.with_day(1).unwrap_or(day)
}

fn last_of(month: NaiveDate) -> NaiveDate {
    shift(month, 1) - Duration::days(1)
}

fn shift(month: NaiveDate, by: i32) -> NaiveDate {
    let months = Months::new(by.unsigned_abs());
    if by >= 0 { month.checked_add_months(months) } else { month.checked_sub_months(months) }.unwrap_or(month)
}

pub fn view(s: &Calendar, _: &mut rune::Cx<Calendar>) -> El {
    panel::surface(&s.host, |blur| ui::glass_card(blur).child(header(s)).child(body(s)).child(ui::footer_divider()).child(footer(s)))
}

/// "December 2026", Today, and the month arrows.
fn header(s: &Calendar) -> El {
    // The title rolls like a counter, the same way the grid slides.
    let roll = if s.step > 0 { Edge::Bottom } else { Edge::Top };
    let title = text(s.month.format("%B %Y").to_string())
        .key(format!("title-{}", s.month))
        .font(theme::TITLE)
        .color(P.text)
        .transition(Transition::roll(roll));
    row()
        .w_full()
        .center_y()
        .gap(8.0)
        .pl(6.0)
        .pr(2.0)
        .child(row().grow(1.0).clip_soft(0.0).child(title))
        .child(ui::pill("today", "Today").on_press(|s: &mut Calendar| s.select(s.today)))
        .child(
            row()
                .gap(4.0)
                .child(ui::circle_button("prev-month", "chevron-left").on_press(|s: &mut Calendar| s.shift_month(-1)))
                .child(ui::circle_button("next-month", "chevron-right").on_press(|s: &mut Calendar| s.shift_month(1))),
        )
}

/// Problems and hints, the month grid, the selected day's events and what's next.
fn body(s: &Calendar) -> El {
    let events = &s.agenda.events;
    let note = |message: String, color| text(message).font(theme::SMALL).color(color).wrap().w_full().px(8.0);
    let calendars = events.calendars();
    let row_for = |e: &Event, when: String| event_row(e, when, &calendars);

    let mut body = col().w_full().gap(10.0);
    if !events.errors.is_empty() {
        body = body.child(note(events.errors.join("\n"), P.warn_text));
    }
    if s.agenda.loaded && !events.configured {
        body = body.child(note(
            "No calendars yet. Put Google Calendar \"secret address in iCal format\" URLs, one per \
             line, in ~/.config/quickshell-calendar/urls"
                .into(),
            P.text_dim,
        ));
    }
    // The grid slides sideways between months, clipped to its rounded well.
    body = body.child(col().w_full().padding(8.0).radius(16.0).fill(P.fill).clip_rounded(16.0).child(grid(s)));

    let on_day = events.on(s.selected);
    if events.configured {
        let mut list = col().w_full().mt(-6.0).children(on_day.iter().map(|e| row_for(e, span(e, s.selected))));
        if on_day.is_empty() && (s.agenda.loaded || events.errors.is_empty()) {
            let empty = if s.agenda.loaded { "Nothing planned" } else { "Loading…" };
            list = list.child(row().h(34.0).pl(10.0).center_y().child(text(empty).font(theme::BODY).color(P.text.alpha(0.55))));
        }
        body = body.child(ui::section(day_label(s.selected, s.today))).child(list);
    }

    let now = Local::now().naive_local();
    let next = events.upcoming(now, UPCOMING, &on_day);
    if !next.is_empty() {
        body = body
            .child(ui::section("Upcoming"))
            .child(col().w_full().mt(-6.0).children(next.iter().map(|e| row_for(e, upcoming_label(e, s.today)))));
    }
    body
}

/// Six weeks from the Monday on or before the 1st, with week numbers down the side. Keyed by
/// month, so changing month swaps the whole grid and the swap can slide.
fn grid(s: &Calendar) -> El {
    let start = s.month - Duration::days(s.month.weekday().num_days_from_monday().into());
    let names = row()
        .w_full()
        .pb(4.0)
        .child(el().w(WEEK_COLUMN))
        .children(["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map(|d| row().grow(1.0).justify_center().child(text(d).font(theme::TINY).color(P.text.alpha(0.55)))));
    let weeks = (0..6).map(|week| {
        let monday = start + Duration::weeks(week);
        let number = row()
            .w(WEEK_COLUMN)
            .justify_center()
            .child(text(monday.iso_week().week().to_string()).font(theme::MONO_TINY).color(P.text.alpha(0.42)));
        let days = (0..7).map(|d| row().grow(1.0).justify_center().child(day(s, monday + Duration::days(d))));
        row().w_full().center_y().child(number).children(days)
    });
    let from = if s.step > 0 { Edge::Trailing } else { Edge::Leading };
    col()
        .key(format!("grid-{}", s.month))
        .w_full()
        .gap(2.0)
        .transition(Transition::push(from))
        .child(names)
        .children(weeks)
}

/// A day: today a white disc, the selected day a ring, other months' days faint, days with
/// events bold with a dot. The ring is one element that glides from day to day.
fn day(s: &Calendar, day: NaiveDate) -> El {
    let is_today = day == s.today;
    let busy = s.agenda.events.busy.contains(&day);
    let color = if is_today {
        P.ink
    } else if day.month() == s.month.month() {
        P.text
    } else {
        P.text_ghost
    };
    let mut cell = col()
        .key(format!("day-{day}"))
        .hit()
        .size(CELL, CELL)
        .center()
        .radius(CELL / 2.0)
        .hover_fill(P.fill_hover)
        .press_fill(P.fill_active)
        .motion(theme::QUICK)
        .on_press(move |s: &mut Calendar| s.select(day));
    if is_today {
        cell = cell.fill(P.white);
    }
    if day == s.selected {
        let ring = if is_today { P.white.alpha(0.0) } else { P.white.alpha(0.55) };
        cell = cell.child(
            el().key("selected")
                .matched("selected")
                .matched_in_place()
                .matched_motion(theme::GLIDE)
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(CELL / 2.0)
                .border(1.5, ring),
        );
    }
    let font = if is_today || busy { theme::STRONG } else { theme::BODY };
    // Keyed: the ring comes and goes in front of it, and an unkeyed number would be matched by
    // position and fade out and back in.
    cell = cell.child(text(day.day().to_string()).key(format!("day-{day}-number")).font(font).color(color));
    if busy {
        let dot = if is_today { P.ink } else { P.text.alpha(0.75) };
        cell = cell.child(el().absolute((CELL - 4.0) / 2.0, CELL - 8.0).size(4.0, 4.0).radius(2.0).fill(dot));
    }
    cell
}

/// "Updated 14:05" and a link to Google Calendar.
fn footer(s: &Calendar) -> El {
    let updated = s.agenda.updated.filter(|_| s.agenda.loaded && s.agenda.events.configured);
    let link = ui::footer_link("google-calendar", "Google Calendar…").on_press(|s: &mut Calendar| {
        ui::launch(&["xdg-open", "https://calendar.google.com/"]);
        panel::close(s);
    });
    row()
        .w_full()
        .center_y()
        .children(updated.map(|at| text(format!("Updated {}", at.format("%H:%M"))).font(theme::SMALL).color(P.text_dim).pl(6.0)))
        .child(el().grow(1.0))
        .child(link)
}

/// "●  10:15–12:00   title            calendar"
fn event_row(e: &Event, when: String, calendars: &[&str]) -> El {
    let index = calendars.iter().position(|c| *c == e.calendar).unwrap_or(0);
    let color = P.calendars[index % P.calendars.len()];
    let mut line = row()
        .w_full()
        .h(38.0)
        .px(10.0)
        .gap(12.0)
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(color))
        .child(row().w(92.0).child(text(when).font(theme::MONO).color(P.text.alpha(0.75))))
        .child(row().grow(1.0).shrink().child(text(e.title.as_str()).font(theme::BODY).color(P.text).truncate()));
    if !e.calendar.is_empty() {
        line = line.child(row().max_w(90.0).child(text(e.calendar.as_str()).font(theme::TINY).color(P.text.alpha(0.55)).truncate()));
    }
    line
}

/// "Today · Monday 19 October", "Tuesday 20 October".
fn day_label(day: NaiveDate, today: NaiveDate) -> String {
    let prefix = match (day - today).num_days() {
        0 => "Today · ",
        1 => "Tomorrow · ",
        -1 => "Yesterday · ",
        _ => "",
    };
    format!("{prefix}{}", day.format("%A %-d %B"))
}

/// "10:15–12:00" within `day`; "…" where the event runs past the day's edge.
fn span(e: &Event, day: NaiveDate) -> String {
    if e.all_day {
        return "All day".into();
    }
    let from = day.and_time(NaiveTime::MIN);
    let to = from + Duration::days(1);
    let time = |t: NaiveDateTime| t.format("%H:%M").to_string();
    let start = if e.start >= from { time(e.start) } else { "…".into() };
    if e.end <= e.start {
        return start;
    }
    let end = if e.end <= to { time(e.end) } else { "…".into() };
    format!("{start}–{end}")
}

/// "Today 10:15", "Wed 21 13:00", "Fri 23" (all day).
fn upcoming_label(e: &Event, today: NaiveDate) -> String {
    let day = if e.start.date() == today { "Today".to_string() } else { e.start.format("%a %-d").to_string() };
    if e.all_day { day } else { format!("{day} {}", e.start.format("%H:%M")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    fn event(start: &str, end: &str, all_day: bool) -> Event {
        Event { start: at(start), end: at(end), all_day, title: String::new(), location: String::new(), calendar: String::new() }
    }

    #[test]
    fn spans_within_a_day() {
        let day = NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
        assert_eq!(span(&event("2026-11-05 10:15", "2026-11-05 12:00", false), day), "10:15–12:00");
        assert_eq!(span(&event("2026-11-04 22:00", "2026-11-05 01:00", false), day), "…–01:00");
        assert_eq!(span(&event("2026-11-05 23:00", "2026-11-06 01:00", false), day), "23:00–…");
        assert_eq!(span(&event("2026-11-05 09:00", "2026-11-05 09:00", false), day), "09:00");
        assert_eq!(span(&event("2026-11-05 00:00", "2026-11-06 00:00", true), day), "All day");
    }

    #[test]
    fn labels() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 5).unwrap();
        assert_eq!(day_label(today, today), "Today · Thursday 5 November");
        assert_eq!(day_label(today.succ_opt().unwrap(), today), "Tomorrow · Friday 6 November");
        assert_eq!(day_label(today + Duration::days(3), today), "Sunday 8 November");
        assert_eq!(upcoming_label(&event("2026-11-05 10:15", "2026-11-05 11:00", false), today), "Today 10:15");
        assert_eq!(upcoming_label(&event("2026-11-11 13:00", "2026-11-11 14:00", false), today), "Wed 11 13:00");
        assert_eq!(upcoming_label(&event("2026-11-13 00:00", "2026-11-14 00:00", true), today), "Fri 13");
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// The real view in a headless runtime, open on 1 December 2026.
    fn open_calendar() -> rune::Runtime<Calendar> {
        let mut c = Calendar::new(crate::services::agenda::requests().0);
        c.host.open = true;
        c.host.card = true;
        c.today = date(2026, 12, 1);
        c.month = c.today;
        c.selected = c.today;
        let env = rune::Env { system_dark: true, scale: 1.0 };
        let mut rt = rune::Runtime::new(c, view, (calendar_width(), 700.0), env);
        rt.frame(0.0);
        rt
    }

    fn calendar_width() -> f32 {
        WIDTH + 2.0 * panel::MARGIN
    }

    fn click(rt: &mut rune::Runtime<Calendar>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no element {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
    }

    fn settle(rt: &mut rune::Runtime<Calendar>) {
        for _ in 0..90 {
            rt.frame(1.0 / 60.0);
        }
    }

    #[test]
    fn next_month_swaps_the_grid_and_a_click_selects() {
        let mut rt = open_calendar();
        assert!(rt.find("grid-2026-12-01").is_some());
        click(&mut rt, "next-month");
        assert_eq!(rt.state.month, date(2027, 1, 1));
        assert_eq!(rt.state.selected, date(2027, 1, 1));
        settle(&mut rt);
        // The old month slid out and is gone; the new one is in.
        assert!(rt.find("grid-2026-12-01").is_none());
        assert!(rt.find("grid-2027-01-01").is_some());
        click(&mut rt, "day-2027-01-15");
        assert_eq!(rt.state.selected, date(2027, 1, 15));
        // A day of the next month shown in the last row brings that month up.
        click(&mut rt, "day-2027-02-01");
        assert_eq!(rt.state.month, date(2027, 2, 1));
    }

    #[test]
    fn keys_move_the_selection() {
        let mut rt = open_calendar();
        let press = |rt: &mut rune::Runtime<Calendar>, key: Key| {
            rt.update(|s, tx| {
                panel::on_key(s, &KeyEvent { key, mods: Default::default() }, tx);
            });
            rt.frame(0.0);
        };
        press(&mut rt, Key::Down);
        assert_eq!(rt.state.selected, date(2026, 12, 8));
        press(&mut rt, Key::Left);
        assert_eq!(rt.state.selected, date(2026, 12, 7));
        press(&mut rt, Key::PageDown);
        assert_eq!(rt.state.month, date(2027, 1, 1));
        assert_eq!(rt.state.selected, date(2027, 1, 7));
        press(&mut rt, Key::Home);
        assert_eq!(rt.state.selected, date(2026, 12, 1));
    }

    #[test]
    fn month_steps_keep_the_day_where_they_can() {
        let mut c = Calendar::new(crate::services::agenda::requests().0);
        c.selected = NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
        c.month = first_of(c.selected);
        c.shift_month(1);
        assert_eq!(c.selected, NaiveDate::from_ymd_opt(2026, 2, 28).unwrap());
        c.shift_month(-1);
        assert_eq!(c.selected, NaiveDate::from_ymd_opt(2026, 1, 28).unwrap());
        assert_eq!(c.step, -1);
    }
}
