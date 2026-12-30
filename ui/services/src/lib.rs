//! Live system state for Brasa's shell: the data behind the menu bar's status
//! menus, and the actions they take.
//!
//! | Area      | Source                                   | Crate module |
//! |-----------|------------------------------------------|--------------|
//! | Network   | NetworkManager (D-Bus, system bus)       | `network`    |
//! | Bluetooth | BlueZ (D-Bus, system bus)                | `bluetooth`  |
//! | Sound     | PipeWire through WirePlumber's `wpctl`   | `sound`      |
//! | Battery   | UPower and power-profiles-daemon (D-Bus) | `power`      |
//! | Media     | MPRIS players (D-Bus, session bus)       | `media`      |
//! | Notifications | Brasa's own server (D-Bus, session bus) | `notifications` |
//! | Power, About | systemd-logind (D-Bus), os-release, /proc | `system` |
//! | Accounts  | AccountsService (D-Bus, system bus)      | `users` |
//! | Keyring   | oo7's socket (`/run/user/UID/oo7-pam.sock`) | `keyring` |
//! | Tray      | apps' StatusNotifierItems (D-Bus, session bus; the bar is the watcher) | `tray` |
//!
//! `portal` is the other way round: Brasa's settings portal backend, which
//! tells apps Kindling's preferences (binary `brasa-portal`). `polkit` is
//! the session's polkit agent (binary `brasa-polkit-agent`), which starts the
//! admin prompt when an app needs administrator rights.
//!
//! [`watch`] gives one stream of [`Update`]s: each area sends its full state
//! when it starts and again whenever it changes (D-Bus signals, with a slow
//! timer as a fallback; sound is polled). Each area's actions are async
//! functions in its module. A missing service (no BlueZ, no battery) is simply
//! reported as absent, never as an error.

pub mod app_themes;
pub mod bluetooth;
pub mod cosmic_settings;
pub mod keyring;
pub mod media;
pub mod network;
pub mod notifications;
pub mod polkit;
pub mod portal;
pub mod power;
pub mod sound;
pub mod system;
pub mod printers;
pub mod time;
pub mod tray;
pub mod updates;
pub mod users;
mod util;

use futures::{channel::mpsc, Stream, StreamExt};

/// The error the actions return (D-Bus), for callers without zbus of their own.
pub use zbus::Error as ZbusError;

/// A fresh state for one area.
#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Network(network::State),
    Bluetooth(bluetooth::State),
    Sound(sound::State),
    Power(power::State),
    Media(media::State),
    Notifications(notifications::State),
}

/// Every area's state, now and on each change. Must be polled on a tokio
/// runtime (iced's is one).
pub fn watch() -> impl Stream<Item = Update> + Send + 'static {
    futures::stream::once(async {
        let (tx, rx) = mpsc::channel(32);
        tokio::spawn(network::watch(tx.clone()));
        tokio::spawn(bluetooth::watch(tx.clone()));
        tokio::spawn(sound::watch(tx.clone()));
        tokio::spawn(power::watch(tx.clone()));
        tokio::spawn(media::watch(tx.clone()));
        tokio::spawn(notifications::watch(tx));
        rx
    })
    .flatten()
}
