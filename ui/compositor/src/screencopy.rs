//! Screen capture for apps (wlr-screencopy-unstable-v1): screenshots (`grim`),
//! and screen sharing in video calls and OBS through xdg-desktop-portal-wlr,
//! which streams the frames to apps over PipeWire.
//!
//! A client asks for a frame of one screen (or a rectangle of it); we tell it
//! the buffer to make (shared memory, XRGB8888), it hands one over with `copy`,
//! and the next time that screen is drawn the same scene is drawn again into
//! an offscreen buffer, read back and copied into the client's. With
//! `copy_with_damage` (screen sharing) the copy waits until something on that
//! screen has changed since the client's last frame, so a still screen costs
//! nothing.
//!
//! While the screen is locked only the lock screen is drawn, so that is all a
//! capture sees.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{Element, Kind},
            gles::{GlesRenderbuffer, GlesRenderer},
            Bind, ExportMem, Offscreen,
        },
    },
    output::Output,
    reexports::{
        wayland_protocols_wlr::screencopy::v1::server::{
            zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
            zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
        },
        wayland_server::{
            backend::ClientId,
            protocol::{wl_buffer::WlBuffer, wl_shm},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    utils::{Buffer, Physical, Rectangle, Scale, Size},
    wayland::shm,
};
use tracing::warn;

use crate::{render::OutputElement, state::Brasa};

const VERSION: u32 = 3;

#[derive(Default)]
pub struct ScreencopyState {
    /// Frames with a buffer, waiting for their screen's next draw.
    pending: Vec<Pending>,
    /// How many changed frames each screen has drawn.
    damage: HashMap<String, u64>,
    /// The count each client last saw, per screen, for `copy_with_damage`.
    seen: HashMap<(ClientId, String), u64>,
}

impl ScreencopyState {
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<Brasa, ZwlrScreencopyManagerV1, _>(VERSION, ());
        ScreencopyState::default()
    }
}

/// What a frame captures, fixed when it is created.
pub struct FrameInfo {
    output: Output,
    /// In the screen's buffer pixels.
    region: Rectangle<i32, Buffer>,
    cursor: bool,
    used: AtomicBool,
}

struct Pending {
    frame: ZwlrScreencopyFrameV1,
    info: FrameInfo,
    buffer: WlBuffer,
    with_damage: bool,
}

/// A screen's size in buffer pixels.
pub(crate) fn buffer_size(output: &Output) -> Option<Size<i32, Buffer>> {
    output.current_mode().map(|m| Size::from((m.size.w, m.size.h)))
}

/// A logical rectangle on a screen as buffer pixels, clipped to the screen.
pub fn region_in_buffer(x: i32, y: i32, w: i32, h: i32, scale: f64, screen: Size<i32, Buffer>) -> Option<Rectangle<i32, Buffer>> {
    if w <= 0 || h <= 0 {
        return None;
    }
    let x0 = ((x as f64 * scale).floor() as i32).clamp(0, screen.w);
    let y0 = ((y as f64 * scale).floor() as i32).clamp(0, screen.h);
    let x1 = (((x + w) as f64 * scale).ceil() as i32).clamp(0, screen.w);
    let y1 = (((y + h) as f64 * scale).ceil() as i32).clamp(0, screen.h);
    (x1 > x0 && y1 > y0).then(|| Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into()))
}

/// Convert RGBA rows into XRGB8888 rows with the given stride, turning the
/// image upside down if `flip`.
pub fn rgba_to_xrgb(src: &[u8], width: usize, height: usize, dst: &mut [u8], stride: usize, flip: bool) {
    let row = width * 4;
    for y in 0..height {
        let from = if flip { height - 1 - y } else { y };
        let s = &src[from * row..from * row + row];
        let d = &mut dst[y * stride..y * stride + row];
        for (sp, dp) in s.chunks_exact(4).zip(d.chunks_exact_mut(4)) {
            // XRGB8888 is little-endian: B, G, R, X in memory.
            dp[0] = sp[2];
            dp[1] = sp[1];
            dp[2] = sp[0];
            dp[3] = 0xff;
        }
    }
}

/// After a screen was drawn: fill the frames waiting on it. `damaged` says
/// whether this draw changed anything.
pub fn after_render(state: &mut ScreencopyState, renderer: &mut GlesRenderer, output: &Output, elements: &[OutputElement], clear: [f32; 4], damaged: bool, now: Duration) {
    if state.pending.is_empty() {
        return;
    }
    let name = output.name();
    let count = state.damage.entry(name.clone()).or_insert(0);
    if damaged {
        *count += 1;
    }
    let count = *count;
    state.pending.retain(|p| p.frame.is_alive());
    let (ready, waiting): (Vec<Pending>, Vec<Pending>) = std::mem::take(&mut state.pending).into_iter().partition(|p| {
        if p.info.output != *output {
            return false;
        }
        let seen = p.frame.client().and_then(|c| state.seen.get(&(c.id(), name.clone())).copied());
        !p.with_damage || seen.map(|s| s < count).unwrap_or(true)
    });
    state.pending = waiting;
    if ready.is_empty() {
        return;
    }
    let pixels = draw(renderer, output, elements, clear, ready.iter().any(|p| p.info.cursor));
    let pixels_no_cursor = if ready.iter().any(|p| !p.info.cursor) { draw(renderer, output, elements, clear, false) } else { None };
    for p in ready {
        if let Some(client) = p.frame.client() {
            state.seen.insert((client.id(), name.clone()), count);
        }
        let image = if p.info.cursor { pixels.as_ref() } else { pixels_no_cursor.as_ref() };
        let Some((data, size)) = image else {
            p.frame.failed();
            continue;
        };
        if copy_into(&p.buffer, data, *size, p.info.region).is_err() {
            p.frame.failed();
            continue;
        }
        p.frame.flags(zwlr_screencopy_frame_v1::Flags::empty());
        if p.with_damage {
            p.frame.damage(0, 0, p.info.region.size.w as u32, p.info.region.size.h as u32);
        }
        let secs = now.as_secs();
        p.frame.ready((secs >> 32) as u32, secs as u32, now.subsec_nanos());
    }
}

/// Draw the scene into an offscreen buffer and read it back: XRGB rows, top
/// first, and the size.
pub(crate) fn draw(renderer: &mut GlesRenderer, output: &Output, elements: &[OutputElement], clear: [f32; 4], cursor: bool) -> Option<(Vec<u8>, Size<i32, Buffer>)> {
    let size = buffer_size(output)?;
    let transform = output.current_transform();
    let scale = Scale::from(output.current_scale().fractional_scale());
    let elements: Vec<&OutputElement> = elements.iter().filter(|e| cursor || e.kind() != Kind::Cursor).collect();
    let mut target: GlesRenderbuffer = match renderer.create_buffer(Fourcc::Abgr8888, size) {
        Ok(t) => t,
        Err(err) => {
            warn!("screen capture: no offscreen buffer ({err})");
            return None;
        }
    };
    let mut fb = renderer.bind(&mut target).ok()?;
    let physical: Size<i32, Physical> = Size::from((size.w, size.h));
    let mut tracker = OutputDamageTracker::new(physical, scale, transform);
    if let Err(err) = tracker.render_output(renderer, &mut fb, 0, &elements, clear) {
        warn!("screen capture: could not draw ({err:?})");
        return None;
    }
    let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888).ok()?;
    let data = renderer.map_texture(&mapping).ok()?;
    let mut out = vec![0u8; (size.w * size.h * 4) as usize];
    rgba_to_xrgb(data, size.w as usize, size.h as usize, &mut out, size.w as usize * 4, flipped());
    Some((out, size))
}

/// Smithay draws offscreen buffers so they read back top row first (checked
/// in the VM with grim); BRASA_CAPTURE_FLIP=1 turns captures upside down, for
/// a driver that reads back the other way.
pub(crate) fn flipped() -> bool {
    std::env::var_os("BRASA_CAPTURE_FLIP").is_some()
}

/// Copy a region of a screen image into a client's shared-memory buffer.
pub(crate) fn copy_into(buffer: &WlBuffer, image: &[u8], size: Size<i32, Buffer>, region: Rectangle<i32, Buffer>) -> Result<(), ()> {
    shm::with_buffer_contents_mut(buffer, |ptr, len, data| {
        if data.width != region.size.w || data.height != region.size.h || data.stride < data.width * 4 {
            return Err(());
        }
        let offset = data.offset as usize;
        let stride = data.stride as usize;
        let needed = offset + stride * (data.height as usize - 1) + data.width as usize * 4;
        if needed > len {
            return Err(());
        }
        let dst = unsafe { std::slice::from_raw_parts_mut(ptr.add(offset), len - offset) };
        let src_stride = size.w as usize * 4;
        let row = region.size.w as usize * 4;
        for y in 0..region.size.h as usize {
            let s = (region.loc.y as usize + y) * src_stride + region.loc.x as usize * 4;
            dst[y * stride..y * stride + row].copy_from_slice(&image[s..s + row]);
        }
        Ok(())
    })
    .map_err(|_| ())?
}

impl GlobalDispatch<ZwlrScreencopyManagerV1, ()> for Brasa {
    fn bind(_state: &mut Self, _dh: &DisplayHandle, _client: &Client, resource: New<ZwlrScreencopyManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ZwlrScreencopyManagerV1, ()> for Brasa {
    fn request(
        _state: &mut Self,
        _client: &Client,
        _manager: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        _: &(),
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        let (frame, cursor, wl_output, rect) = match request {
            zwlr_screencopy_manager_v1::Request::CaptureOutput { frame, overlay_cursor, output } => (frame, overlay_cursor != 0, output, None),
            zwlr_screencopy_manager_v1::Request::CaptureOutputRegion { frame, overlay_cursor, output, x, y, width, height } => {
                (frame, overlay_cursor != 0, output, Some((x, y, width, height)))
            }
            zwlr_screencopy_manager_v1::Request::Destroy => return,
            _ => return,
        };
        let output = Output::from_resource(&wl_output);
        let region = output.as_ref().and_then(|o| {
            let size = buffer_size(o)?;
            match rect {
                None => Some(Rectangle::from_size(size)),
                Some((x, y, w, h)) => region_in_buffer(x, y, w, h, o.current_scale().fractional_scale(), size),
            }
        });
        let (Some(output), Some(region)) = (output, region) else {
            // A screen that is gone, or a region off it.
            let frame = data_init.init(frame, None);
            frame.failed();
            return;
        };
        let info = FrameInfo { output, region, cursor, used: AtomicBool::new(false) };
        let frame = data_init.init(frame, Some(info));
        frame.buffer(wl_shm::Format::Xrgb8888, region.size.w as u32, region.size.h as u32, region.size.w as u32 * 4);
        if frame.version() >= 3 {
            frame.buffer_done();
        }
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, Option<FrameInfo>> for Brasa {
    fn request(
        state: &mut Self,
        _client: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        info: &Option<FrameInfo>,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, Self>,
    ) {
        let (buffer, with_damage) = match request {
            zwlr_screencopy_frame_v1::Request::Copy { buffer } => (buffer, false),
            zwlr_screencopy_frame_v1::Request::CopyWithDamage { buffer } => (buffer, true),
            zwlr_screencopy_frame_v1::Request::Destroy => return,
            _ => return,
        };
        let Some(info) = info else { return };
        if info.used.swap(true, Ordering::SeqCst) {
            frame.post_error(zwlr_screencopy_frame_v1::Error::AlreadyUsed, "frame already copied");
            return;
        }
        let fits = shm::with_buffer_contents(&buffer, |_, _, d| {
            d.format == wl_shm::Format::Xrgb8888 && d.width == info.region.size.w && d.height == info.region.size.h && d.stride >= d.width * 4
        });
        if !matches!(fits, Ok(true)) {
            frame.post_error(zwlr_screencopy_frame_v1::Error::InvalidBuffer, "the buffer must be shared memory of the size and format offered");
            return;
        }
        let output = info.output.clone();
        let info = FrameInfo { output: info.output.clone(), region: info.region, cursor: info.cursor, used: AtomicBool::new(true) };
        state.screencopy.pending.push(Pending { frame: frame.clone(), info, buffer, with_damage });
        crate::backend::queue_redraw(state, &output);
    }

    fn destroyed(state: &mut Self, _client: ClientId, frame: &ZwlrScreencopyFrameV1, _: &Option<FrameInfo>) {
        state.screencopy.pending.retain(|p| p.frame != *frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regions_scale_and_clip_to_the_screen() {
        let screen = Size::from((1920, 1080));
        assert_eq!(region_in_buffer(10, 20, 100, 50, 1.0, screen), Some(Rectangle::new((10, 20).into(), (100, 50).into())));
        assert_eq!(region_in_buffer(10, 20, 100, 50, 2.0, screen), Some(Rectangle::new((20, 40).into(), (200, 100).into())));
        assert_eq!(region_in_buffer(1900, 1000, 100, 100, 1.0, screen), Some(Rectangle::new((1900, 1000).into(), (20, 80).into())));
        assert_eq!(region_in_buffer(3000, 0, 10, 10, 1.0, screen), None);
        assert_eq!(region_in_buffer(0, 0, 0, 10, 1.0, screen), None);
    }

    #[test]
    fn pixels_become_xrgb_top_row_first() {
        // Two rows of one pixel, red then blue, turned upside down.
        let src = [255, 0, 0, 255, 0, 0, 255, 255];
        let mut dst = [0u8; 16];
        rgba_to_xrgb(&src, 1, 2, &mut dst, 8, true);
        assert_eq!(&dst[0..4], &[255, 0, 0, 255]); // blue first: B=255
        assert_eq!(&dst[8..12], &[0, 0, 255, 255]); // then red: R=255
    }
}
