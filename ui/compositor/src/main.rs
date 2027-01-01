//! brasa-compositor: Brasa's Wayland compositor, built on Smithay.
//!
//! One compositor for every edition, with two shell modes: kiosk (one app fills
//! the screen: the installer, Spark) and desktop (floating windows with Kindling
//! title bars, for Blaze and Forge). The bar, dock and other shell pieces are
//! separate Kindling programs drawn as layer-shell panels. See config.rs for the
//! command line and input.rs for the shortcuts.

mod anim;
mod night;
mod backend;
mod blur;
mod lock;
mod output_management;
mod config;
mod cursor;
mod decor;
mod edid;
mod foreign_toplevel;
mod grabs;
mod idle;
mod input;
mod render;
mod screencopy;
mod image_capture;
mod window_preview;
mod settings;
mod shell;
mod switcher;
mod state;
mod theme;
mod power;

use std::{ffi::OsStr, process::Command};

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};
use tracing::{info, warn};

use crate::{
    backend::Backend,
    config::{BackendKind, Config},
    state::Brasa,
};

fn main() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let config = match Config::from_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(msg) => {
            eprintln!("{msg}");
            std::process::exit(2);
        }
    };
    info!(mode = ?config.mode, backend = ?config.backend, "starting Brasa compositor");

    let mut event_loop: EventLoop<'static, Brasa> = EventLoop::try_new().expect("could not create the event loop");
    let display: Display<Brasa> = Display::new().expect("could not create the Wayland display");
    let dh = display.handle();
    let kind = config.backend;
    let spawn = config.spawn.clone();

    let backend = match kind {
        BackendKind::Nested => Backend::Uninit,
        BackendKind::Tty => match backend::udev::session() {
            Ok(b) => b,
            Err(err) => {
                eprintln!("brasa-compositor: no login session to draw on ({err}). Run it from a console login, or pass --nested inside another desktop.");
                std::process::exit(1);
            }
        },
    };

    let mut state = Brasa::new(display, event_loop.handle(), event_loop.get_signal(), config, backend);
    let started = match kind {
        BackendKind::Nested => backend::winit::init(&mut event_loop, &mut state, &dh),
        BackendKind::Tty => backend::udev::init(&mut event_loop, &mut state),
    };
    if let Err(err) = started {
        eprintln!("brasa-compositor: could not start the display: {err}");
        std::process::exit(1);
    }

    // Children find us through WAYLAND_DISPLAY; X11 apps through xwayland-satellite.
    std::env::set_var("WAYLAND_DISPLAY", &state.socket_name);
    std::env::set_var("XDG_SESSION_TYPE", "wayland");
    // Kindling panels use their light "liquid" tint only when we blur behind them.
    std::env::set_var("KINDLING_GLASS", if state.backend.blurs() { "liquid" } else { "solid" });
    if std::env::var_os("XDG_CURRENT_DESKTOP").is_none() {
        std::env::set_var("XDG_CURRENT_DESKTOP", "Brasa");
    }
    start_xwayland(&state.socket_name);
    export_environment();

    for cmd in &spawn {
        crate::spawn(cmd, &state.socket_name);
    }

    // Twice a second: re-read the settings if they changed, start the lock
    // screen again if it died while locked, and lock or turn the screens off
    // after idle.
    let _ = event_loop.handle().insert_source(
        smithay::reexports::calloop::timer::Timer::from_duration(std::time::Duration::from_millis(500)),
        |_, _, state| {
            crate::settings::check(state);
            crate::lock::check(state);
            crate::idle::check(state);
            crate::night::check(state);
            smithay::reexports::calloop::timer::TimeoutAction::ToDuration(std::time::Duration::from_millis(500))
        },
    );

    event_loop
        .run(None, &mut state, |state| {
            state.space.refresh();
            state.popups.cleanup();
            crate::foreign_toplevel::sync(state);
            let _ = state.display_handle.flush_clients();
        })
        .expect("event loop failed");
    info!("compositor stopped");
}

/// Start a program as a client of this compositor. It outlives nothing: when the
/// compositor exits, the session ends.
pub fn spawn(cmd: &[String], socket: &OsStr) {
    let Some((program, args)) = cmd.split_first() else { return };
    info!(?cmd, "starting");
    let mut command = Command::new(program);
    command.args(args).env("WAYLAND_DISPLAY", socket);
    // Children should not inherit our own nested-session variables.
    command.env_remove("WAYLAND_SOCKET");
    match command.spawn() {
        Ok(mut child) => {
            // Reap it when it exits so it doesn't linger as a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(err) => warn!(?cmd, "could not start: {err}"),
    }
}

/// X11 apps (Steam, older programs) run through xwayland-satellite when it is
/// installed: it is an ordinary Wayland client, so the compositor needs no X11
/// code of its own. Set BRASA_XWAYLAND=0 to turn it off.
fn start_xwayland(socket: &OsStr) {
    if std::env::var("BRASA_XWAYLAND").as_deref() == Ok("0") {
        return;
    }
    let found = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("xwayland-satellite").is_file()))
        .unwrap_or(false);
    if !found {
        info!("xwayland-satellite not installed; X11 apps won't run");
        return;
    }
    // The first free X display number.
    let n = (0..32).find(|n| !std::path::Path::new(&format!("/tmp/.X11-unix/X{n}")).exists() && !std::path::Path::new(&format!("/tmp/.X{n}-lock")).exists());
    let Some(n) = n else { return };
    let x_display = format!(":{n}");
    spawn(&["xwayland-satellite".into(), x_display.clone()], socket);
    std::env::set_var("DISPLAY", &x_display);
    info!(display = %x_display, "X11 apps through xwayland-satellite");
}

/// Tell D-Bus and systemd where the display is, so apps started by them (portals,
/// notifications, anything activated on demand) can reach it. The panels are
/// systemd services too, so this is also the environment of every app opened
/// from the dock or the app menu: the pointer theme and the session's app
/// settings (brasa-session) go along, or those apps miss them (Steam showed its
/// own pointer). SDL_VIDEODRIVER stays out: games bundle SDL builds too old for
/// its "wayland,x11" list.
fn export_environment() {
    let vars = [
        "WAYLAND_DISPLAY",
        "DISPLAY",
        "XDG_CURRENT_DESKTOP",
        "XDG_SESSION_TYPE",
        "XDG_SESSION_DESKTOP",
        "KINDLING_GLASS",
        "KINDLING_MODE",
        "ICED_BACKEND",
        "XCURSOR_THEME",
        "XCURSOR_SIZE",
        "XCURSOR_PATH",
        "GTK_USE_PORTAL",
        "MOZ_ENABLE_WAYLAND",
        "NIXOS_OZONE_WL",
        "QT_QPA_PLATFORM",
        "BRASA_TERMINAL",
    ];
    let present: Vec<&str> = vars.iter().copied().filter(|v| std::env::var_os(v).is_some()).collect();
    let ok = Command::new("dbus-update-activation-environment").arg("--systemd").args(&present).status();
    if ok.map(|s| !s.success()).unwrap_or(true) {
        info!("could not export the display to D-Bus (fine outside a full session)");
    }
}
