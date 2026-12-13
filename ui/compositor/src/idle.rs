//! Lock after idle: when no one has touched the keyboard, pointer or touchpad
//! for `BRASA_LOCK_AFTER` seconds (default 300; 0 never), the session locks
//! through logind, the same way as Super+L and the bar's Lock screen item.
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

/// Default time without input before the session locks.
const DEFAULT_LOCK_AFTER: Duration = Duration::from_secs(5 * 60);

pub struct IdleState {
    /// The last keyboard, pointer, touchpad or touch input.
    pub last_activity: Instant,
    /// Lock after this long without input; `None` never.
    pub lock_after: Option<Duration>,
    /// Surfaces asking to keep the screen awake.
    inhibitors: Vec<WlSurface>,
}

impl Default for IdleState {
    fn default() -> Self {
        Self { last_activity: Instant::now(), lock_after: lock_after(std::env::var("BRASA_LOCK_AFTER").ok().as_deref()), inhibitors: Vec::new() }
    }
}

/// `BRASA_LOCK_AFTER` in seconds: unset or unreadable is the default, 0 never.
fn lock_after(value: Option<&str>) -> Option<Duration> {
    match value.map(|v| v.trim().parse::<u64>()) {
        Some(Ok(0)) => None,
        Some(Ok(secs)) => Some(Duration::from_secs(secs)),
        _ => Some(DEFAULT_LOCK_AFTER),
    }
}

impl IdleState {
    /// Someone used the keyboard, pointer or touchpad.
    pub fn activity(&mut self) {
        self.last_activity = Instant::now();
    }
}

/// Should the session lock now, given how long it has been idle?
fn due(idle_for: Duration, lock_after: Option<Duration>, locked: bool, inhibited: bool) -> bool {
    !locked && !inhibited && lock_after.is_some_and(|after| idle_for >= after)
}

/// Called twice a second: lock if idle long enough.
pub fn check(state: &mut Brasa) {
    state.idle.inhibitors.retain(|s| s.is_alive());
    let inhibited = state.idle.inhibitors.iter().any(|s| on_screen(state, s));
    if inhibited {
        // Watching counts as being there: the clock starts again afterwards.
        state.idle.activity();
        return;
    }
    if due(state.idle.last_activity.elapsed(), state.idle.lock_after, state.lock.locked, inhibited) {
        tracing::info!("idle for {:?}; locking", state.idle.last_activity.elapsed());
        state.idle.activity();
        crate::spawn(&["loginctl".into(), "lock-session".into()], &state.socket_name);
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
    fn reads_the_setting() {
        assert_eq!(lock_after(None), Some(DEFAULT_LOCK_AFTER));
        assert_eq!(lock_after(Some("60")), Some(Duration::from_secs(60)));
        assert_eq!(lock_after(Some("0")), None);
        assert_eq!(lock_after(Some("soon")), Some(DEFAULT_LOCK_AFTER));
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
