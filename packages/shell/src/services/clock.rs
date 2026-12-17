//! The local time.
//!
//! Ticks every second rather than sleeping to the next minute: a monotonic sleep doesn't count
//! time spent suspended, so a minute-long sleep can leave the clock stale for up to a minute
//! after resume. The tick is nearly free: the time goes into a `LiveText`, which wakes nothing
//! when the string is unchanged, and the date only reaches the view when it changes.

use std::time::Duration;

use chrono::{DateTime, Local};

/// Calls `tick` with the time now and then about once a second.
pub fn watch(mut tick: impl FnMut(DateTime<Local>) + Send + 'static) {
    std::thread::Builder::new()
        .name("clock".into())
        .spawn(move || {
            loop {
                let now = Local::now();
                tick(now);
                // Just past the next second, so a minute rolls over on time.
                let into = now.timestamp_subsec_millis() as u64;
                std::thread::sleep(Duration::from_millis(1005 - into.min(1000)));
            }
        })
        .expect("spawn the clock");
}
