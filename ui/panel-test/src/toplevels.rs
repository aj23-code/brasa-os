//! Open windows, from the compositor's window list (wlr-foreign-toplevel-
//! management, which Brasa's compositor provides). The dock uses it for its
//! running dots and to bring windows to the front or back from minimised.
//!
//! A separate Wayland connection, dispatched on its own thread; the dock reads
//! the list on its timer and sends requests directly.

use std::sync::{Arc, Mutex};

use wayland_client::{
    event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

/// One open window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toplevel {
    pub app_id: String,
    pub title: String,
    pub activated: bool,
    pub minimized: bool,
}

struct Entry {
    handle: ZwlrForeignToplevelHandleV1,
    pending: Toplevel,
    /// Set once the compositor has sent the window's first complete state.
    current: Option<Toplevel>,
}

#[derive(Default)]
struct Shared {
    entries: Vec<Entry>,
}

struct State {
    shared: Arc<Mutex<Shared>>,
}

pub struct Toplevels {
    shared: Arc<Mutex<Shared>>,
    seat: WlSeat,
    conn: Connection,
}

impl std::fmt::Debug for Toplevels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Toplevels")
    }
}

impl Toplevels {
    /// None when the compositor has no window list (Plasma doesn't offer this one).
    pub fn connect() -> Option<Toplevels> {
        let conn = Connection::connect_to_env().ok()?;
        let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
        let qh = queue.handle();
        let manager: ZwlrForeignToplevelManagerV1 = globals.bind(&qh, 1..=3, ()).ok()?;
        let seat: WlSeat = globals.bind(&qh, 1..=7, ()).ok()?;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let mut state = State { shared: shared.clone() };
        std::thread::spawn(move || {
            let _manager = manager;
            while queue.blocking_dispatch(&mut state).is_ok() {}
        });
        Some(Toplevels { shared, seat, conn })
    }

    pub fn list(&self) -> Vec<Toplevel> {
        self.shared.lock().unwrap().entries.iter().filter_map(|e| e.current.clone()).collect()
    }

    /// Bring a window of an app to the front (restoring it if minimised):
    /// a minimised one first, else one that isn't focused. False if the app
    /// has no window.
    pub fn activate(&self, matches: impl Fn(&str) -> bool) -> bool {
        let shared = self.shared.lock().unwrap();
        let windows: Vec<&Entry> = shared.entries.iter().filter(|e| e.current.as_ref().is_some_and(|t| matches(&t.app_id))).collect();
        let pick = windows
            .iter()
            .find(|e| e.current.as_ref().is_some_and(|t| t.minimized))
            .or_else(|| windows.iter().find(|e| e.current.as_ref().is_some_and(|t| !t.activated)))
            .or(windows.first());
        match pick {
            Some(e) => {
                e.handle.activate(&self.seat);
                let _ = self.conn.flush();
                true
            }
            None => false,
        }
    }
}

/// The state array: little-endian u32s.
fn parse_states(bytes: &[u8]) -> (bool, bool) {
    let mut activated = false;
    let mut minimized = false;
    for chunk in bytes.as_chunks::<4>().0 {
        let v = u32::from_le_bytes(*chunk);
        if v == zwlr_foreign_toplevel_handle_v1::State::Activated as u32 {
            activated = true;
        } else if v == zwlr_foreign_toplevel_handle_v1::State::Minimized as u32 {
            minimized = true;
        }
    }
    (activated, minimized)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSeat, ()> for State {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event {
            state.shared.lock().unwrap().entries.push(Entry { handle: toplevel, pending: Toplevel::default(), current: None });
        }
    }

    event_created_child!(State, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for State {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event;
        let mut shared = state.shared.lock().unwrap();
        let Some(i) = shared.entries.iter().position(|e| &e.handle == handle) else { return };
        match event {
            Event::Title { title } => shared.entries[i].pending.title = title,
            Event::AppId { app_id } => shared.entries[i].pending.app_id = app_id,
            Event::State { state } => {
                let (activated, minimized) = parse_states(&state);
                shared.entries[i].pending.activated = activated;
                shared.entries[i].pending.minimized = minimized;
            }
            Event::Done => {
                let mut current = shared.entries[i].pending.clone();
                // A window without an app id is known by its title instead, so
                // it still gets a dock entry (and can be brought back).
                if current.app_id.is_empty() {
                    current.app_id = current.title.clone();
                }
                shared.entries[i].current = Some(current);
            }
            Event::Closed => {
                let e = shared.entries.remove(i);
                e.handle.destroy();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_states;

    #[test]
    fn reads_the_state_array() {
        let bytes: Vec<u8> = [2u32, 1].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(parse_states(&bytes), (true, true));
        assert_eq!(parse_states(&[]), (false, false));
    }
}
