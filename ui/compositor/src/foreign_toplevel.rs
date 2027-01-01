//! The window list for docks and task bars: wlr-foreign-toplevel-management
//! (version 3), the protocol most Linux docks speak.
//!
//! Clients see every window's title, app id and state (focused, minimised,
//! maximised, full screen) and can ask to focus, minimise, restore, maximise or
//! close one. Brasa's dock uses it for its running dots and to bring windows
//! back. The list is synced once per event-loop turn: each window's last-sent
//! state is kept, and only changes go out.

use smithay::{
    desktop::Window,
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel,
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
        },
        wayland_server::{backend::ClientId, Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
    },
    utils::SERIAL_COUNTER,
    wayland::{compositor::with_states, shell::xdg::XdgToplevelSurfaceData},
};

use crate::{
    shell::{self, WindowData},
    state::Brasa,
};

const VERSION: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq)]
struct Snapshot {
    title: String,
    app_id: String,
    activated: bool,
    minimized: bool,
    maximized: bool,
    fullscreen: bool,
    outputs: Vec<Output>,
}

struct Entry {
    window: Window,
    handles: Vec<ZwlrForeignToplevelHandleV1>,
    sent: Snapshot,
}

#[derive(Default)]
pub struct ForeignToplevelState {
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    entries: Vec<Entry>,
}

impl ForeignToplevelState {
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<Brasa, ZwlrForeignToplevelManagerV1, ()>(VERSION, ());
        Self::default()
    }

    /// The window a client's handle stands for (for the dock's previews).
    pub fn window_for_handle(&self, handle: &ZwlrForeignToplevelHandleV1) -> Option<Window> {
        self.entries.iter().find(|e| e.handles.contains(handle)).map(|e| e.window.clone())
    }
}

fn snapshot(state: &Brasa, window: &Window) -> Snapshot {
    let Some(toplevel) = window.toplevel() else { return Snapshot::default() };
    let (title, app_id) = with_states(toplevel.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| {
                let d = d.lock().unwrap();
                (d.title.clone().unwrap_or_default(), d.app_id.clone().unwrap_or_default())
            })
            .unwrap_or_default()
    });
    let activated = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Activated));
    let (minimized, maximized) = WindowData::with(window, |d| (d.minimized, d.maximized));
    // A borderless window covering a screen counts as full screen (the dock
    // keeps out of a game's way either way).
    let fullscreen = crate::shell::covers_screen(&state.space, window);
    let outputs = if minimized { Vec::new() } else { state.space.outputs_for_element(window) };
    Snapshot { title, app_id, activated, minimized, maximized, fullscreen, outputs }
}

fn state_bytes(s: &Snapshot) -> Vec<u8> {
    use zwlr_foreign_toplevel_handle_v1::State;
    let mut v: Vec<u32> = Vec::new();
    if s.maximized {
        v.push(State::Maximized as u32);
    }
    if s.minimized {
        v.push(State::Minimized as u32);
    }
    if s.activated {
        v.push(State::Activated as u32);
    }
    if s.fullscreen {
        v.push(State::Fullscreen as u32);
    }
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// Send what changed between `old` and `new` to one handle (all of it when `old` is None).
fn send(handle: &ZwlrForeignToplevelHandleV1, old: Option<&Snapshot>, new: &Snapshot) {
    let Some(client) = handle.client() else { return };
    let mut changed = false;
    if old.map(|o| o.title != new.title).unwrap_or(true) {
        handle.title(new.title.clone());
        changed = true;
    }
    if old.map(|o| o.app_id != new.app_id).unwrap_or(true) {
        handle.app_id(new.app_id.clone());
        changed = true;
    }
    let old_outputs: &[Output] = old.map(|o| o.outputs.as_slice()).unwrap_or(&[]);
    for output in new.outputs.iter().filter(|o| !old_outputs.contains(o)) {
        for wl in output.client_outputs(&client) {
            handle.output_enter(&wl);
            changed = true;
        }
    }
    for output in old_outputs.iter().filter(|o| !new.outputs.contains(o)) {
        for wl in output.client_outputs(&client) {
            handle.output_leave(&wl);
            changed = true;
        }
    }
    let old_state = old.map(state_bytes);
    let new_state = state_bytes(new);
    if old_state.as_ref() != Some(&new_state) {
        handle.state(new_state);
        changed = true;
    }
    if changed {
        handle.done();
    }
}

fn new_handle(dh: &DisplayHandle, client: &Client, manager: &ZwlrForeignToplevelManagerV1) -> Option<ZwlrForeignToplevelHandleV1> {
    let handle = client.create_resource::<ZwlrForeignToplevelHandleV1, (), Brasa>(dh, manager.version(), ()).ok()?;
    manager.toplevel(&handle);
    Some(handle)
}

/// Bring every client's list up to date with the windows that exist now.
pub fn sync(state: &mut Brasa) {
    let dh = state.display_handle.clone();
    // Notification popups aren't windows to the dock.
    let windows: Vec<Window> = state.space.elements().chain(state.minimized.iter()).filter(|w| !crate::shell::is_notification(w)).cloned().collect();
    let mut entries = std::mem::take(&mut state.foreign_toplevels.entries);

    // Gone.
    entries.retain(|e| {
        let alive = windows.contains(&e.window);
        if !alive {
            for h in &e.handles {
                h.closed();
            }
        }
        alive
    });

    for window in &windows {
        let snap = snapshot(state, window);
        if let Some(entry) = entries.iter_mut().find(|e| &e.window == window) {
            if entry.sent != snap {
                for h in &entry.handles {
                    send(h, Some(&entry.sent), &snap);
                }
                entry.sent = snap;
            }
        } else {
            let mut handles = Vec::new();
            for manager in &state.foreign_toplevels.managers {
                let Some(client) = manager.client() else { continue };
                if let Some(h) = new_handle(&dh, &client, manager) {
                    send(&h, None, &snap);
                    handles.push(h);
                }
            }
            entries.push(Entry { window: window.clone(), handles, sent: snap });
        }
    }
    state.foreign_toplevels.entries = entries;
    // The same list for capture tools (sharing one window).
    crate::image_capture::sync(state, &windows);
}

impl GlobalDispatch<ZwlrForeignToplevelManagerV1, ()> for Brasa {
    fn bind(state: &mut Self, dh: &DisplayHandle, client: &Client, resource: New<ZwlrForeignToplevelManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        let manager = data_init.init(resource, ());
        for entry in &mut state.foreign_toplevels.entries {
            if let Some(h) = new_handle(dh, client, &manager) {
                send(&h, None, &entry.sent);
                entry.handles.push(h);
            }
        }
        state.foreign_toplevels.managers.push(manager);
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Brasa {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrForeignToplevelManagerV1,
        request: zwlr_foreign_toplevel_manager_v1::Request,
        _: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Request::Stop = request {
            state.foreign_toplevels.managers.retain(|m| m != resource);
            resource.finished();
        }
    }

    fn destroyed(state: &mut Self, _client: ClientId, resource: &ZwlrForeignToplevelManagerV1, _: &()) {
        state.foreign_toplevels.managers.retain(|m| m != resource);
    }
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Brasa {
    fn request(
        state: &mut Self,
        _client: &Client,
        resource: &ZwlrForeignToplevelHandleV1,
        request: zwlr_foreign_toplevel_handle_v1::Request,
        _: &(),
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Request;
        let window = state.foreign_toplevels.entries.iter().find(|e| e.handles.contains(resource)).map(|e| e.window.clone());
        let Some(window) = window else { return };
        match request {
            Request::Activate { .. } => {
                if WindowData::with(&window, |d| d.minimized) {
                    shell::restore_minimized(state, &window);
                } else {
                    shell::focus_window(state, &window, SERIAL_COUNTER.next_serial());
                }
            }
            Request::SetMinimized => shell::minimize(state, &window),
            Request::UnsetMinimized => shell::restore_minimized(state, &window),
            Request::SetMaximized => shell::set_maximized(state, &window, true),
            Request::UnsetMaximized => shell::set_maximized(state, &window, false),
            Request::SetFullscreen { output } => {
                let output = output.as_ref().and_then(Output::from_resource);
                shell::set_fullscreen(state, &window, true, output);
            }
            Request::UnsetFullscreen => shell::set_fullscreen(state, &window, false, None),
            Request::Close => {
                if let Some(t) = window.toplevel() {
                    t.send_close();
                }
            }
            Request::SetRectangle { .. } => {}
            Request::Destroy => {}
            _ => {}
        }
        sync(state);
    }

    fn destroyed(state: &mut Self, _client: ClientId, resource: &ZwlrForeignToplevelHandleV1, _: &()) {
        for e in &mut state.foreign_toplevels.entries {
            e.handles.retain(|h| h != resource);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_little_endian_u32s() {
        let s = Snapshot { activated: true, maximized: true, ..Default::default() };
        let b = state_bytes(&s);
        assert_eq!(b.len(), 8);
        assert_eq!(u32::from_le_bytes(b[0..4].try_into().unwrap()), zwlr_foreign_toplevel_handle_v1::State::Maximized as u32);
        assert_eq!(u32::from_le_bytes(b[4..8].try_into().unwrap()), zwlr_foreign_toplevel_handle_v1::State::Activated as u32);
        assert!(state_bytes(&Snapshot::default()).is_empty());
    }
}
