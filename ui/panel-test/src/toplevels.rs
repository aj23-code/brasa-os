//! Open windows, from the compositor's window list (wlr-foreign-toplevel-
//! management, which Brasa's compositor provides). The dock uses it for its
//! running dots and to bring windows to the front or back from minimised.
//!
//! A separate Wayland connection, dispatched on its own thread; the dock reads
//! the list on its timer and sends requests directly.

use std::{
    collections::{HashMap, HashSet},
    os::unix::fs::FileExt,
    sync::{Arc, Mutex},
};

use wayland_client::{
    event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{
        wl_buffer::WlBuffer,
        wl_output::{self, WlOutput},
        wl_registry::WlRegistry,
        wl_seat::WlSeat,
        wl_shm::{self, WlShm},
        wl_shm_pool::WlShmPool,
    },
    Connection, Dispatch, Proxy, QueueHandle,
};

/// Brasa's window-preview protocol (ui/protocols), client side.
pub mod preview_protocol {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]
    use wayland_client;
    use wayland_client::protocol::*;
    use wayland_protocols_wlr::foreign_toplevel::v1::client::*;

    pub mod __interfaces {
        use wayland_client::backend as wayland_backend;
        use wayland_client::protocol::__interfaces::*;
        use wayland_protocols_wlr::foreign_toplevel::v1::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("../protocols/brasa-window-preview-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../protocols/brasa-window-preview-v1.xml");
}
use preview_protocol::{
    brasa_window_preview_frame_v1::{self, BrasaWindowPreviewFrameV1},
    brasa_window_preview_manager_v1::BrasaWindowPreviewManagerV1,
};

/// A window's picture: RGBA rows, and a number that goes up with each new one.
#[derive(Clone, Debug)]
pub struct Preview {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub generation: u64,
}
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

/// One open window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toplevel {
    /// The dock's own number for the window, fixed while it is open.
    pub id: u64,
    pub app_id: String,
    pub title: String,
    pub activated: bool,
    pub minimized: bool,
    /// Maximised or full screen: the dock hides itself while such a window
    /// is the focused one (on the main display).
    pub fills_screen: bool,
    /// The screens it is on, by connector ("DP-1").
    pub outputs: Vec<String>,
}

struct Entry {
    handle: ZwlrForeignToplevelHandleV1,
    pending: Toplevel,
    /// Set once the compositor has sent the window's first complete state.
    current: Option<Toplevel>,
    /// The screens it is on.
    on: Vec<WlOutput>,
}

#[derive(Default)]
struct Shared {
    entries: Vec<Entry>,
    /// The latest picture of each window that was asked for, by id.
    previews: HashMap<u64, Preview>,
    /// Windows whose picture is on its way (one at a time each).
    capturing: HashSet<u64>,
    generation: u64,
    /// The id the next window gets.
    next_id: u64,
    /// Every screen, with its connector name (wl_output 4).
    outputs: Vec<(WlOutput, String)>,
}

struct State {
    shared: Arc<Mutex<Shared>>,
    shm: Option<WlShm>,
}

/// A picture being taken: its window, and once the size is known the
/// shared-memory file and buffer it goes into.
struct Capture {
    id: u64,
    target: Mutex<Option<(std::fs::File, WlShmPool, WlBuffer, u32, u32, u32)>>,
}

pub struct Toplevels {
    shared: Arc<Mutex<Shared>>,
    seat: WlSeat,
    conn: Connection,
    qh: QueueHandle<State>,
    /// None when the compositor has no window pictures (not Brasa's).
    previews: Option<BrasaWindowPreviewManagerV1>,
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
        // Screens first, so windows' "on this screen" events can name them.
        let outputs: Vec<WlOutput> = globals.contents().with_list(|list| {
            list.iter()
                .filter(|g| g.interface == "wl_output" && g.version >= 4)
                .map(|g| globals.registry().bind::<WlOutput, _, _>(g.name, 4, &qh, ()))
                .collect()
        });
        let manager: ZwlrForeignToplevelManagerV1 = globals.bind(&qh, 1..=3, ()).ok()?;
        let seat: WlSeat = globals.bind(&qh, 1..=7, ()).ok()?;
        let previews: Option<BrasaWindowPreviewManagerV1> = globals.bind(&qh, 1..=1, ()).ok();
        let shm: Option<WlShm> = globals.bind(&qh, 1..=1, ()).ok();
        let shared = Arc::new(Mutex::new(Shared { outputs: outputs.into_iter().map(|o| (o, String::new())).collect(), ..Shared::default() }));
        let mut state = State { shared: shared.clone(), shm };
        std::thread::spawn(move || {
            let _manager = manager;
            while queue.blocking_dispatch(&mut state).is_ok() {}
        });
        Some(Toplevels { shared, seat, conn, qh, previews })
    }

    /// Ask for a new picture of a window, at most `max` buffer pixels each
    /// way; it turns up in `preview`. Ignored while one is on its way.
    pub fn request_preview(&self, id: u64, max: (u32, u32)) {
        let Some(manager) = &self.previews else { return };
        let mut shared = self.shared.lock().unwrap();
        if shared.capturing.contains(&id) {
            return;
        }
        let Some(e) = shared.entries.iter().find(|e| e.pending.id == id) else { return };
        let handle = e.handle.clone();
        shared.capturing.insert(id);
        drop(shared);
        manager.capture(&handle, max.0, max.1, &self.qh, Capture { id, target: Mutex::new(None) });
        let _ = self.conn.flush();
    }

    /// The latest picture of a window, if one was asked for.
    pub fn preview(&self, id: u64) -> Option<Preview> {
        self.shared.lock().unwrap().previews.get(&id).cloned()
    }

    pub fn list(&self) -> Vec<Toplevel> {
        let shared = self.shared.lock().unwrap();
        shared
            .entries
            .iter()
            .filter_map(|e| {
                let mut t = e.current.clone()?;
                t.outputs = e.on.iter().filter_map(|o| shared.outputs.iter().find(|(w, _)| w == o).map(|(_, n)| n.clone())).collect();
                Some(t)
            })
            .collect()
    }

    /// Bring one window to the front (back from minimised if it was).
    pub fn activate_window(&self, id: u64) {
        let shared = self.shared.lock().unwrap();
        if let Some(e) = shared.entries.iter().find(|e| e.pending.id == id) {
            e.handle.activate(&self.seat);
            let _ = self.conn.flush();
        }
    }

    /// Ask windows to close (their apps may ask to save first).
    pub fn close_windows(&self, ids: &[u64]) {
        let shared = self.shared.lock().unwrap();
        for e in shared.entries.iter().filter(|e| ids.contains(&e.pending.id)) {
            e.handle.close();
        }
        let _ = self.conn.flush();
    }

    /// A click on an app's dock icon: with one window, sends it down to the
    /// dock if it's the one in front, else brings it up; with several, brings
    /// one up as `activate` does (the dock's window picker comes later). False
    /// if the app has no window.
    pub fn click(&self, matches: impl Fn(&str) -> bool) -> bool {
        let shared = self.shared.lock().unwrap();
        let windows: Vec<&Entry> = shared.entries.iter().filter(|e| e.current.as_ref().is_some_and(|t| matches(&t.app_id))).collect();
        if let [only] = windows.as_slice() {
            if only.current.as_ref().is_some_and(|t| t.activated && !t.minimized) {
                only.handle.set_minimized();
                let _ = self.conn.flush();
                return true;
            }
        }
        drop(shared);
        self.activate(matches)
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

/// The state array: little-endian u32s. Activated, minimised, and
/// maximised or full screen.
fn parse_states(bytes: &[u8]) -> (bool, bool, bool) {
    use zwlr_foreign_toplevel_handle_v1::State as S;
    let mut activated = false;
    let mut minimized = false;
    let mut fills_screen = false;
    for chunk in bytes.as_chunks::<4>().0 {
        let v = u32::from_le_bytes(*chunk);
        if v == S::Activated as u32 {
            activated = true;
        } else if v == S::Minimized as u32 {
            minimized = true;
        } else if v == S::Maximized as u32 || v == S::Fullscreen as u32 {
            fills_screen = true;
        }
    }
    (activated, minimized, fills_screen)
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlOutput, ()> for State {
    fn event(state: &mut Self, output: &WlOutput, event: wl_output::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = event {
            if let Some(o) = state.shared.lock().unwrap().outputs.iter_mut().find(|(w, _)| w == output) {
                o.1 = name;
            }
        }
    }
}

impl Dispatch<BrasaWindowPreviewManagerV1, ()> for State {
    fn event(_: &mut Self, _: &BrasaWindowPreviewManagerV1, _: <BrasaWindowPreviewManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlShm, ()> for State {
    fn event(_: &mut Self, _: &WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlShmPool, ()> for State {
    fn event(_: &mut Self, _: &WlShmPool, _: <WlShmPool as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlBuffer, ()> for State {
    fn event(_: &mut Self, _: &WlBuffer, _: <WlBuffer as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

/// Save the picture of the first window whose app id contains `app` as a
/// PPM (on the dock's grey), for checking pictures by hand. Exit status.
pub fn dump_preview(app: &str, out: &str) -> i32 {
    let Some(t) = Toplevels::connect() else {
        eprintln!("no window list");
        return 1;
    };
    std::thread::sleep(std::time::Duration::from_millis(500));
    let list = t.list();
    let Some(w) = list.iter().find(|w| w.app_id.to_lowercase().contains(&app.to_lowercase())) else {
        eprintln!("no window for {app}; windows: {:?}", list.iter().map(|w| &w.app_id).collect::<Vec<_>>());
        return 1;
    };
    t.request_preview(w.id, (384, 240));
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        if let Some(p) = t.preview(w.id) {
            let mut ppm = format!("P6\n{} {}\n255\n", p.width, p.height).into_bytes();
            for px in p.rgba.chunks_exact(4) {
                let a = px[3] as u32;
                for c in &px[..3] {
                    ppm.push(((*c as u32 * a + 128 * (255 - a)) / 255) as u8);
                }
            }
            if let Err(e) = std::fs::write(out, ppm) {
                eprintln!("{out}: {e}");
                return 1;
            }
            eprintln!("{}x{} picture of {:?} ({}) saved", p.width, p.height, w.title, w.app_id);
            return 0;
        }
    }
    eprintln!("no picture came");
    1
}

/// A file only this process can reach, for a picture's pixels: made in the
/// runtime directory and unlinked straight away.
fn shm_file(len: u64) -> std::io::Result<std::fs::File> {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!("kindling-preview-{}-{n}", std::process::id()));
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
    let _ = std::fs::remove_file(&path);
    file.set_len(len)?;
    Ok(file)
}

/// Premultiplied ARGB8888 rows (B, G, R, A in memory) with a stride, as
/// packed straight RGBA (what iced takes).
pub fn argb_to_rgba(src: &[u8], width: usize, height: usize, stride: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for px in src[y * stride..y * stride + width * 4].chunks_exact(4) {
            let a = px[3];
            let straight = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
            out.extend_from_slice(&[straight(px[2]), straight(px[1]), straight(px[0]), a]);
        }
    }
    out
}

impl Dispatch<BrasaWindowPreviewFrameV1, Capture> for State {
    fn event(state: &mut Self, frame: &BrasaWindowPreviewFrameV1, event: brasa_window_preview_frame_v1::Event, capture: &Capture, _: &Connection, qh: &QueueHandle<Self>) {
        use brasa_window_preview_frame_v1::Event;
        let finish = |state: &mut Self, picture: Option<Preview>| {
            if let Some((_, pool, buffer, ..)) = capture.target.lock().unwrap().take() {
                buffer.destroy();
                pool.destroy();
            }
            frame.destroy();
            let mut shared = state.shared.lock().unwrap();
            shared.capturing.remove(&capture.id);
            if let Some(mut p) = picture {
                shared.generation += 1;
                p.generation = shared.generation;
                shared.previews.insert(capture.id, p);
            }
        };
        match event {
            Event::Buffer { width, height, stride } => {
                let len = stride as u64 * height as u64;
                let made = state.shm.as_ref().zip(shm_file(len).ok()).filter(|_| width > 0 && height > 0 && stride >= width * 4);
                let Some((shm, file)) = made else {
                    finish(state, None);
                    return;
                };
                use std::os::fd::AsFd;
                let pool = shm.create_pool(file.as_fd(), len as i32, qh, ());
                let buffer = pool.create_buffer(0, width as i32, height as i32, stride as i32, wl_shm::Format::Argb8888, qh, ());
                frame.copy(&buffer);
                *capture.target.lock().unwrap() = Some((file, pool, buffer, width, height, stride));
            }
            Event::Ready => {
                let picture = capture.target.lock().unwrap().as_ref().and_then(|(file, _, _, w, h, stride)| {
                    let mut bytes = vec![0u8; (*stride * *h) as usize];
                    file.read_exact_at(&mut bytes, 0).ok()?;
                    let rgba = argb_to_rgba(&bytes, *w as usize, *h as usize, *stride as usize);
                    Some(Preview { width: *w, height: *h, rgba: Arc::new(rgba), generation: 0 })
                });
                finish(state, picture);
            }
            Event::Failed => finish(state, None),
        }
    }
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
            let mut shared = state.shared.lock().unwrap();
            shared.next_id += 1;
            let pending = Toplevel { id: shared.next_id, ..Toplevel::default() };
            shared.entries.push(Entry { handle: toplevel, pending, current: None, on: Vec::new() });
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
                let (activated, minimized, fills_screen) = parse_states(&state);
                shared.entries[i].pending.activated = activated;
                shared.entries[i].pending.minimized = minimized;
                shared.entries[i].pending.fills_screen = fills_screen;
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
            Event::OutputEnter { output } => {
                if !shared.entries[i].on.contains(&output) {
                    shared.entries[i].on.push(output);
                }
            }
            Event::OutputLeave { output } => shared.entries[i].on.retain(|o| o != &output),
            Event::Closed => {
                let e = shared.entries.remove(i);
                shared.previews.remove(&e.pending.id);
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
        assert_eq!(parse_states(&bytes), (true, true, false));
        assert_eq!(parse_states(&[]), (false, false, false));
        // Maximised (0) and full screen (3) both fill the screen.
        let maximized: Vec<u8> = [0u32, 2].iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(parse_states(&maximized), (true, false, true));
        assert_eq!(parse_states(&3u32.to_le_bytes()), (false, false, true));
    }
}
