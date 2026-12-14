//! Idle: when no one has touched the keyboard, pointer or touchpad for a
//! while, the session locks through logind (the same way as Super+L and the
//! bar's Lock screen item), and later the screens turn off; any input turns
//! them on again. The times come from Brasa's settings (`[idle]`: lock after
//! 5 minutes, screens off after 10, or 1 minute once locked);
//! `BRASA_LOCK_AFTER` (seconds, 0 never) overrides the lock time.
//!
//! After `sleep_after` the computer sleeps (once per idle stretch).
//!
//! Apps keep the screen awake while they show something worth watching (a
//! video, a slideshow) with the idle-inhibit protocol; that counts only while
//! the app's window is on screen.

use std::time::{Duration, Instant};

use smithay::{
    delegate_idle_inhibit,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    wayland::{compositor::get_parent, idle_inhibit::IdleInhibitHandler},
};

use crate::state::Brasa;

pub struct IdleState {
    /// The last keyboard, pointer, touchpad or touch input.
    pub last_activity: Instant,
    /// `BRASA_LOCK_AFTER`, if set: overrides the saved lock time.
    lock_override: Option<Option<Duration>>,
    /// Surfaces asking to keep the screen awake.
    inhibitors: Vec<WlSurface>,
    /// The screens are off.
    pub screens_off: bool,
    /// Sleep was asked for in this idle stretch.
    slept: bool,
}

impl Default for IdleState {
    fn default() -> Self {
        Self { last_activity: Instant::now(), lock_override: lock_override(std::env::var("BRASA_LOCK_AFTER").ok().as_deref()), inhibitors: Vec::new(), screens_off: false, slept: false }
    }
}

/// `BRASA_LOCK_AFTER` in seconds (0 never); unset or unreadable: no override.
fn lock_override(value: Option<&str>) -> Option<Option<Duration>> {
    let secs = value?.trim().parse::<u64>().ok()?;
    Some(brasa_config::after(secs))
}

impl IdleState {
    /// Someone used the keyboard, pointer or touchpad.
    pub fn activity(&mut self) {
        self.last_activity = Instant::now();
        self.slept = false;
    }
}

/// Should the session lock now, given how long it has been idle?
fn due(idle_for: Duration, lock_after: Option<Duration>, locked: bool, inhibited: bool) -> bool {
    !locked && !inhibited && lock_after.is_some_and(|after| idle_for >= after)
}

/// Someone used the keyboard, pointer or touchpad: turn the screens back on.
pub fn wake(state: &mut Brasa) {
    state.idle.activity();
    if state.idle.screens_off {
        state.idle.screens_off = false;
        crate::backend::set_screens_on(state, true);
    }
}

/// Called twice a second: lock, or turn the screens off, if idle long enough.
pub fn check(state: &mut Brasa) {
    state.idle.inhibitors.retain(|s| s.is_alive());
    let inhibited = state.idle.inhibitors.iter().any(|s| on_screen(state, s));
    if inhibited {
        // Watching counts as being there: the clock starts again afterwards.
        state.idle.activity();
        return;
    }
    let idle_for = state.idle.last_activity.elapsed();
    let lock_after = state.idle.lock_override.unwrap_or_else(|| brasa_config::after(state.settings.idle.lock_after));
    if due(idle_for, lock_after, state.lock.locked, inhibited) {
        tracing::info!("idle for {idle_for:?}; locking");
        // The time to the screens turning off starts again from the lock.
        state.idle.activity();
        crate::spawn(&["loginctl".into(), "lock-session".into()], &state.socket_name);
        return;
    }
    let idle = &state.settings.idle;
    let off_after = brasa_config::after(if state.lock.locked { idle.screen_off_when_locked } else { idle.screen_off_after });
    if !state.idle.screens_off && off_after.is_some_and(|after| idle_for >= after) {
        tracing::info!("idle for {idle_for:?}; turning the screens off");
        state.idle.screens_off = true;
        crate::backend::set_screens_on(state, false);
    }
    // Sleep (the lock screen comes up first: brasa-lockd locks before sleep).
    let sleep_after = brasa_config::after(state.settings.idle.sleep_after);
    if !state.idle.slept && sleep_after.is_some_and(|after| idle_for >= after) {
        state.idle.slept = true;
        crate::power::act(state, brasa_config::PowerAction::Sleep, "idle; sleeping");
    }
}

/// Is this surface (or the window or panel it belongs to) showing?
fn on_screen(state: &Brasa, surface: &WlSurface) -> bool {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    state.space.elements().any(|w| w.toplevel().is_some_and(|t| t.wl_surface() == &root)) || state.output_for_layer(&root).is_some()
}

impl IdleInhibitHandler for Brasa {
    fn inhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        self.idle.inhibitors.retain(|s| s != &surface);
    }
}

delegate_idle_inhibit!(Brasa);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_override() {
        assert_eq!(lock_override(None), None);
        assert_eq!(lock_override(Some("60")), Some(Some(Duration::from_secs(60))));
        assert_eq!(lock_override(Some("0")), Some(None));
        assert_eq!(lock_override(Some("soon")), None);
    }

    #[test]
    fn locks_only_when_idle_unlocked_and_uninhibited() {
        let after = Some(Duration::from_secs(300));
        assert!(due(Duration::from_secs(300), after, false, false));
        assert!(!due(Duration::from_secs(299), after, false, false));
        assert!(!due(Duration::from_secs(900), after, true, false));
        assert!(!due(Duration::from_secs(900), after, false, true));
        assert!(!due(Duration::from_secs(900), None, false, false));
    }
}
