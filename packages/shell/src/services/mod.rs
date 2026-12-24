//! Data sources: the compositor, the clock, the battery, the calendars, sound, what's playing.
//!
//! Each runs on a thread of its own and hands every new state to a sink. The sinks push it into
//! overlays with `OverlayHandle::update`, which is safe from any thread: rune queues the change
//! and the overlay's view runs again on the event loop. Only `media` (async zbus) runs on the
//! async runtime (`crate::runtime`).

pub mod agenda;
pub mod agents;
pub mod audio;
pub mod auth;
pub mod battery;
pub mod bluetooth;
pub mod brightness;
pub mod browser;
pub mod caffeine;
pub mod clock;
pub mod easyeffects;
pub mod hosts;
pub mod hyprland;
pub mod icons;
pub mod ipc;
pub mod kdeconnect;
pub mod lan_expose;
pub mod launcher;
pub mod media;
pub mod network;
pub mod notifications;
pub mod picker;
pub mod power_profiles;
pub mod privacy;
pub mod screenshot;
pub mod shelf;
pub mod tailscale;
pub mod tray;
mod wirehose;

use std::time::Duration;

use rune::{OverlayHandle, Tx};

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T = ()> = std::result::Result<T, Error>;

/// Runs `run` on a thread named `name`, starting it again `retry` after it fails, so a daemon
/// that restarts or starts late is picked up again. Logs each distinct failure once.
pub fn supervise(name: &'static str, retry: Duration, run: impl Fn() -> Result + Send + 'static) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let mut last_error = String::new();
            loop {
                if let Err(e) = run() {
                    let e = e.to_string();
                    if e != last_error {
                        eprintln!("{name}: {e}");
                        last_error = e;
                    }
                }
                std::thread::sleep(retry);
            }
        })
        .expect("spawn a service thread");
}

/// Runs a command for its side effect, logging a failure.
pub async fn spawn(program: &str, args: &[&str]) {
    match tokio::process::Command::new(program).args(args).status().await {
        Ok(s) if s.success() => {}
        Ok(s) => eprintln!("{program} {args:?}: {s}"),
        Err(e) => eprintln!("{program}: {e}"),
    }
}

/// Applies `f` to every overlay in `to`, as one change each.
pub fn each<T: 'static>(to: &[OverlayHandle<T>], f: impl Fn(&mut T, &mut Tx) + Clone + Send + 'static) {
    for handle in to {
        let f = f.clone();
        handle.update(move |s, tx| f(s, tx));
    }
}

/// Like [`each`] for data that merely refreshed: lands without animation. rune springs every
/// commit by default, and a timer-driven update that animates costs a burst of frames each time.
pub fn refresh<T: 'static>(to: &[OverlayHandle<T>], f: impl Fn(&mut T) + Clone + Send + 'static) {
    each(to, move |s, tx| {
        f(s);
        tx.instant();
    });
}
