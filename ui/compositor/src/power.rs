//! The power button and a laptop's lid, handled by the session rather than
//! logind, so each person's choice in Settings (`[power]`) applies: sleep,
//! shut down, lock, or nothing. The compositor holds logind's
//! `handle-power-key` and `handle-lid-switch` inhibitor locks through a
//! `systemd-inhibit` child that dies with it; if that can't start, logind
//! keeps handling both as before. Closing the lid does nothing while another
//! screen is on (docked), like logind.
//!
//! Sleep after idle (`[idle] sleep_after`) also ends up here.

use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};

use brasa_config::PowerAction;

use crate::state::Brasa;

/// Take the power button and lid from logind (desktop mode only).
pub fn take_over() -> Option<Child> {
    let mut command = Command::new("systemd-inhibit");
    command
        .args(["--what=handle-power-key:handle-lid-switch", "--who=Brasa", "--why=Brasa handles the power button and lid itself", "--mode=block", "sleep", "infinity"])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    // SAFETY: prctl is async-signal-safe; it only asks the kernel to end the
    // child when the compositor goes, so logind gets the keys back.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    match command.spawn() {
        Ok(child) => {
            tracing::info!("handling the power button and lid");
            Some(child)
        }
        Err(e) => {
            tracing::warn!("logind keeps the power button and lid: {e}");
            None
        }
    }
}

/// Carry out a choice.
pub fn act(state: &Brasa, action: PowerAction, why: &str) {
    let cmd: &[&str] = match action {
        PowerAction::Sleep => &["systemctl", "suspend"],
        PowerAction::ShutDown => &["systemctl", "poweroff"],
        PowerAction::Lock => &["loginctl", "lock-session"],
        PowerAction::Nothing => return,
    };
    tracing::info!(?action, "{why}");
    let cmd: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    crate::spawn(&cmd, &state.socket_name);
}

/// The power button was pressed.
pub fn button(state: &Brasa) {
    if state.power_keys.is_some() {
        act(state, state.settings.power.power_button, "power button");
    }
}

/// The lid was closed.
pub fn lid_closed(state: &Brasa) {
    if state.power_keys.is_none() {
        return;
    }
    if docked(state.space.outputs().count()) {
        tracing::info!("lid closed while docked; nothing to do");
        return;
    }
    act(state, state.settings.power.lid, "lid closed");
}

/// With another screen on, closing the lid leaves the computer running.
fn docked(screens_on: usize) -> bool {
    screens_on > 1
}

#[cfg(test)]
mod tests {
    #[test]
    fn docked_means_another_screen() {
        assert!(!super::docked(1));
        assert!(super::docked(2));
    }
}
