//! Where frames go and input comes from: real screens through DRM and libinput
//! (`udev`), or a window on another desktop (`winit`, for development).

pub mod udev;
pub mod winit;

use smithay::{
    backend::{allocator::dmabuf::Dmabuf, renderer::ImportDma},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
};

use crate::state::Brasa;

pub enum Backend {
    /// Before the nested window exists.
    Uninit,
    Winit(winit::WinitData),
    Udev(udev::UdevData),
}

impl Backend {
    pub fn seat_name(&self) -> String {
        match self {
            Backend::Udev(u) => u.seat_name(),
            _ => "seat0".into(),
        }
    }

    /// Glass panels get blur (and the rest of liquid glass): any GPU but a
    /// software one, unless BRASA_NO_BLUR is set.
    pub fn blurs(&self) -> bool {
        let gpu = match self {
            Backend::Udev(u) => u.has_hardware_gpu(),
            Backend::Winit(_) => true,
            Backend::Uninit => false,
        };
        gpu && std::env::var_os("BRASA_NO_BLUR").is_none()
    }

    pub fn early_import(&mut self, _surface: &WlSurface) {}

    /// The renderer, for drawing outside a frame (a closing window's picture).
    pub fn renderer(&mut self) -> Option<&mut smithay::backend::renderer::gles::GlesRenderer> {
        match self {
            Backend::Winit(w) => Some(w.backend.renderer()),
            Backend::Udev(u) => u.renderer(),
            Backend::Uninit => None,
        }
    }

    pub fn import_dmabuf(&mut self, dmabuf: &Dmabuf) -> bool {
        match self {
            Backend::Winit(w) => w.backend.renderer().import_dmabuf(dmabuf, None).is_ok(),
            Backend::Udev(u) => u.renderer().map(|r| r.import_dmabuf(dmabuf, None).is_ok()).unwrap_or(false),
            Backend::Uninit => false,
        }
    }
}

pub fn queue_redraw(state: &mut Brasa, output: &Output) {
    match &mut state.backend {
        Backend::Winit(w) => w.backend.window().request_redraw(),
        Backend::Udev(_) => udev::queue_redraw(state, output),
        Backend::Uninit => {}
    }
}

/// Night light: show every screen at `kelvin` (6500: unchanged).
pub fn set_temperature(state: &mut Brasa, kelvin: u32) {
    if let Backend::Udev(u) = &mut state.backend {
        u.set_temperature(kelvin);
    }
}

pub fn change_vt(state: &mut Brasa, vt: i32) {
    if let Backend::Udev(u) = &mut state.backend {
        u.change_vt(vt);
    }
}

/// Every connected screen, for display tools (wlr-output-management).
pub fn heads(state: &Brasa) -> Vec<crate::output_management::HeadState> {
    match &state.backend {
        Backend::Udev(_) => udev::heads(state),
        // Nested: the one window, as it is; it can't be changed from here.
        _ => state
            .space
            .outputs()
            .map(|o| {
                let mode = o.current_mode();
                crate::output_management::HeadState {
                    name: o.name(),
                    description: o.description(),
                    make: o.physical_properties().make,
                    model: o.physical_properties().model,
                    serial: String::new(),
                    size_mm: (0, 0),
                    modes: mode.map(|m| crate::output_management::ModeState { width: m.size.w, height: m.size.h, refresh: m.refresh, preferred: true }).into_iter().collect(),
                    enabled: true,
                    current: mode.map(|_| 0),
                    position: state.space.output_geometry(o).map(|g| (g.loc.x, g.loc.y)).unwrap_or((0, 0)),
                    scale: o.current_scale().fractional_scale(),
                }
            })
            .collect(),
    }
}

/// Change screens (see `udev::apply_heads`).
pub fn apply_heads(state: &mut Brasa, changes: &[crate::output_management::HeadChange], test_only: bool) -> Result<(), String> {
    match &state.backend {
        Backend::Udev(_) => udev::apply_heads(state, changes, test_only),
        _ => {
            crate::output_management::check(&heads(state), changes)?;
            if test_only { Ok(()) } else { Err("a nested window's screen can't be changed".into()) }
        }
    }
}

/// Every input device (real seats only).
pub fn input_devices(state: &Brasa) -> Vec<smithay::reexports::input::Device> {
    match &state.backend {
        Backend::Udev(u) => udev::input_devices(u),
        _ => Vec::new(),
    }
}

/// Draw every screen in full next time (the theme or wallpaper changed).
pub fn repaint_all(state: &mut Brasa) {
    if let Backend::Udev(_) = &state.backend {
        udev::repaint_all(state);
    }
    state.queue_redraw_all();
}

/// Screens on or off (idle).
pub fn set_screens_on(state: &mut Brasa, on: bool) {
    if let Backend::Udev(_) = &state.backend {
        udev::set_power(state, on);
    }
}
