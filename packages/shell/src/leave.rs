//! How the shell's overlays leave the screen. Hyprland doesn't animate the shell's layers (the
//! `shell-no-anim` layer rule): the shell animates its own surfaces, entrances and exits, so the
//! two never run over each other (one panel replacing another stuttered), and nothing fades
//! unevenly (Hyprland's fade lost translucent glass long before opaque icons).
//!
//! Leaving takes three steps. The caller first draws its content without the compositor's blur
//! (the blur region wouldn't fade with it). A few frames later the content goes, playing its
//! exit (its `transition`, the entrance backwards); once that has played, the surface goes.

use std::time::Duration;

use rune::{OverlayHandle, Tx};

/// From dropping the blur to taking the content out, so a frame without the blur is surely the
/// content's last.
const UNBLUR: Duration = Duration::from_millis(40);
/// From taking the content out to hiding the surface: an exit (rune's default is 0.24 s) and a
/// frame or two to spare.
const EXIT: Duration = Duration::from_millis(300);

/// Takes `me`'s content out (`drop`) and then hides it, each step only while `leaving` still
/// holds (it wasn't shown again meanwhile). `hidden` runs once the surface is gone, to reset
/// what should start fresh, without animating. Call it after drawing the content unblurred.
pub fn leave<T: 'static>(me: OverlayHandle<T>, leaving: fn(&T) -> bool, drop: fn(&mut T), hidden: fn(&mut T)) {
    std::thread::spawn(move || {
        std::thread::sleep(UNBLUR);
        me.update(move |s, _| {
            if leaving(s) {
                drop(s);
            }
        });
        std::thread::sleep(EXIT);
        let hide = me.clone();
        me.update(move |s, _| {
            if !leaving(s) {
                return;
            }
            hide.hide();
            hide.after_hidden(move |s: &mut T, tx: &mut Tx| {
                if leaving(s) {
                    hidden(s);
                    tx.instant();
                }
            });
        });
    });
}
