//! The screens, as the compositor describes them over wlr-output-management
//! (Brasa's compositor speaks it; so do sway and others). A separate Wayland
//! connection, dispatched on its own thread: every time the screens change the
//! compositor resends the whole list, and the page gets it as [`Event::Heads`].
//! Changes go back with [`Screens::apply`], and their outcome comes as
//! [`Event::Applied`]. Changes made this way aren't saved; the Displays page
//! writes the settings file for that.

use std::sync::{Arc, Mutex};

use futures::channel::mpsc;
use futures::stream::{BoxStream, StreamExt};
use wayland_client::{
    event_created_child,
    globals::{registry_queue_init, GlobalListContents},
    protocol::wl_registry::WlRegistry,
    Connection, Dispatch, Proxy, QueueHandle,
};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
    zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
    zwlr_output_head_v1::{self, ZwlrOutputHeadV1},
    zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
    zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
};

/// One way a screen can run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mode {
    pub width: i32,
    pub height: i32,
    /// mHz (0 when the screen doesn't say).
    pub refresh: i32,
    pub preferred: bool,
}

/// One connected screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Head {
    /// The connector, e.g. "HDMI-A-1".
    pub name: String,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    pub modes: Vec<Mode>,
    pub enabled: bool,
    /// Index into `modes`.
    pub current: Option<usize>,
    pub position: (i32, i32),
    pub scale: f64,
}

impl Head {
    /// The key its saved arrangement goes under: make, model and serial, or
    /// the connector when the screen doesn't say (as the compositor does).
    pub fn id(&self) -> String {
        let id = [&self.make, &self.model, &self.serial].iter().filter(|s| !s.is_empty()).map(|s| s.as_str()).collect::<Vec<_>>().join(" ");
        if id.is_empty() { self.name.clone() } else { id }
    }

    /// What to call it: make and model, else the description or connector.
    pub fn label(&self) -> String {
        let made = [&self.make, &self.model].iter().filter(|s| !s.is_empty() && s.as_str() != "Unknown").map(|s| s.as_str()).collect::<Vec<_>>().join(" ");
        if !made.is_empty() {
            made
        } else if !self.description.is_empty() {
            self.description.clone()
        } else {
            self.name.clone()
        }
    }

    pub fn mode(&self) -> Option<Mode> {
        self.current.and_then(|i| self.modes.get(i)).copied()
    }

    pub fn preferred(&self) -> Option<Mode> {
        self.modes.iter().find(|m| m.preferred).or(self.modes.first()).copied()
    }
}

/// What one screen should become.
#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub name: String,
    pub enabled: bool,
    /// Width, height, refresh in mHz.
    pub mode: Option<(i32, i32, i32)>,
    pub position: (i32, i32),
    pub scale: f64,
}

impl Setup {
    pub fn of(head: &Head) -> Setup {
        Setup {
            name: head.name.clone(),
            enabled: head.enabled,
            mode: head.mode().or(head.preferred()).map(|m| (m.width, m.height, m.refresh)),
            position: head.position,
            scale: if head.scale > 0.0 { head.scale } else { 1.0 },
        }
    }

    /// Its size in the layout (pixels divided by the scale).
    pub fn logical_size(&self) -> (i32, i32) {
        let (w, h, _) = self.mode.unwrap_or((1920, 1080, 0));
        ((w as f64 / self.scale).round() as i32, (h as f64 / self.scale).round() as i32)
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Connected; requests go through this.
    Ready(Screens),
    /// The screens, whenever they change.
    Heads(Vec<Head>),
    /// How the last apply went.
    Applied(Result<(), String>),
    /// No display settings here (another compositor), or the connection closed.
    Unavailable(String),
}

/// The connection to the compositor's display settings.
#[derive(Clone)]
pub struct Screens {
    inner: Arc<Mutex<Inner>>,
    conn: Connection,
    qh: QueueHandle<State>,
}

impl std::fmt::Debug for Screens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Screens")
    }
}

struct Entry {
    proxy: ZwlrOutputHeadV1,
    head: Head,
    modes: Vec<(ZwlrOutputModeV1, Mode)>,
    current: Option<ZwlrOutputModeV1>,
}

struct Inner {
    manager: ZwlrOutputManagerV1,
    serial: u32,
    entries: Vec<Entry>,
}

struct State {
    inner: Arc<Mutex<Inner>>,
    events: mpsc::UnboundedSender<Event>,
}

/// Connect and follow the screens. One stream per subscription.
pub fn watch() -> BoxStream<'static, Event> {
    match connect() {
        Ok(stream) => stream,
        Err(reason) => futures::stream::once(async move { Event::Unavailable(reason) }).boxed(),
    }
}

fn connect() -> Result<BoxStream<'static, Event>, String> {
    let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland display: {e}"))?;
    let (globals, mut queue) = registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let manager: ZwlrOutputManagerV1 = globals.bind(&qh, 1..=4, ()).map_err(|_| "this desktop doesn't offer display settings (wlr-output-management)".to_string())?;
    let inner = Arc::new(Mutex::new(Inner { manager, serial: 0, entries: Vec::new() }));
    let (tx, rx) = mpsc::unbounded();
    let _ = tx.unbounded_send(Event::Ready(Screens { inner: inner.clone(), conn: conn.clone(), qh }));
    let mut state = State { inner, events: tx };
    std::thread::spawn(move || {
        while queue.blocking_dispatch(&mut state).is_ok() {}
        let _ = state.events.unbounded_send(Event::Unavailable("the connection to the compositor closed".into()));
    });
    Ok(rx.boxed())
}

impl Screens {
    /// Ask for these setups (screens not listed stay as they are). The
    /// outcome comes as `Event::Applied`.
    pub fn apply(&self, setups: &[Setup]) -> Result<(), String> {
        let inner = self.inner.lock().unwrap();
        let config = inner.manager.create_configuration(inner.serial, &self.qh, ());
        for s in setups {
            let Some(e) = inner.entries.iter().find(|e| e.head.name == s.name) else {
                config.destroy();
                return Err(format!("{} is no longer connected", s.name));
            };
            if !s.enabled {
                config.disable_head(&e.proxy);
                continue;
            }
            let ch = config.enable_head(&e.proxy, &self.qh, ());
            if let Some((w, h, r)) = s.mode {
                match e.modes.iter().find(|(_, m)| m.width == w && m.height == h && m.refresh == r) {
                    Some((proxy, _)) => ch.set_mode(proxy),
                    None => ch.set_custom_mode(w, h, r),
                }
            }
            ch.set_position(s.position.0, s.position.1);
            ch.set_scale(s.scale);
        }
        config.apply();
        drop(inner);
        self.conn.flush().map_err(|e| e.to_string())
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrOutputManagerV1, ()> for State {
    fn event(state: &mut Self, _: &ZwlrOutputManagerV1, event: zwlr_output_manager_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        let mut inner = state.inner.lock().unwrap();
        match event {
            zwlr_output_manager_v1::Event::Head { head } => {
                inner.entries.push(Entry { proxy: head, head: Head { scale: 1.0, ..Head::default() }, modes: Vec::new(), current: None });
            }
            zwlr_output_manager_v1::Event::Done { serial } => {
                inner.serial = serial;
                let heads = inner
                    .entries
                    .iter()
                    .map(|e| Head {
                        modes: e.modes.iter().map(|(_, m)| *m).collect(),
                        current: e.current.as_ref().and_then(|c| e.modes.iter().position(|(p, _)| p == c)),
                        ..e.head.clone()
                    })
                    .collect();
                let _ = state.events.unbounded_send(Event::Heads(heads));
            }
            zwlr_output_manager_v1::Event::Finished => {
                let _ = state.events.unbounded_send(Event::Unavailable("the compositor stopped sending display settings".into()));
            }
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputManagerV1, [
        zwlr_output_manager_v1::EVT_HEAD_OPCODE => (ZwlrOutputHeadV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputHeadV1, ()> for State {
    fn event(state: &mut Self, proxy: &ZwlrOutputHeadV1, event: zwlr_output_head_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_output_head_v1::Event as E;
        let mut inner = state.inner.lock().unwrap();
        let Some(i) = inner.entries.iter().position(|e| &e.proxy == proxy) else { return };
        let e = &mut inner.entries[i];
        match event {
            E::Name { name } => e.head.name = name,
            E::Description { description } => e.head.description = description,
            E::Make { make } => e.head.make = make,
            E::Model { model } => e.head.model = model,
            E::SerialNumber { serial_number } => e.head.serial = serial_number,
            E::Mode { mode } => e.modes.push((mode, Mode::default())),
            E::Enabled { enabled } => {
                e.head.enabled = enabled != 0;
                if !e.head.enabled {
                    e.current = None;
                }
            }
            E::CurrentMode { mode } => e.current = Some(mode),
            E::Position { x, y } => e.head.position = (x, y),
            E::Scale { scale } => e.head.scale = scale,
            E::Finished => {
                let e = inner.entries.remove(i);
                if e.proxy.version() >= 3 {
                    e.proxy.release();
                }
            }
            _ => {}
        }
    }

    event_created_child!(State, ZwlrOutputHeadV1, [
        zwlr_output_head_v1::EVT_MODE_OPCODE => (ZwlrOutputModeV1, ()),
    ]);
}

impl Dispatch<ZwlrOutputModeV1, ()> for State {
    fn event(state: &mut Self, proxy: &ZwlrOutputModeV1, event: zwlr_output_mode_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_output_mode_v1::Event as E;
        let mut inner = state.inner.lock().unwrap();
        for e in &mut inner.entries {
            let Some(i) = e.modes.iter().position(|(p, _)| p == proxy) else { continue };
            match event {
                E::Size { width, height } => (e.modes[i].1.width, e.modes[i].1.height) = (width, height),
                E::Refresh { refresh } => e.modes[i].1.refresh = refresh,
                E::Preferred => e.modes[i].1.preferred = true,
                E::Finished => {
                    let (p, _) = e.modes.remove(i);
                    if e.current.as_ref() == Some(&p) {
                        e.current = None;
                    }
                    if p.version() >= 3 {
                        p.release();
                    }
                }
                _ => {}
            }
            return;
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationV1, ()> for State {
    fn event(state: &mut Self, config: &ZwlrOutputConfigurationV1, event: zwlr_output_configuration_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        use zwlr_output_configuration_v1::Event as E;
        let result = match event {
            E::Succeeded => Ok(()),
            E::Failed => Err("the screens couldn't be set up that way".to_string()),
            E::Cancelled => Err("the screens changed while applying; try again".to_string()),
            _ => return,
        };
        config.destroy();
        let _ = state.events.unbounded_send(Event::Applied(result));
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, ()> for State {
    fn event(_: &mut Self, _: &ZwlrOutputConfigurationHeadV1, _: zwlr_output_configuration_head_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_match_the_compositor() {
        let mut h = Head { name: "Virtual-1".into(), make: "QEMU".into(), model: "QEMU Monitor".into(), ..Head::default() };
        assert_eq!(h.id(), "QEMU QEMU Monitor");
        h.serial = "123".into();
        assert_eq!(h.id(), "QEMU QEMU Monitor 123");
        let bare = Head { name: "HDMI-A-1".into(), ..Head::default() };
        assert_eq!(bare.id(), "HDMI-A-1");
        assert_eq!(bare.label(), "HDMI-A-1");
    }

    #[test]
    fn logical_size_divides_by_the_scale() {
        let s = Setup { name: "A".into(), enabled: true, mode: Some((2560, 1440, 60_000)), position: (0, 0), scale: 1.25 };
        assert_eq!(s.logical_size(), (2048, 1152));
    }
}
