//! Small live pictures of windows for the dock (Brasa's own protocol,
//! ui/protocols/brasa-window-preview-v1.xml).
//!
//! The dock names a window by its wlr-foreign-toplevel handle and says how
//! big a picture it wants; we answer with the buffer size, it hands over a
//! shared-memory buffer with `copy`, and at the next draw of any screen the
//! whole window (title bar and rounded corners, no shadow) is drawn, scaled
//! down, into an offscreen buffer, read back and copied into the dock's, with
//! the corners left clear. A minimised window
//! is drawn from its last picture. The dock asks again a few times a second
//! while its previews are open; nothing is drawn otherwise.

use std::sync::Mutex;

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            gles::{GlesRenderbuffer, GlesRenderer},
            Bind, ExportMem, Offscreen,
        },
    },
    desktop::Window,
    reexports::wayland_server::{protocol::wl_buffer::WlBuffer, Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
    utils::{Buffer, Physical, Point, Rectangle, Size, Transform},
};
use tracing::warn;

use crate::state::Brasa;

pub mod protocol {
    #![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
    #![allow(non_upper_case_globals, non_snake_case, unused_imports)]
    #![allow(missing_docs, clippy::all)]
    use smithay::reexports::wayland_protocols_wlr;
    use smithay::reexports::wayland_server;
    use smithay::reexports::wayland_server::protocol::*;
    use wayland_protocols_wlr::foreign_toplevel::v1::server::*;

    pub mod __interfaces {
        use smithay::reexports::wayland_server::backend as wayland_backend;
        use smithay::reexports::wayland_protocols_wlr::foreign_toplevel::v1::server::__interfaces::*;
        use smithay::reexports::wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../protocols/brasa-window-preview-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("../protocols/brasa-window-preview-v1.xml");
}

use protocol::{
    brasa_window_preview_frame_v1::{self, BrasaWindowPreviewFrameV1},
    brasa_window_preview_manager_v1::{self, BrasaWindowPreviewManagerV1},
};

/// The biggest picture handed out, either way, whatever the dock asks.
const MAX_SIDE: u32 = 1024;

#[derive(Default)]
pub struct WindowPreviewState {
    /// Frames with a buffer, waiting for the next draw.
    pending: Vec<Pending>,
}

impl WindowPreviewState {
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<Brasa, BrasaWindowPreviewManagerV1, _>(1, ());
        WindowPreviewState::default()
    }

}

/// What a frame pictures, fixed when it is made.
pub struct FrameInfo {
    window: Option<Window>,
    /// The picture's size, in buffer pixels.
    size: Size<i32, Buffer>,
    /// Window pixels to picture pixels: the screen's scale times the shrink.
    scale: f64,
    used: Mutex<bool>,
}

struct Pending {
    frame: BrasaWindowPreviewFrameV1,
    window: Window,
    size: Size<i32, Buffer>,
    scale: f64,
    buffer: WlBuffer,
}

/// The picture size for a window `content` big (buffer pixels) that fits in
/// `max`, keeping its shape and never bigger than the window itself.
pub fn fit(content: (f64, f64), max: (u32, u32)) -> Option<(i32, i32, f64)> {
    let (cw, ch) = content;
    let (mw, mh) = (max.0.clamp(1, MAX_SIDE) as f64, max.1.clamp(1, MAX_SIDE) as f64);
    if cw < 1.0 || ch < 1.0 {
        return None;
    }
    let k = (mw / cw).min(mh / ch).min(1.0);
    Some(((cw * k).round().max(1.0) as i32, (ch * k).round().max(1.0) as i32, k))
}

/// After a screen was drawn: draw the windows the dock is waiting on.
pub fn after_render(state: &mut WindowPreviewState, renderer: &mut GlesRenderer, theme: &crate::theme::Theme) {
    if state.pending.is_empty() {
        return;
    }
    for p in std::mem::take(&mut state.pending) {
        if !p.frame.is_alive() {
            continue;
        }
        match draw(renderer, theme, &p.window, p.size, p.scale) {
            Some(pixels) if copy_into(&p.buffer, &pixels, p.size).is_ok() => p.frame.ready(),
            _ => p.frame.failed(),
        }
    }
}

/// The whole window scaled into a `size` picture: premultiplied ARGB rows,
/// top first.
fn draw(renderer: &mut GlesRenderer, theme: &crate::theme::Theme, window: &Window, size: Size<i32, Buffer>, scale: f64) -> Option<Vec<u8>> {
    let physical: Size<i32, Physical> = Size::from((size.w, size.h));
    let elements = crate::render::preview_parts(renderer, theme, window, scale, physical);
    let mut target: GlesRenderbuffer = match renderer.create_buffer(Fourcc::Abgr8888, size) {
        Ok(t) => t,
        Err(err) => {
            warn!("window preview: no offscreen buffer ({err})");
            return None;
        }
    };
    let mut fb = renderer.bind(&mut target).ok()?;
    // At the picture's scale: smithay sizes each piece by the scale it is
    // drawn at (at 1.0 the window came out full size, cropped to its corner).
    let mut tracker = OutputDamageTracker::new(physical, scale, Transform::Normal);
    // Clear where the window isn't (its rounded corners).
    if let Err(err) = tracker.render_output(renderer, &mut fb, 0, &elements, [0.0, 0.0, 0.0, 0.0]) {
        warn!("window preview: could not draw ({err:?})");
        return None;
    }
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888).ok()?;
    let data = renderer.map_texture(&mapping).ok()?;
    Some(rgba_to_argb(data))
}

/// RGBA bytes as ARGB8888 (B, G, R, A in memory), alpha kept.
pub fn rgba_to_argb(src: &[u8]) -> Vec<u8> {
    src.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect()
}

fn copy_into(buffer: &WlBuffer, image: &[u8], size: Size<i32, Buffer>) -> Result<(), ()> {
    smithay::wayland::shm::with_buffer_contents_mut(buffer, |ptr, len, data| {
        if data.width != size.w || data.height != size.h || data.stride < data.width * 4 {
            return Err(());
        }
        let (offset, stride, row) = (data.offset as usize, data.stride as usize, size.w as usize * 4);
        if offset + stride * (size.h as usize - 1) + row > len {
            return Err(());
        }
        let dst = unsafe { std::slice::from_raw_parts_mut(ptr.add(offset), len - offset) };
        for y in 0..size.h as usize {
            dst[y * stride..y * stride + row].copy_from_slice(&image[y * row..y * row + row]);
        }
        Ok(())
    })
    .map_err(|_| ())?
}

impl GlobalDispatch<BrasaWindowPreviewManagerV1, ()> for Brasa {
    fn bind(_state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<BrasaWindowPreviewManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<BrasaWindowPreviewManagerV1, ()> for Brasa {
    fn request(
        state: &mut Self,
        _client: &Client,
        _manager: &BrasaWindowPreviewManagerV1,
        request: brasa_window_preview_manager_v1::Request,
        _: &(),
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let brasa_window_preview_manager_v1::Request::Capture { frame, toplevel, max_width, max_height } = request {
            let window = state.foreign_toplevels.window_for_handle(&toplevel);
            // The window's size on its screen, in that screen's pixels.
            // The whole frame, title bar included, in its screen's pixels.
            let picture = window.as_ref().and_then(|w| {
                let screen_scale = state
                    .space
                    .outputs_for_element(w)
                    .first()
                    .or_else(|| state.space.outputs().next())
                    .map_or(1.0, |o| o.current_scale().fractional_scale());
                let frame = crate::render::frame_rect(w, Point::default()).size;
                fit((frame.w as f64 * screen_scale, frame.h as f64 * screen_scale), (max_width, max_height)).map(|(pw, ph, k)| (pw, ph, screen_scale * k))
            });
            let (size, scale) = picture.map_or((Size::from((0, 0)), 1.0), |(w, h, s)| (Size::from((w, h)), s));
            let frame = data_init.init(frame, FrameInfo { window: window.filter(|_| picture.is_some()), size, scale, used: Mutex::new(false) });
            if picture.is_some() {
                frame.buffer(size.w as u32, size.h as u32, size.w as u32 * 4);
            } else {
                frame.failed();
            }
        }
    }
}

impl Dispatch<BrasaWindowPreviewFrameV1, FrameInfo> for Brasa {
    fn request(
        state: &mut Self,
        _client: &Client,
        frame: &BrasaWindowPreviewFrameV1,
        request: brasa_window_preview_frame_v1::Request,
        info: &FrameInfo,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        if let brasa_window_preview_frame_v1::Request::Copy { buffer } = request {
            let first = !std::mem::replace(&mut *info.used.lock().unwrap(), true);
            match (&info.window, first) {
                (Some(window), true) => {
                    state.window_preview.pending.push(Pending { frame: frame.clone(), window: window.clone(), size: info.size, scale: info.scale, buffer });
                    state.queue_redraw_all();
                }
                _ => frame.failed(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn pictures_keep_their_see_through_corners() {
        assert_eq!(super::rgba_to_argb(&[10, 20, 30, 0, 1, 2, 3, 255]), vec![30, 20, 10, 0, 3, 2, 1, 255]);
    }

    #[test]
    fn pictures_keep_the_shape_and_never_grow() {
        assert_eq!(fit((2000.0, 1000.0), (400, 400)), Some((400, 200, 0.2)));
        assert_eq!(fit((1000.0, 2000.0), (400, 400)), Some((200, 400, 0.2)));
        assert_eq!(fit((100.0, 50.0), (400, 400)), Some((100, 50, 1.0)));
        assert_eq!(fit((0.0, 50.0), (400, 400)), None);
        // An absurd ask is held to the cap.
        assert_eq!(fit((4000.0, 4000.0), (100_000, 100_000)).map(|f| f.0), Some(1024));
    }
}
