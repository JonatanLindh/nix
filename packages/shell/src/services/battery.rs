//! The laptop battery from UPower's display device, over blocking zbus on its own thread.

use std::time::Duration;

use super::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub percent: u32,
    pub charging: bool,
    /// Plugged in: charging, full, or holding charge.
    pub on_ac: bool,
    /// Seconds until full while charging, or until empty otherwise; 0 when UPower doesn't know.
    pub seconds_left: i64,
}

impl State {
    pub fn low(&self) -> bool {
        !self.on_ac && self.percent <= 15
    }

    /// "1h 20m left", "45m to full", or `None` when UPower has no estimate.
    pub fn time_left(&self) -> Option<String> {
        let s = self.seconds_left;
        if s <= 0 {
            return None;
        }
        let (h, m) = (s / 3600, ((s % 3600) as f64 / 60.).round() as i64);
        let hours = if h > 0 {
            format!("{h}h ")
        } else {
            String::new()
        };
        let what = if self.charging { "to full" } else { "left" };
        Some(format!("{hours}{m}m {what}"))
    }
}

#[zbus::proxy(
    interface = "org.freedesktop.UPower.Device",
    default_service = "org.freedesktop.UPower",
    default_path = "/org/freedesktop/UPower/devices/DisplayDevice"
)]
trait Device {
    #[zbus(property)]
    fn is_present(&self) -> zbus::Result<bool>;
    #[zbus(property)]
    fn power_supply(&self) -> zbus::Result<bool>;
    #[zbus(property, name = "Type")]
    fn kind(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn percentage(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn time_to_empty(&self) -> zbus::Result<i64>;
    #[zbus(property)]
    fn time_to_full(&self) -> zbus::Result<i64>;
}

// UPower's Device.Type and Device.State values.
const TYPE_BATTERY: u32 = 2;
const CHARGING: u32 = 1;
const FULLY_CHARGED: u32 = 4;
const PENDING_CHARGE: u32 = 5;
const PENDING_DISCHARGE: u32 = 6;

/// Calls `sink` on every change; `None` on a machine without a laptop battery.
pub fn watch(sink: impl Fn(Option<State>) + Send + 'static) {
    super::supervise("battery", Duration::from_secs(30), move || run(&sink));
}

fn run(sink: &impl Fn(Option<State>)) -> Result {
    let connection = zbus::blocking::Connection::system()?;
    let device = DeviceProxyBlocking::new(&connection)?;
    let state = match snapshot(&device) {
        // No UPower at all (a desktop without it): no battery, not a failure.
        Err(e) if e.to_string().contains("ServiceUnknown") => None,
        other => other?,
    };
    let laptop = state.is_some();
    sink(state);
    if !laptop {
        // Nothing will change on a desktop; don't hold a thread and a connection for it.
        std::thread::park();
        return Ok(());
    }
    // UPower sends PropertiesChanged for several properties at once; one snapshot per signal.
    let changes = zbus::blocking::fdo::PropertiesProxy::builder(&connection)
        .destination("org.freedesktop.UPower")?
        .path("/org/freedesktop/UPower/devices/DisplayDevice")?
        .build()?
        .receive_properties_changed()?;
    for _ in changes {
        sink(snapshot(&device)?);
    }
    Err("UPower went away".into())
}

fn snapshot(device: &DeviceProxyBlocking<'_>) -> Result<Option<State>> {
    let laptop = device.kind()? == TYPE_BATTERY && device.is_present()? && device.power_supply()?;
    if !laptop {
        return Ok(None);
    }
    let state = device.state()?;
    let charging = matches!(state, CHARGING | PENDING_CHARGE);
    Ok(Some(State {
        percent: device.percentage()?.round() as u32,
        charging,
        on_ac: charging || matches!(state, FULLY_CHARGED | PENDING_DISCHARGE),
        seconds_left: if charging { device.time_to_full()? } else { device.time_to_empty()? },
    }))
}
