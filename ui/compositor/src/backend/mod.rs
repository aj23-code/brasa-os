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

pub fn change_vt(state: &mut Brasa, vt: i32) {
    if let Backend::Udev(u) = &mut state.backend {
        u.change_vt(vt);
    }
}
