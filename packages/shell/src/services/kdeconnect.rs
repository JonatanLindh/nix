//! Phones over KDE Connect: what kdeconnectd (a user service) says about the paired devices the
//! hosts config names, and asking it to ping, ring, share or browse them. Its D-Bus API is per
//! device (`/modules/kdeconnect/devices/<id>`), with a path per plugin under it.
//!
//! State is read whole with `Properties.GetAll`, again whenever kdeconnectd emits any signal (a
//! device becoming reachable, the battery reporting, a property changing), and once a minute
//! anyway. Without the daemon every phone reads as unknown, and the watch tries again.

use std::collections::HashMap;
use std::time::Duration;

use futures::channel::mpsc::Sender;
use futures::{SinkExt, StreamExt};
use zbus::zvariant::OwnedValue;

use super::Result;

const SERVICE: &str = "org.kde.kdeconnect";

/// What the shell shows of a phone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Phone {
    /// As the phone calls itself ("Pixel 7 Pro").
    pub name: String,
    /// Connected now (on the LAN or by its Tailscale address).
    pub reachable: bool,
    pub paired: bool,
    /// We asked to pair and wait for the phone to accept.
    pub pair_requested: bool,
    /// Percent and charging, when the battery plugin has reported.
    pub battery: Option<(i32, bool)>,
    /// "LTE", "5G", ... and bars out of 4.
    pub signal: Option<(String, i32)>,
}

/// The phones by device id. A device kdeconnectd doesn't know is left out.
pub type Phones = HashMap<String, Phone>;

fn path(id: &str, plugin: &str) -> String {
    if plugin.is_empty() { format!("/modules/kdeconnect/devices/{id}") } else { format!("/modules/kdeconnect/devices/{id}/{plugin}") }
}

/// The phones `ids` as they change.
pub fn watch(ids: Vec<String>) -> futures::channel::mpsc::Receiver<Phones> {
    crate::runtime::stream(4, async move |out| {
        if ids.is_empty() {
            return;
        }
        crate::runtime::supervise("kdeconnect", Duration::from_secs(15), out, move |out| run(ids.clone(), out)).await
    })
}

async fn run(ids: Vec<String>, mut out: Sender<Phones>) -> Result {
    let connection = zbus::Connection::session().await?;
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(SERVICE)?.build();
    let mut signals = zbus::MessageStream::for_match_rule(rule, &connection, Some(64)).await?;
    let mut last = None;
    loop {
        let phones = read(&connection, &ids).await;
        if last.as_ref() != Some(&phones) {
            out.send(phones.clone()).await?;
            last = Some(phones);
        }
        // The next signal, or a minute; then a moment for its siblings to arrive (a reconnect
        // sends a burst), so one read covers them.
        if let Ok(None) = tokio::time::timeout(Duration::from_secs(60), signals.next()).await {
            return Err("kdeconnect: the signal stream ended".into());
        }
        let settle = tokio::time::sleep(Duration::from_millis(250));
        tokio::pin!(settle);
        loop {
            tokio::select! {
                _ = &mut settle => break,
                more = signals.next() => if more.is_none() { break },
            }
        }
    }
}

async fn read(connection: &zbus::Connection, ids: &[String]) -> Phones {
    let mut phones = Phones::new();
    for id in ids {
        if let Some(phone) = phone(connection, id).await {
            phones.insert(id.clone(), phone);
        }
    }
    phones
}

async fn all(connection: &zbus::Connection, path: &str, interface: &str) -> Option<HashMap<String, OwnedValue>> {
    let reply = connection
        .call_method(Some(SERVICE), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &(interface,))
        .await
        .ok()?;
    reply.body().deserialize().ok()
}

fn get<T: TryFrom<OwnedValue>>(props: &HashMap<String, OwnedValue>, name: &str) -> Option<T> {
    props.get(name).and_then(|v| v.try_clone().ok()).and_then(|v| T::try_from(v).ok())
}

async fn phone(connection: &zbus::Connection, id: &str) -> Option<Phone> {
    let device = all(connection, &path(id, ""), "org.kde.kdeconnect.device").await?;
    let reachable = get::<bool>(&device, "isReachable").unwrap_or(false);
    let mut phone = Phone {
        name: get::<String>(&device, "name").unwrap_or_default(),
        reachable,
        paired: get::<bool>(&device, "isPaired").unwrap_or(false),
        pair_requested: get::<bool>(&device, "isPairRequested").unwrap_or(false),
        battery: None,
        signal: None,
    };
    // Plugins only exist (and report) while the phone is connected and paired.
    if reachable && phone.paired {
        if let Some(b) = all(connection, &path(id, "battery"), "org.kde.kdeconnect.device.battery").await
            && get::<bool>(&b, "hasBattery").unwrap_or(false)
            && let Some(charge) = get::<i32>(&b, "charge").filter(|c| *c >= 0)
        {
            phone.battery = Some((charge, get::<bool>(&b, "isCharging").unwrap_or(false)));
        }
        if let Some(c) = all(connection, &path(id, "connectivity_report"), "org.kde.kdeconnect.device.connectivity_report").await
            && let Some(kind) = get::<String>(&c, "cellularNetworkType").filter(|k| !k.is_empty() && k != "Unknown")
        {
            phone.signal = Some((kind, get::<i32>(&c, "cellularNetworkStrength").unwrap_or(0)));
        }
    }
    Some(phone)
}

/// Calls `method` on device `id`'s `plugin` ("" for the device itself), with `args`.
async fn call<B>(id: &str, plugin: &str, interface: &str, method: &str, args: &B) -> anyhow::Result<()>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let connection = zbus::Connection::session().await?;
    connection
        .call_method(Some(SERVICE), path(id, plugin).as_str(), Some(interface), method, args)
        .await
        .map_err(|e| anyhow::anyhow!("KDE Connect: {}", short(&e)))?;
    Ok(())
}

/// A D-Bus error without the error name's noise.
fn short(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(_, Some(message), _) => message.clone(),
        other => other.to_string(),
    }
}

/// A ping notification on the phone.
pub async fn ping(id: String) -> anyhow::Result<()> {
    call(&id, "ping", "org.kde.kdeconnect.device.ping", "sendPing", &()).await
}

/// Rings the phone at full volume until it's found.
pub async fn ring(id: String) -> anyhow::Result<()> {
    call(&id, "findmyphone", "org.kde.kdeconnect.device.findmyphone", "ring", &()).await
}

/// Sends this machine's clipboard to the phone's.
pub async fn send_clipboard(id: String) -> anyhow::Result<()> {
    call(&id, "clipboard", "org.kde.kdeconnect.device.clipboard", "sendClipboard", &()).await
}

/// Sends files (as `file://` URLs) or links; the phone saves files to its downloads.
pub async fn share(id: String, urls: Vec<String>) -> anyhow::Result<()> {
    call(&id, "share", "org.kde.kdeconnect.device.share", "shareUrls", &(urls,)).await
}

/// Mounts the phone's storage (sshfs) and opens it in the file manager.
pub async fn browse(id: String) -> anyhow::Result<()> {
    call(&id, "sftp", "org.kde.kdeconnect.device.sftp", "startBrowsing", &()).await
}

/// Asks the phone to pair; it shows a request to accept.
pub async fn pair(id: String) -> anyhow::Result<()> {
    call(&id, "", "org.kde.kdeconnect.device", "requestPairing", &()).await
}
