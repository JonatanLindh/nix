//! `shell msg <command>`, from Hyprland binds: what each command does in the running shell.
//!
//! Commands that open a panel act on the focused monitor's bar; the media keys go to the player
//! the sound panel's now-playing card shows, so the keys and the card always agree. Commands for
//! parts not yet ported are logged and ignored.

use std::sync::{Arc, Mutex};

use rune::OverlayHandle;

use crate::bar::Bar;
use crate::panel::Kind;
use crate::services::ipc::Message;
use crate::services::media::{self, Track};

/// The focused monitor, for what opens outside a command (a notification's action).
static FOCUSED: Mutex<Option<String>> = Mutex::new(None);

/// Opens the Claude panel on the focused monitor's bar.
pub fn open_agents() {
    let focused = FOCUSED.lock().unwrap().clone();
    if let Some(screen) = crate::screens::on(focused.as_deref()) {
        screen.bar.update(|b, _| {
            if b.panel != Some(Kind::Agents) {
                b.agents_panel();
            }
        });
    }
}

/// What the dispatcher needs to know of the shell's state.
#[derive(Clone, Default)]
pub struct Seen(Arc<Mutex<Inner>>);

#[derive(Default)]
struct Inner {
    focused: Option<String>,
    track: Option<Track>,
}

impl Seen {
    pub fn focused(&self, monitor: Option<String>) {
        FOCUSED.lock().unwrap().clone_from(&monitor);
        self.0.lock().unwrap().focused = monitor;
    }

    pub fn track(&self, track: Option<Track>) {
        self.0.lock().unwrap().track = track;
    }
}

pub struct Commands {
    pub seen: Seen,
}

impl Commands {
    fn focused_bar(&self) -> Option<OverlayHandle<Bar>> {
        let focused = self.seen.0.lock().unwrap().focused.clone();
        crate::screens::on(focused.as_deref()).map(|s| s.bar)
    }

    pub fn run(&self, message: Message) {
        let panel = match message.command.as_str() {
            "calendar" => Some(Kind::Calendar),
            "sound" => Some(Kind::Sound),
            "network" => Some(Kind::Network),
            "bluetooth" => Some(Kind::Bluetooth),
            "power" => Some(Kind::Power),
            "notifications" => Some(Kind::Notifications),
            "tailscale" => Some(Kind::Tailscale),
            _ => None,
        };
        if let Some(kind) = panel {
            if let Some(bar) = self.focused_bar() {
                bar.update(move |b, _| b.toggle(kind));
            }
            return;
        }
        match message.command.as_str() {
            "picker" => crate::services::picker::pick(),
            "lock" => crate::lock::lock(),
            // Claude Code: `agents` toggles the panel, `task` opens the launcher for a new one,
            // `task REPO PROMPT` starts one.
            "agents" => {
                if let Some(bar) = self.focused_bar() {
                    bar.update(|b, _| b.agents_panel());
                }
            }
            "task" => match message.args.as_slice() {
                [repo, prompt @ ..] if !prompt.is_empty() => crate::runtime::detach(crate::services::agents::start_task(repo.clone(), prompt.join(" "))),
                _ => crate::launcher::toggle("task", self.seen.0.lock().unwrap().focused.clone()),
            },
            "task-show" => {
                if let Some(id) = message.args.first() {
                    crate::services::agents::open(id);
                }
            }
            "task-apply" | "task-discard" => {
                let Some(id) = message.args.first().cloned() else { return };
                if message.command == "task-apply" {
                    crate::runtime::detach(crate::services::agents::apply(id));
                } else {
                    crate::runtime::detach(crate::services::agents::discard(id));
                }
            }
            // Pinned hosts: `host NAME` opens its panel on the focused bar, `wake NAME` wakes
            // it, `send NAME FILE...` sends files there, `phone NAME ping|ring|clipboard|browse`.
            "host" => {
                let Some(name) = message.args.first().cloned() else { return };
                if let Some(bar) = self.focused_bar() {
                    bar.update(move |b, _| b.host_panel(name));
                }
            }
            "wake" => {
                if let Some(name) = message.args.first().cloned() {
                    crate::runtime::detach(crate::services::hosts::wake(name));
                }
            }
            "send" => {
                let mut args = message.args.into_iter();
                if let Some(name) = args.next() {
                    crate::runtime::detach(crate::services::hosts::send(name, args.collect()));
                }
            }
            "phone" => {
                let action = match message.args.get(1).map(String::as_str) {
                    Some("ping") => "ping",
                    Some("ring") => "ring",
                    Some("clipboard") => "clipboard",
                    Some("browse") => "browse",
                    other => return eprintln!("ipc: phone: unknown action {other:?}"),
                };
                if let Some(name) = message.args.first().cloned() {
                    crate::runtime::detach(crate::services::hosts::phone(name, action));
                }
            }
            // Claude's browser (`services::browser`): `browser-start` (the hook's, out of sight),
            // `browser-setup` (in sight, to install the extension), `browser-stop`,
            // `browser` (its workspace), `browser-bubble`, `browser-activity [DOING]` (the hook's),
            // `browser-tab URL` (the post-call hook's: the tab acted on),
            // `browser-doc URL|PATH` and `browser-show MESSAGE [--image PATH] [--open] [--doc]`
            // (`shell mcp`'s).
            "browser-start" => crate::services::browser::launch(),
            "browser-setup" => crate::services::browser::setup(),
            "browser-stop" => crate::services::browser::stop(),
            "browser" => crate::services::browser::toggle_workspace(),
            "browser-bubble" => crate::services::browser::toggle_bubble(self.seen.0.lock().unwrap().focused.clone()),
            "browser-activity" => crate::services::browser::activity(message.args.first().cloned()),
            "browser-doc" => {
                if let Some(target) = message.args.first().cloned() {
                    crate::services::browser::doc(target);
                }
            }
            "browser-tab" => {
                if let Some(url) = message.args.first().cloned() {
                    crate::services::browser::tab(url);
                }
            }
            "browser-show" => {
                let mut args = message.args.into_iter();
                let Some(text) = args.next() else { return eprintln!("ipc: browser-show: no message") };
                let (mut image, mut open, mut doc) = (None, false, false);
                while let Some(arg) = args.next() {
                    match arg.as_str() {
                        "--image" => image = args.next().map(std::path::PathBuf::from),
                        "--open" => open = true,
                        "--doc" => doc = true,
                        other => eprintln!("ipc: browser-show: unknown argument {other:?}"),
                    }
                }
                let focused = self.seen.0.lock().unwrap().focused.clone();
                crate::services::browser::show(text, image, open, doc, focused);
            }
            "dnd" => crate::notifications::toggle_dnd(),
            "session" => crate::session::toggle(self.seen.0.lock().unwrap().focused.clone()),
            "screenshot" => crate::screenshot::open(crate::screenshot::Mode::Selection),
            "screenshot-window" => crate::screenshot::open(crate::screenshot::Mode::Window),
            "screenshot-screen" => crate::screenshot::open(crate::screenshot::Mode::Screen),
            "shelf" => crate::shelf::toggle(self.seen.0.lock().unwrap().focused.clone()),
            // The clipboard onto the shelf.
            "paste" => crate::shelf::paste(self.seen.0.lock().unwrap().focused.clone()),
            // Files onto the shelf, where they are or moved into it, and ~/AddToShelf's now.
            "shelf-add" => crate::runtime::detach(crate::services::shelf::add(message.args)),
            "shelf-move" => crate::runtime::detach(crate::services::shelf::move_in(message.args)),
            "shelf-sync" => crate::runtime::detach(crate::services::shelf::sync()),
            "launcher" | "clip" | "op" => crate::launcher::toggle(&message.command, self.seen.0.lock().unwrap().focused.clone()),
            "play-pause" | "next" | "previous" => {
                let Some(player) = self.seen.0.lock().unwrap().track.as_ref().map(|t| t.player.clone()) else { return };
                match message.command.as_str() {
                    "play-pause" => crate::runtime::detach(media::play_pause(player)),
                    "next" => crate::runtime::detach(media::next(player)),
                    _ => crate::runtime::detach(media::previous(player)),
                }
            }
            other => eprintln!("ipc: {other:?} isn't ported yet"),
        }
    }
}
