//! Caffeine: keep the screen awake with a logind idle inhibitor, which hypridle honours. The lock
//! lasts as long as the returned file descriptor stays open.

use std::os::fd::OwnedFd;
use std::sync::{Arc, Mutex, OnceLock};

use logind_zbus::manager::{InhibitType, ManagerProxy};

/// The held inhibitor. Dropping the last clone releases it.
pub type Inhibitor = Arc<OwnedFd>;

pub async fn inhibit() -> Option<Inhibitor> {
    let result = async {
        let connection = zbus::Connection::system().await?;
        let manager = ManagerProxy::new(&connection).await?;
        let fd = manager
            .inhibit(InhibitType::Idle, "shell", "Caffeine", "block")
            .await?;
        zbus::Result::Ok(Arc::new(OwnedFd::from(fd)))
    };
    result
        .await
        .inspect_err(|e| eprintln!("caffeine: {e}"))
        .ok()
}

static HELD: Mutex<Held> = Mutex::new(Held { inhibitor: None, pending: false });
static SINK: OnceLock<Box<dyn Fn(bool) + Send + Sync>> = OnceLock::new();

struct Held {
    inhibitor: Option<Inhibitor>,
    /// Asked logind, no answer yet.
    pending: bool,
}

/// Tells `sink` whether caffeine is on, now and on every change.
pub fn watch(sink: impl Fn(bool) + Send + Sync + 'static) {
    sink(false);
    let _ = SINK.set(Box::new(sink));
}

fn publish(on: bool) {
    if let Some(sink) = SINK.get() {
        sink(on);
    }
}

/// Switches caffeine on (asking logind for the inhibitor) or off (dropping it).
pub fn toggle() {
    let mut held = HELD.lock().unwrap();
    if held.inhibitor.take().is_some() {
        drop(held);
        publish(false);
        return;
    }
    if held.pending {
        return;
    }
    held.pending = true;
    crate::runtime::detach(async {
        let inhibitor = inhibit().await;
        let on = inhibitor.is_some();
        let mut held = HELD.lock().unwrap();
        held.pending = false;
        held.inhibitor = inhibitor;
        drop(held);
        publish(on);
    });
}
