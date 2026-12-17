//! Notifications: popups for what's new, and a history panel for everything that isn't
//! transient, where its actions still work until it's removed. The daemon itself is
//! `services::notifications`; this is its model, shared by every view.
//!
//! The model lives behind a mutex and changes on the services' threads (the daemon's events, the
//! popups' countdown, the views' requests). Each change publishes a [`Snapshot`] to the views:
//! the popup overlays (one per monitor, shown on the focused one), the history panels, and the
//! bars' bells.
//!
//! The history and do-not-disturb are kept across restarts (`saved`). Restored notifications are
//! closed: their app has long let go of them, so they're for reading and removing only.

mod saved;
pub mod view;

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Local};
use saved::Saved;

use crate::services::icons;
use crate::services::notifications::{self as daemon, Event, Notification, Reason, Urgency};

const HISTORY: usize = 50;
const MAX_POPUPS: usize = 4;
/// How often popups count down.
const TICK: Duration = Duration::from_millis(200);

#[derive(Debug, Clone)]
pub struct Entry {
    pub notification: Arc<Notification>,
    pub time: DateTime<Local>,
    /// Held back by do-not-disturb and not yet seen in the history.
    pub held: bool,
    /// Still open on the bus, so its actions can be invoked.
    pub live: bool,
}

#[derive(Debug)]
struct Popup {
    id: u32,
    /// `None` stays until dismissed.
    remaining: Option<Duration>,
}

/// What the views show.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Newest first, transient ones included while their popup is up.
    pub history: Vec<Entry>,
    /// The popups on screen, newest first.
    pub popups: Vec<Entry>,
    pub dnd: bool,
}

impl Snapshot {
    /// Held back by do-not-disturb and not seen yet: the bell's dot.
    pub fn unread(&self) -> usize {
        self.history.iter().filter(|e| e.held).count()
    }

    /// What the history panel lists: transient notifications only pop up.
    pub fn listed(&self) -> impl Iterator<Item = &Entry> {
        self.history.iter().filter(|e| !e.notification.transient)
    }
}

struct Model {
    /// Newest first.
    history: Vec<Entry>,
    /// Newest first.
    popups: Vec<Popup>,
    dnd: bool,
    /// Expiry stops while the pointer is over the popups.
    paused: bool,
    /// What was last written to disk (`Saved::to_json`), so it's written again only on a change.
    saved: String,
    /// The saved history is still being loaded; nothing is written meanwhile, so it isn't lost.
    restoring: bool,
}

static MODEL: Mutex<Model> =
    Mutex::new(Model { history: Vec::new(), popups: Vec::new(), dnd: false, paused: false, saved: String::new(), restoring: true });
static SINK: OnceLock<Box<dyn Fn(Arc<Snapshot>) + Send + Sync>> = OnceLock::new();

/// Starts the daemon and the model; `sink` gets every new snapshot.
pub fn start(sink: impl Fn(Arc<Snapshot>) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(sink));
    let saved = Saved::load();
    // Before the daemon starts handing out ids.
    if let Some(id) = saved.history.iter().map(|e| e.id).max() {
        daemon::skip_ids(id);
    }
    change(|m| m.dnd = saved.dnd);
    // Icons are looked up and decoded off the event loop.
    std::thread::Builder::new()
        .name("notifications".into())
        .spawn(move || {
            let entries: Vec<Entry> = saved.history.into_iter().map(|e| e.restore(|name| icons::by_name(name, None))).collect();
            change(|m| m.restore(entries));
            loop {
                std::thread::sleep(TICK);
                tick();
            }
        })
        .expect("spawn the notifications thread");
    crate::runtime::forward(daemon::watch(), |event| change(|m| m.event(event)));
}

/// Applies `f` to the model, saves what's kept, and publishes the result.
fn change(f: impl FnOnce(&mut Model)) {
    let snapshot = {
        let mut model = MODEL.lock().unwrap();
        f(&mut model);
        model.save();
        model.snapshot()
    };
    if let Some(sink) = SINK.get() {
        sink(Arc::new(snapshot));
    }
}

fn tick() {
    let done: Vec<u32> = {
        let mut model = MODEL.lock().unwrap();
        if model.paused {
            return;
        }
        let shown: Vec<u32> = model.shown().map(|e| e.notification.id).collect();
        let mut done = Vec::new();
        for popup in model.popups.iter_mut().filter(|p| shown.contains(&p.id)) {
            if let Some(left) = &mut popup.remaining {
                *left = left.saturating_sub(TICK);
                if left.is_zero() {
                    done.push(popup.id);
                }
            }
        }
        done
    };
    if !done.is_empty() {
        change(|m| {
            for id in done {
                m.hide_popup(id);
            }
        });
    }
}

// What the views ask for.

/// The pointer is over the popups (their countdown stops), or left them.
pub fn pause(paused: bool) {
    MODEL.lock().unwrap().paused = paused;
}

/// A click on a notification: its default action, or out of the way.
pub fn activate(id: u32) {
    change(|m| {
        if m.entry(id).is_some_and(openable) {
            m.invoke(id, "default".into());
        } else {
            m.hide_popup(id);
        }
    });
}

/// Off the screen (still in the history).
pub fn hide(id: u32) {
    change(|m| m.hide_popup(id));
}

/// Out of the history, and closed.
pub fn remove(id: u32) {
    change(|m| {
        if let Some(e) = m.entry(id).cloned() {
            close_on_bus(&e, Reason::Dismissed);
        }
        m.history.retain(|e| e.notification.id != id);
        m.popups.retain(|p| p.id != id);
    });
}

pub fn clear() {
    change(|m| {
        for e in std::mem::take(&mut m.history) {
            close_on_bus(&e, Reason::Dismissed);
        }
        m.popups.clear();
    });
}

pub fn toggle_dnd() {
    change(|m| {
        m.dnd = !m.dnd;
        if m.dnd {
            // Only critical popups stay up.
            let history = &m.history;
            m.popups.retain(|p| history.iter().any(|e| e.notification.id == p.id && e.notification.urgency == Urgency::Critical));
        }
    });
}

/// The history has been looked at.
pub fn seen() {
    change(|m| {
        for e in &mut m.history {
            e.held = false;
        }
    });
}

/// Invokes an action.
pub fn invoke(id: u32, key: String) {
    change(|m| m.invoke(id, key));
}

/// Clicking it, or Enter, runs its default action.
pub fn openable(entry: &Entry) -> bool {
    entry.live && entry.notification.has_default
}

fn close_on_bus(entry: &Entry, reason: Reason) {
    if entry.live {
        crate::runtime::detach(daemon::closed(entry.notification.id, reason));
    }
}

impl Model {
    fn snapshot(&self) -> Snapshot {
        Snapshot { history: self.history.clone(), popups: self.shown().cloned().collect(), dnd: self.dnd }
    }

    /// The history from before the restart, older than anything that has come in since.
    fn restore(&mut self, entries: Vec<Entry>) {
        for entry in entries {
            if self.entry(entry.notification.id).is_none() && self.history.len() < HISTORY {
                self.history.push(entry);
            }
        }
        self.restoring = false;
    }

    /// Writes the history and do-not-disturb out, if they've changed.
    fn save(&mut self) {
        if self.restoring {
            return;
        }
        let json = Saved::new(self.dnd, &self.history).to_json();
        if json != self.saved {
            Saved::write(&json);
            self.saved = json;
        }
    }

    /// The popups on screen: those still open, newest first.
    fn shown(&self) -> impl Iterator<Item = &Entry> {
        self.popups.iter().filter_map(|p| self.entry(p.id)).filter(|e| e.live).take(MAX_POPUPS)
    }

    fn entry(&self, id: u32) -> Option<&Entry> {
        self.history.iter().find(|e| e.notification.id == id)
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Notify(n) => self.receive(n),
            Event::Closed(id) => {
                if let Some(e) = self.history.iter_mut().find(|e| e.notification.id == id) {
                    e.live = false;
                }
                self.popups.retain(|p| p.id != id);
            }
            Event::Unavailable => {}
        }
    }

    /// New notifications, and updates to existing ones (same id): both pop up again.
    fn receive(&mut self, n: Arc<Notification>) {
        let id = n.id;
        let critical = n.urgency == Urgency::Critical;
        let old = self.history.iter().position(|e| e.notification.id == id);
        let time = old.map_or_else(Local::now, |i| self.history[i].time);
        if let Some(i) = old {
            self.history.remove(i);
        }
        // Transient ones only pop up, but they still live in the list so the popup can find
        // them; they're dropped once off screen.
        self.history.insert(0, Entry { notification: n.clone(), time, held: self.dnd && !critical, live: true });
        while self.history.len() > HISTORY {
            if let Some(e) = self.history.pop() {
                close_on_bus(&e, Reason::Dismissed);
            }
        }
        self.popups.retain(|p| p.id != id);
        if self.dnd && !critical {
            if n.transient {
                self.drop_transient(id);
            }
            return;
        }
        self.popups.insert(0, Popup { id, remaining: timeout(&n) });
    }

    fn hide_popup(&mut self, id: u32) {
        self.popups.retain(|p| p.id != id);
        if self.entry(id).is_some_and(|e| e.notification.transient) {
            self.drop_transient(id);
        }
    }

    /// Unless the notification is resident, invoking an action closes it, so it leaves the
    /// history too.
    fn invoke(&mut self, id: u32, key: String) {
        let Some(entry) = self.entry(id).filter(|e| e.live) else { return };
        let resident = entry.notification.resident;
        self.popups.retain(|p| p.id != id);
        if !resident {
            self.history.retain(|e| e.notification.id != id);
        }
        // One task, so the action goes out before the close: notify-send --wait exits on the
        // close, and if that came first it never printed the action.
        crate::runtime::detach(async move {
            daemon::invoked(id, key).await;
            if !resident {
                daemon::closed(id, Reason::Dismissed).await;
            }
        });
    }

    /// A transient notification is done once it's off screen.
    fn drop_transient(&mut self, id: u32) {
        self.history.retain(|e| e.notification.id != id);
        crate::runtime::detach(daemon::closed(id, Reason::Expired));
    }
}

/// mako's old config: 5 s, critical stays; low is quicker. The app's own timeout wins when it
/// sets one, except for critical.
fn timeout(n: &Notification) -> Option<Duration> {
    match n.urgency {
        Urgency::Critical => None,
        _ if n.expire_timeout > 0 => Some(Duration::from_millis(n.expire_timeout as u64)),
        Urgency::Low => Some(Duration::from_secs(3)),
        Urgency::Normal => Some(Duration::from_secs(5)),
    }
}
