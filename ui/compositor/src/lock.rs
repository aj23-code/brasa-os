//! Session lock (ext-session-lock-v1): a lock screen client (Brasa's is
//! `brasa-lock`) asks to lock; from then on only its lock surfaces are drawn
//! and get input, one per screen, until it unlocks.
//!
//! The lock is fail-safe: if the lock client dies while locked, the screen
//! stays blank and locked (nothing else is drawn or gets input), and the
//! compositor starts the lock screen again so the person can unlock.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use smithay::{
    delegate_session_lock,
    output::Output,
    reexports::wayland_server::protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    utils::SERIAL_COUNTER,
    wayland::session_lock::{LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker},
};

use crate::state::Brasa;

/// Wait this long after the lock client disappears before starting it again.
const RESTART_AFTER: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct LockState {
    /// Locked: draw and route input only to lock surfaces.
    pub locked: bool,
    /// The lock surfaces, by output name.
    pub surfaces: HashMap<String, LockSurface>,
    /// When the lock client was last seen gone (to restart it).
    gone_since: Option<Instant>,
}

impl LockState {
    /// The lock surface on this output, if it is alive.
    pub fn surface_for(&self, output: &Output) -> Option<&WlSurface> {
        self.surfaces.get(&output.name()).filter(|s| s.alive()).map(|s| s.wl_surface())
    }
}

/// The command that shows the lock screen (`BRASA_LOCKER`, default
/// `brasa-lock`), split on spaces.
pub fn locker_command() -> Vec<String> {
    std::env::var("BRASA_LOCKER").unwrap_or_else(|_| "brasa-lock".into()).split_whitespace().map(str::to_string).collect()
}

impl SessionLockHandler for Brasa {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.session_lock_state
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        tracing::info!("session locked");
        self.lock.locked = true;
        self.lock.gone_since = None;
        // The screens turn off a while after locking (settings: idle).
        self.idle.activity();
        // Nothing but the lock screen gets input from here on.
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, None, SERIAL_COUNTER.next_serial());
        }
        self.pointer.clone().motion(
            self,
            None,
            &smithay::input::pointer::MotionEvent { location: self.pointer.current_location(), serial: SERIAL_COUNTER.next_serial(), time: 0 },
        );
        // Outputs draw nothing but lock surfaces from the next frame, so the
        // lock can be confirmed now.
        confirmation.lock();
        self.queue_redraw_all();
    }

    fn unlock(&mut self) {
        tracing::info!("session unlocked");
        self.lock = LockState::default();
        crate::shell::focus_top_window(self);
        self.queue_redraw_all();
    }

    fn new_surface(&mut self, surface: LockSurface, wl_output: WlOutput) {
        let Some(output) = Output::from_resource(&wl_output) else { return };
        let size = self.space.output_geometry(&output).map(|g| g.size).unwrap_or_default();
        surface.with_pending_state(|s| s.size = Some((size.w as u32, size.h as u32).into()));
        surface.send_configure();
        let wl = surface.wl_surface().clone();
        self.lock.surfaces.insert(output.name(), surface);
        // The screen under the pointer (else any) gets the keyboard.
        let active = self.active_output().map(|o| o.name() == output.name()).unwrap_or(true);
        if active || self.seat.get_keyboard().and_then(|k| k.current_focus()).is_none() {
            if let Some(keyboard) = self.seat.get_keyboard() {
                keyboard.set_focus(self, Some(wl), SERIAL_COUNTER.next_serial());
            }
        }
        self.queue_redraw_all();
    }
}

delegate_session_lock!(Brasa);

/// The keyboard goes to a lock surface while locked: the one under the
/// pointer, else any.
pub fn focus(state: &mut Brasa) {
    let surface = state
        .active_output()
        .and_then(|o| state.lock.surface_for(&o).cloned())
        .or_else(|| state.lock.surfaces.values().find(|s| s.alive()).map(|s| s.wl_surface().clone()));
    if let Some(keyboard) = state.seat.get_keyboard() {
        keyboard.set_focus(state, surface, SERIAL_COUNTER.next_serial());
    }
}

/// Called each turn of the event loop: if locked and the lock client is gone,
/// start it again (the session stays locked meanwhile).
pub fn check(state: &mut Brasa) {
    if !state.lock.locked {
        return;
    }
    let alive = state.lock.surfaces.values().any(|s| s.alive());
    if alive {
        state.lock.gone_since = None;
        return;
    }
    let now = Instant::now();
    match state.lock.gone_since {
        None => state.lock.gone_since = Some(now),
        Some(since) if now - since >= RESTART_AFTER => {
            tracing::warn!("the lock screen went away while locked; starting it again");
            state.lock.surfaces.clear();
            state.lock.gone_since = Some(now + Duration::from_secs(5));
            crate::spawn(&locker_command(), &state.socket_name);
        }
        Some(_) => {}
    }
}
