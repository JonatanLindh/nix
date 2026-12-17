//! The power profile (Power.qml), from power-profiles-daemon's D-Bus API (tlp-pd speaks it too):
//! which profile is active and which exist, and switching between them. The desktop has no such
//! daemon, which shows as `None`.

use std::collections::HashMap;
use std::time::Duration;

use futures::channel::mpsc::Sender;
use futures::{SinkExt, StreamExt};
use zbus::zvariant::OwnedValue;

use super::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Profile {
    PowerSaver,
    Balanced,
    Performance,
}

impl Profile {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "power-saver" => Some(Self::PowerSaver),
            "balanced" => Some(Self::Balanced),
            "performance" => Some(Self::Performance),
            _ => None,
        }
    }

    /// As the daemon calls it.
    pub fn name(self) -> &'static str {
        match self {
            Self::PowerSaver => "power-saver",
            Self::Balanced => "balanced",
            Self::Performance => "performance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PowerSaver => "Saver",
            Self::Balanced => "Balanced",
            Self::Performance => "Performance",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::PowerSaver => "leaf",
            Self::Balanced => "gauge",
            Self::Performance => "bolt",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub active: Profile,
    /// Saver to performance.
    pub profiles: Vec<Profile>,
}

/// The daemon under its current name, then its older one.
const SERVICES: [(&str, &str, &str); 2] = [
    (
        "org.freedesktop.UPower.PowerProfiles",
        "/org/freedesktop/UPower/PowerProfiles",
        "org.freedesktop.UPower.PowerProfiles",
    ),
    (
        "net.hadess.PowerProfiles",
        "/net/hadess/PowerProfiles",
        "net.hadess.PowerProfiles",
    ),
];

async fn proxy(connection: &zbus::Connection) -> Result<zbus::Proxy<'static>> {
    let mut error = None;
    for (service, path, interface) in SERVICES {
        let proxy = zbus::Proxy::new(connection, service, path, interface).await?;
        // A proxy is made for any name; only a property read tells if the daemon is there.
        match proxy.get_property::<String>("ActiveProfile").await {
            Ok(_) => return Ok(proxy),
            Err(e) => error = Some(e),
        }
    }
    Err(error.map_or_else(|| "no power profiles daemon".into(), Into::into))
}

/// `None` while there's no profiles daemon.
pub fn watch() -> futures::channel::mpsc::Receiver<Option<State>> {
    crate::runtime::stream(4, async |out| {
        crate::runtime::supervise("power profiles", Duration::from_secs(30), out, run).await
    })
}

async fn run(mut out: Sender<Option<State>>) -> Result {
    let connection = zbus::Connection::system().await?;
    let proxy = match proxy(&connection).await {
        Ok(proxy) => proxy,
        Err(e) => {
            out.send(None).await?;
            return Err(e);
        }
    };
    let mut changes = futures::stream::select(
        proxy
            .receive_property_changed::<String>("ActiveProfile")
            .await
            .map(|_| ()),
        proxy
            .receive_property_changed::<OwnedValue>("Profiles")
            .await
            .map(|_| ()),
    );
    loop {
        let active = proxy.get_property::<String>("ActiveProfile").await?;
        let listed: Vec<HashMap<String, OwnedValue>> = proxy.get_property("Profiles").await?;
        let names = listed
            .iter()
            .filter_map(|p| p.get("Profile"))
            .filter_map(|v| String::try_from(v.clone()).ok());
        out.send(state(&active, names)).await?;
        changes
            .next()
            .await
            .ok_or("power profiles daemon went away")?;
    }
}

fn state(active: &str, names: impl Iterator<Item = String>) -> Option<State> {
    let mut profiles: Vec<Profile> = names.filter_map(|n| Profile::from_name(&n)).collect();
    profiles.sort();
    profiles.dedup();
    Some(State {
        active: Profile::from_name(active)?,
        profiles,
    })
}

async fn set(profile: Profile) {
    let result = async {
        let connection = zbus::Connection::system().await?;
        let proxy = proxy(&connection).await?;
        proxy.set_property("ActiveProfile", profile.name()).await?;
        Result::Ok(())
    };
    if let Err(e) = result.await {
        eprintln!("power profiles: setting {}: {e}", profile.name());
    }
}

/// Rapid clicks only move the shown profile; the daemon gets the final choice once they stop,
/// since tlp-pd applies (and reports back) every profile it's sent, in order.
const APPLY_AFTER: Duration = Duration::from_millis(400);
/// The pick is shown until the daemon has caught up.
const SETTLE: Duration = Duration::from_secs(3);

/// The daemon's state with the last pick shown in place of its active profile while the daemon
/// catches up.
struct Shown {
    daemon: Option<State>,
    pending: Option<Profile>,
    /// Bumped on each pick, so only the last one's timers act.
    picks: u64,
}

static SHOWN: std::sync::Mutex<Shown> = std::sync::Mutex::new(Shown { daemon: None, pending: None, picks: 0 });
static SINK: std::sync::OnceLock<Box<dyn Fn(Option<State>) + Send + Sync>> = std::sync::OnceLock::new();

impl Shown {
    fn state(&self) -> Option<State> {
        let mut state = self.daemon.clone()?;
        state.active = self.pending.unwrap_or(state.active);
        Some(state)
    }
}

fn publish() {
    let state = SHOWN.lock().unwrap().state();
    if let Some(sink) = SINK.get() {
        sink(state);
    }
}

/// Calls `sink` with the profile to show (`None` while there's no daemon) on every change.
pub fn watch_shown(sink: impl Fn(Option<State>) + Send + Sync + 'static) {
    let _ = SINK.set(Box::new(sink));
    crate::runtime::forward(watch(), |daemon| {
        SHOWN.lock().unwrap().daemon = daemon;
        publish();
    });
}

/// Picks `profile`: shown at once, sent to the daemon once the clicks stop.
pub fn pick(profile: Profile) {
    let pick = {
        let mut shown = SHOWN.lock().unwrap();
        shown.pending = Some(profile);
        shown.picks += 1;
        shown.picks
    };
    publish();
    crate::runtime::detach(async move {
        tokio::time::sleep(APPLY_AFTER).await;
        if SHOWN.lock().unwrap().picks != pick {
            return;
        }
        set(profile).await;
        tokio::time::sleep(SETTLE).await;
        let mut shown = SHOWN.lock().unwrap();
        if shown.picks == pick {
            shown.pending = None;
            drop(shown);
            publish();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_profiles() {
        let names = ["performance", "balanced", "power-saver", "custom"].map(String::from);
        let read = state("balanced", names.into_iter()).unwrap();
        assert_eq!(read.active, Profile::Balanced);
        assert_eq!(
            read.profiles,
            [Profile::PowerSaver, Profile::Balanced, Profile::Performance]
        );
        assert!(state("custom", std::iter::empty()).is_none());
        for p in read.profiles {
            assert_eq!(Profile::from_name(p.name()), Some(p));
        }
    }
}
