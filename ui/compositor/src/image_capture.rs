//! Screen and window capture for apps through the ext protocols
//! (ext-foreign-toplevel-list-v1, ext-image-capture-source-v1 and
//! ext-image-copy-capture-v1), for sharing one window in a video call:
//! xdg-desktop-portal-wlr offers windows only when these exist. With them it
//! also captures screens this way, instead of through wlr-screencopy
//! (`screencopy.rs`), so both are done here.
//!
//! - The window list: every window the dock lists (not notification popups),
//!   with its title and app id, for the portal's picker.
//! - Sources: a screen, or a window from that list.
//! - Sessions: a client captures a source into its own buffers, one frame at
//!   a time: GPU buffers (DMA-BUF, XRGB8888 or ARGB8888 in the layouts the
//!   GPU can draw) where the GPU allows, drawn into directly, with nothing
//!   read back; or shared memory (XRGB8888), drawn offscreen and read back.
//!   A frame waits until the source has changed since the session's last
//!   frame, so a still screen or window costs nothing. A screen is the same
//!   scene the screen shows; a window is the app's own content (with its
//!   menus), without Brasa's title bar, shadow or rounded corners, at its
//!   screen's scale, with the pointer drawn in when the client asks for the
//!   cursor and the pointer is over it. BRASA_CAPTURE_NO_DMABUF=1 offers only
//!   shared memory.
//!
//! While the screen is locked only the lock screen is drawn, so that is all a
//! screen capture sees; a window capture waits, as the window isn't drawn.

use std::sync::Mutex;

use smithay::{
    backend::{
        allocator::{dmabuf::Dmabuf, Buffer as _, Fourcc},
        renderer::{
            damage::OutputDamageTracker,
            element::{
                surface::WaylandSurfaceRenderElement,
                utils::{Relocate, RelocateRenderElement},
                Element, Kind,
            },
            gles::{GlesRenderbuffer, GlesRenderer},
            Bind, ExportMem, Offscreen,
        },
    },
    desktop::Window,
    render_elements,
    output::Output,
    reexports::{
        wayland_protocols::ext::{
            foreign_toplevel_list::v1::server::ext_foreign_toplevel_handle_v1::ExtForeignToplevelHandleV1,
            image_capture_source::v1::server::{
                ext_foreign_toplevel_image_capture_source_manager_v1::{self, ExtForeignToplevelImageCaptureSourceManagerV1},
                ext_image_capture_source_v1::{self, ExtImageCaptureSourceV1},
                ext_output_image_capture_source_manager_v1::{self, ExtOutputImageCaptureSourceManagerV1},
            },
            image_copy_capture::v1::server::{
                ext_image_copy_capture_cursor_session_v1::{self, ExtImageCopyCaptureCursorSessionV1},
                ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
                ext_image_copy_capture_manager_v1::{self, ExtImageCopyCaptureManagerV1},
                ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
            },
        },
        wayland_server::{
            backend::ClientId,
            protocol::{wl_buffer::WlBuffer, wl_output::Transform as WlTransform, wl_shm},
            Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
        },
    },
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
    wayland::{
        compositor::with_states,
        foreign_toplevel_list::{ForeignToplevelHandle, ForeignToplevelListHandler, ForeignToplevelListState},
        dmabuf::get_dmabuf,
        shell::xdg::XdgToplevelSurfaceData,
        shm,
    },
};
use tracing::warn;

use crate::{render::OutputElement, state::Brasa};

/// What a source, and so a session, captures.
#[derive(Clone, PartialEq)]
pub enum Target {
    Screen(Output),
    Window(Window),
}

struct ListEntry {
    window: Window,
    handle: ForeignToplevelHandle,
    title: String,
    app_id: String,
}

struct Session {
    session: ExtImageCopyCaptureSessionV1,
    target: Target,
    cursor: bool,
    /// The buffer size last told to the client.
    size: Size<i32, Buffer>,
    /// The source changed since the last frame (or there was none yet).
    changed: bool,
    /// The session's one frame, if it has one.
    frame: Option<ExtImageCopyCaptureFrameV1>,
}

struct Pending {
    frame: ExtImageCopyCaptureFrameV1,
    session: ExtImageCopyCaptureSessionV1,
    buffer: WlBuffer,
}

/// GPU buffers captures can use: the drawing GPU's device, and the formats
/// and layouts (modifiers) it can draw into.
#[derive(Clone, Debug, PartialEq)]
pub struct DmabufOffer {
    pub device: u64,
    pub formats: Vec<(Fourcc, Vec<u64>)>,
}

impl DmabufOffer {
    fn allows(&self, dmabuf: &Dmabuf) -> bool {
        let format = dmabuf.format();
        let modifier: u64 = format.modifier.into();
        self.formats.iter().any(|(code, mods)| *code == format.code && mods.contains(&modifier))
    }
}

render_elements! {
    CaptureElement<='a, GlesRenderer>;
    Screen=&'a OutputElement,
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Cursor=RelocateRenderElement<&'a OutputElement>,
}

pub struct ImageCaptureState {
    list: ForeignToplevelListState,
    windows: Vec<ListEntry>,
    sessions: Vec<Session>,
    pending: Vec<Pending>,
    dmabuf: Option<DmabufOffer>,
}

impl ImageCaptureState {
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<Brasa, ExtOutputImageCaptureSourceManagerV1, _>(1, ());
        dh.create_global::<Brasa, ExtForeignToplevelImageCaptureSourceManagerV1, _>(1, ());
        dh.create_global::<Brasa, ExtImageCopyCaptureManagerV1, _>(1, ());
        ImageCaptureState { list: ForeignToplevelListState::new::<Brasa>(dh), windows: Vec::new(), sessions: Vec::new(), pending: Vec::new(), dmabuf: None }
    }

    /// The GPU buffers to offer (none: shared memory only), from the backend
    /// when its GPU is set up.
    pub fn set_dmabuf(&mut self, offer: Option<DmabufOffer>) {
        let offer = offer.filter(|_| std::env::var_os("BRASA_CAPTURE_NO_DMABUF").is_none());
        if self.dmabuf != offer {
            self.dmabuf = offer;
            for s in &self.sessions {
                send_constraints(&s.session, s.size, self.dmabuf.as_ref());
            }
        }
    }

    fn window_for_handle(&self, handle: &ExtForeignToplevelHandleV1) -> Option<Window> {
        let handle = ForeignToplevelHandle::from_resource(handle)?;
        let id = handle.identifier();
        self.windows.iter().find(|e| e.handle.identifier() == id).map(|e| e.window.clone())
    }

    fn session_mut(&mut self, session: &ExtImageCopyCaptureSessionV1) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|s| s.session == *session)
    }
}

impl ForeignToplevelListHandler for Brasa {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.image_capture.list
    }
}
smithay::delegate_foreign_toplevel_list!(Brasa);

fn title_and_app_id(window: &Window) -> (String, String) {
    let Some(toplevel) = window.toplevel() else { return Default::default() };
    with_states(toplevel.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| {
                let d = d.lock().unwrap();
                (d.title.clone().unwrap_or_default(), d.app_id.clone().unwrap_or_default())
            })
            .unwrap_or_default()
    })
}

/// Bring the window list up to date with `windows` (the dock's list), and
/// stop captures of windows that are gone.
pub fn sync(state: &mut Brasa, windows: &[Window]) {
    let ic = &mut state.image_capture;
    let mut gone = Vec::new();
    ic.windows.retain(|e| {
        let alive = windows.contains(&e.window);
        if !alive {
            gone.push(e.handle.clone());
            e.handle.send_closed();
        }
        alive
    });
    for h in &gone {
        ic.list.remove_toplevel(h);
    }
    for window in windows {
        let (title, app_id) = title_and_app_id(window);
        if let Some(e) = ic.windows.iter_mut().find(|e| &e.window == window) {
            let mut changed = false;
            if e.title != title {
                e.handle.send_title(&title);
                e.title = title;
                changed = true;
            }
            if e.app_id != app_id {
                e.handle.send_app_id(&app_id);
                e.app_id = app_id;
                changed = true;
            }
            if changed {
                e.handle.send_done();
            }
        } else {
            let handle = ic.list.new_toplevel::<Brasa>(title.clone(), app_id.clone());
            ic.windows.push(ListEntry { window: window.clone(), handle, title, app_id });
        }
    }
    // Captures of closed windows end.
    let mut stopped = Vec::new();
    ic.sessions.retain(|s| match &s.target {
        Target::Window(w) if !windows.contains(w) => {
            stopped.push(s.session.clone());
            false
        }
        _ => true,
    });
    for session in stopped {
        ic.pending.retain(|p| {
            if p.session == session {
                p.frame.failed(ext_image_copy_capture_frame_v1::FailureReason::Stopped);
                false
            } else {
                true
            }
        });
        session.stopped();
    }
}

/// A surface of `window` committed: its captures have something new.
pub fn window_changed(state: &mut Brasa, window: &Window) {
    for s in &mut state.image_capture.sessions {
        if matches!(&s.target, Target::Window(w) if w == window) {
            s.changed = true;
        }
    }
}

/// The scale a window is captured at: its screen's.
fn window_scale(space: &smithay::desktop::Space<Window>, window: &Window) -> f64 {
    space.outputs_for_element(window).first().map(|o| o.current_scale().fractional_scale()).unwrap_or(1.0)
}

fn window_size(space: &smithay::desktop::Space<Window>, window: &Window) -> Size<i32, Buffer> {
    let geo = window.geometry().size;
    let scale = window_scale(space, window);
    Size::from((((geo.w as f64) * scale).ceil().max(1.0) as i32, ((geo.h as f64) * scale).ceil().max(1.0) as i32))
}

fn target_size(space: &smithay::desktop::Space<Window>, target: &Target) -> Option<Size<i32, Buffer>> {
    match target {
        Target::Screen(o) => crate::screencopy::buffer_size(o),
        Target::Window(w) => Some(window_size(space, w)),
    }
}

/// Tell a session's client the buffers to make.
fn send_constraints(session: &ExtImageCopyCaptureSessionV1, size: Size<i32, Buffer>, dmabuf: Option<&DmabufOffer>) {
    session.buffer_size(size.w as u32, size.h as u32);
    session.shm_format(wl_shm::Format::Xrgb8888);
    if let Some(offer) = dmabuf {
        session.dmabuf_device(offer.device.to_ne_bytes().to_vec());
        for (code, mods) in &offer.formats {
            let bytes: Vec<u8> = mods.iter().flat_map(|m| m.to_ne_bytes()).collect();
            session.dmabuf_format(*code as u32, bytes);
        }
    }
    session.done();
}

/// The GPU buffers to offer: the formats captures use, in every layout the
/// GPU can draw them in.
pub fn dmabuf_offer(device: u64, render_formats: impl IntoIterator<Item = smithay::backend::allocator::Format>) -> Option<DmabufOffer> {
    use smithay::backend::allocator::Modifier;
    let mut formats: Vec<(Fourcc, Vec<u64>)> = Vec::new();
    for f in render_formats {
        if !matches!(f.code, Fourcc::Xrgb8888 | Fourcc::Argb8888) || f.modifier == Modifier::Invalid {
            continue;
        }
        let m: u64 = f.modifier.into();
        match formats.iter_mut().find(|(c, _)| *c == f.code) {
            Some((_, mods)) => {
                if !mods.contains(&m) {
                    mods.push(m);
                }
            }
            None => formats.push((f.code, vec![m])),
        }
    }
    formats.sort_by_key(|(c, _)| *c as u32);
    (!formats.is_empty()).then_some(DmabufOffer { device, formats })
}

/// After `output` was drawn (`damaged`: something on it changed): fill the
/// frames waiting on it, and on windows (any screen's draw will do).
#[allow(clippy::too_many_arguments)]
pub fn after_render(
    state: &mut ImageCaptureState,
    space: &smithay::desktop::Space<Window>,
    renderer: &mut GlesRenderer,
    output: &Output,
    elements: &[OutputElement],
    clear: [f32; 4],
    damaged: bool,
    now: std::time::Duration,
) {
    if state.sessions.is_empty() {
        return;
    }
    if damaged {
        for s in &mut state.sessions {
            let on_it = match &s.target {
                Target::Screen(o) => o == output,
                // With the cursor: the pointer may have moved over the window.
                Target::Window(w) => s.cursor && space.outputs_for_element(w).first() == Some(output),
            };
            if on_it {
                s.changed = true;
            }
        }
    }
    if state.pending.is_empty() {
        return;
    }
    state.pending.retain(|p| p.frame.is_alive());
    for p in std::mem::take(&mut state.pending) {
        let Some(s) = state.sessions.iter_mut().find(|s| s.session == p.session) else {
            p.frame.failed(ext_image_copy_capture_frame_v1::FailureReason::Stopped);
            continue;
        };
        let ready = s.changed
            && match &s.target {
                Target::Screen(o) => o == output,
                // A window is drawn only while it's shown, and (for its
                // pointer) when its own screen is drawn.
                Target::Window(w) => space.element_location(w).is_some() && (!s.cursor || space.outputs_for_element(w).first() == Some(output)),
            };
        if !ready {
            state.pending.push(p);
            continue;
        }
        let (size, scale, transform) = match &s.target {
            Target::Screen(o) => match crate::screencopy::buffer_size(o) {
                Some(size) => (size, o.current_scale().fractional_scale(), o.current_transform()),
                None => {
                    p.frame.failed(ext_image_copy_capture_frame_v1::FailureReason::Unknown);
                    continue;
                }
            },
            Target::Window(w) => (window_size(space, w), window_scale(space, w), Transform::Normal),
        };
        if size != s.size {
            // The source changed size since the client made its buffer.
            s.size = size;
            send_constraints(&s.session, size, state.dmabuf.as_ref());
            p.frame.failed(ext_image_copy_capture_frame_v1::FailureReason::BufferConstraints);
            continue;
        }
        let parts: Vec<CaptureElement<'_>> = match &s.target {
            Target::Screen(_) => elements.iter().filter(|e| s.cursor || e.kind() != Kind::Cursor).map(CaptureElement::Screen).collect(),
            Target::Window(w) => {
                let mut parts = Vec::new();
                if s.cursor {
                    parts.extend(window_cursor(space, output, w, elements));
                }
                parts.extend(crate::render::capture_parts(renderer, w, scale).into_iter().map(CaptureElement::Surface));
                parts
            }
        };
        let drawn = match get_dmabuf(&p.buffer).ok().cloned() {
            Some(dmabuf) => draw_into_dmabuf(renderer, dmabuf, size, scale, transform, &parts, clear),
            None => draw_into_shm(renderer, &p.buffer, size, scale, transform, &parts, clear),
        };
        if !drawn {
            p.frame.failed(ext_image_copy_capture_frame_v1::FailureReason::Unknown);
            continue;
        }
        s.changed = false;
        p.frame.transform(WlTransform::Normal);
        p.frame.damage(0, 0, size.w, size.h);
        let secs = now.as_secs();
        p.frame.presentation_time((secs >> 32) as u32, secs as u32, now.subsec_nanos());
        p.frame.ready();
    }
}

/// The pointer's pieces from `output`'s scene, placed over `window` (at its
/// top left), when the window is on that screen.
fn window_cursor<'a>(space: &smithay::desktop::Space<Window>, output: &Output, window: &Window, elements: &'a [OutputElement]) -> Vec<CaptureElement<'a>> {
    let (Some(loc), Some(out)) = (space.element_location(window), space.output_geometry(output)) else { return Vec::new() };
    let scale = Scale::from(output.current_scale().fractional_scale());
    let origin: Point<i32, Logical> = loc - out.loc;
    let origin: Point<i32, Physical> = origin.to_physical_precise_round(scale);
    elements
        .iter()
        .filter(|e| e.kind() == Kind::Cursor)
        .map(|e| CaptureElement::Cursor(RelocateRenderElement::from_element(e, (-origin.x, -origin.y), Relocate::Relative)))
        .collect()
}

/// Draw straight into a client's GPU buffer, and wait for the GPU to finish
/// before the client is told it's ready.
fn draw_into_dmabuf(renderer: &mut GlesRenderer, mut dmabuf: Dmabuf, size: Size<i32, Buffer>, scale: f64, transform: Transform, parts: &[CaptureElement<'_>], clear: [f32; 4]) -> bool {
    if dmabuf.width() as i32 != size.w || dmabuf.height() as i32 != size.h {
        return false;
    }
    let physical = size_on_screen(size, transform);
    let Ok(mut fb) = renderer.bind(&mut dmabuf) else {
        warn!("capture: can't draw into the app's GPU buffer");
        return false;
    };
    let mut tracker = OutputDamageTracker::new(physical, scale, transform);
    if let Err(err) = tracker.render_output(renderer, &mut fb, 0, parts, clear) {
        warn!("capture: could not draw ({err:?})");
        return false;
    }
    drop(fb);
    // Finished drawing before the app reads it.
    let _ = renderer.with_context(|gl| unsafe { gl.Finish() });
    true
}

/// Draw offscreen, read it back, and copy it into a client's shared memory.
fn draw_into_shm(renderer: &mut GlesRenderer, buffer: &WlBuffer, size: Size<i32, Buffer>, scale: f64, transform: Transform, parts: &[CaptureElement<'_>], clear: [f32; 4]) -> bool {
    let physical = size_on_screen(size, transform);
    let mut target: GlesRenderbuffer = match renderer.create_buffer(Fourcc::Abgr8888, size) {
        Ok(t) => t,
        Err(err) => {
            warn!("capture: no offscreen buffer ({err})");
            return false;
        }
    };
    let Ok(mut fb) = renderer.bind(&mut target) else { return false };
    let mut tracker = OutputDamageTracker::new(physical, scale, transform);
    if let Err(err) = tracker.render_output(renderer, &mut fb, 0, parts, clear) {
        warn!("capture: could not draw ({err:?})");
        return false;
    }
    let Ok(mapping) = renderer.copy_framebuffer(&fb, Rectangle::from_size(size), Fourcc::Abgr8888) else { return false };
    let Ok(data) = renderer.map_texture(&mapping) else { return false };
    let mut out = vec![0u8; (size.w * size.h * 4) as usize];
    crate::screencopy::rgba_to_xrgb(data, size.w as usize, size.h as usize, &mut out, size.w as usize * 4, crate::screencopy::flipped());
    crate::screencopy::copy_into(buffer, &out, size, Rectangle::from_size(size)).is_ok()
}

/// A buffer's size as the screen sees it (before its rotation).
fn size_on_screen(size: Size<i32, Buffer>, transform: Transform) -> Size<i32, Physical> {
    let s = transform.transform_size(Size::<i32, Physical>::from((size.w, size.h)));
    Size::from((s.w, s.h))
}

// Source managers.

impl GlobalDispatch<ExtOutputImageCaptureSourceManagerV1, ()> for Brasa {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ExtOutputImageCaptureSourceManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtOutputImageCaptureSourceManagerV1, ()> for Brasa {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtOutputImageCaptureSourceManagerV1,
        request: ext_output_image_capture_source_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_output_image_capture_source_manager_v1::Request::CreateSource { source, output } = request {
            data_init.init(source, Output::from_resource(&output).map(Target::Screen));
        }
    }
}

impl GlobalDispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for Brasa {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ExtForeignToplevelImageCaptureSourceManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtForeignToplevelImageCaptureSourceManagerV1, ()> for Brasa {
    fn request(
        state: &mut Self,
        _: &Client,
        _: &ExtForeignToplevelImageCaptureSourceManagerV1,
        request: ext_foreign_toplevel_image_capture_source_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_foreign_toplevel_image_capture_source_manager_v1::Request::CreateSource { source, toplevel_handle } = request {
            let window = state.image_capture.window_for_handle(&toplevel_handle);
            data_init.init(source, window.map(Target::Window));
        }
    }
}

impl Dispatch<ExtImageCaptureSourceV1, Option<Target>> for Brasa {
    fn request(_: &mut Self, _: &Client, _: &ExtImageCaptureSourceV1, _: ext_image_capture_source_v1::Request, _: &Option<Target>, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
}

// Capture.

impl GlobalDispatch<ExtImageCopyCaptureManagerV1, ()> for Brasa {
    fn bind(_: &mut Self, _: &DisplayHandle, _: &Client, resource: New<ExtImageCopyCaptureManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        data_init.init(resource, ());
    }
}

impl Dispatch<ExtImageCopyCaptureManagerV1, ()> for Brasa {
    fn request(
        state: &mut Self,
        _: &Client,
        manager: &ExtImageCopyCaptureManagerV1,
        request: ext_image_copy_capture_manager_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            ext_image_copy_capture_manager_v1::Request::CreateSession { session, source, options } => {
                let cursor = match options.into_result() {
                    Ok(o) => o.contains(ext_image_copy_capture_manager_v1::Options::PaintCursors),
                    Err(_) => {
                        manager.post_error(ext_image_copy_capture_manager_v1::Error::InvalidOption, "unknown option");
                        return;
                    }
                };
                let session = data_init.init(session, ());
                let target = source.data::<Option<Target>>().cloned().flatten();
                let size = target.as_ref().and_then(|t| target_size(&state.space, t));
                let (Some(target), Some(size)) = (target, size) else {
                    // A screen or window that is gone.
                    session.stopped();
                    return;
                };
                send_constraints(&session, size, state.image_capture.dmabuf.as_ref());
                state.image_capture.sessions.push(Session { session, target, cursor, size, changed: true, frame: None });
            }
            ext_image_copy_capture_manager_v1::Request::CreatePointerCursorSession { session, .. } => {
                // Cursor images on their own aren't offered: its capture
                // session stops at once.
                data_init.init(session, ());
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureCursorSessionV1, ()> for Brasa {
    fn request(
        _: &mut Self,
        _: &Client,
        _: &ExtImageCopyCaptureCursorSessionV1,
        request: ext_image_copy_capture_cursor_session_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_image_copy_capture_cursor_session_v1::Request::GetCaptureSession { session } = request {
            data_init.init(session, ()).stopped();
        }
    }
}

impl Dispatch<ExtImageCopyCaptureSessionV1, ()> for Brasa {
    fn request(
        state: &mut Self,
        _: &Client,
        session: &ExtImageCopyCaptureSessionV1,
        request: ext_image_copy_capture_session_v1::Request,
        _: &(),
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        if let ext_image_copy_capture_session_v1::Request::CreateFrame { frame } = request {
            let frame = data_init.init(frame, Mutex::new(FrameData { session: session.clone(), buffer: None, captured: false }));
            match state.image_capture.session_mut(session) {
                Some(s) if s.frame.as_ref().is_some_and(|f| f.is_alive()) => {
                    session.post_error(ext_image_copy_capture_session_v1::Error::DuplicateFrame, "the session already has a frame");
                }
                Some(s) => s.frame = Some(frame),
                // A stopped session's frames fail.
                None => {}
            }
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, session: &ExtImageCopyCaptureSessionV1, _: &()) {
        state.image_capture.sessions.retain(|s| s.session != *session);
        state.image_capture.pending.retain(|p| p.session != *session);
    }
}

pub struct FrameData {
    session: ExtImageCopyCaptureSessionV1,
    buffer: Option<WlBuffer>,
    captured: bool,
}

impl Dispatch<ExtImageCopyCaptureFrameV1, Mutex<FrameData>> for Brasa {
    fn request(
        state: &mut Self,
        _: &Client,
        frame: &ExtImageCopyCaptureFrameV1,
        request: ext_image_copy_capture_frame_v1::Request,
        data: &Mutex<FrameData>,
        _: &DisplayHandle,
        _: &mut DataInit<'_, Self>,
    ) {
        let mut d = data.lock().unwrap();
        match request {
            ext_image_copy_capture_frame_v1::Request::AttachBuffer { buffer } => {
                if d.captured {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::AlreadyCaptured, "frame already captured");
                    return;
                }
                d.buffer = Some(buffer);
            }
            ext_image_copy_capture_frame_v1::Request::DamageBuffer { x, y, width, height } => {
                if d.captured {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::AlreadyCaptured, "frame already captured");
                } else if x < 0 || y < 0 || width <= 0 || height <= 0 {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::InvalidBufferDamage, "invalid buffer damage");
                }
                // Every frame is copied whole, so the client's damage isn't needed.
            }
            ext_image_copy_capture_frame_v1::Request::Capture => {
                if d.captured {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::AlreadyCaptured, "frame already captured");
                    return;
                }
                let Some(buffer) = d.buffer.clone() else {
                    frame.post_error(ext_image_copy_capture_frame_v1::Error::NoBuffer, "no buffer attached");
                    return;
                };
                d.captured = true;
                let session = d.session.clone();
                drop(d);
                let Some(s) = state.image_capture.session_mut(&session) else {
                    frame.failed(ext_image_copy_capture_frame_v1::FailureReason::Stopped);
                    return;
                };
                let size = s.size;
                let fits = match get_dmabuf(&buffer) {
                    Ok(d) => {
                        state.image_capture.dmabuf.as_ref().is_some_and(|o| o.allows(d)) && d.width() as i32 == size.w && d.height() as i32 == size.h
                    }
                    Err(_) => matches!(
                        shm::with_buffer_contents(&buffer, |_, _, b| {
                            b.format == wl_shm::Format::Xrgb8888 && b.width == size.w && b.height == size.h && b.stride >= b.width * 4
                        }),
                        Ok(true)
                    ),
                };
                let Some(s) = state.image_capture.session_mut(&session) else { return };
                if !fits {
                    frame.failed(ext_image_copy_capture_frame_v1::FailureReason::BufferConstraints);
                    return;
                }
                let target = s.target.clone();
                state.image_capture.pending.push(Pending { frame: frame.clone(), session, buffer });
                match target {
                    Target::Screen(output) => crate::backend::queue_redraw(state, &output),
                    Target::Window(_) => state.queue_redraw_all(),
                }
            }
            _ => {}
        }
    }

    fn destroyed(state: &mut Self, _: ClientId, frame: &ExtImageCopyCaptureFrameV1, data: &Mutex<FrameData>) {
        state.image_capture.pending.retain(|p| p.frame != *frame);
        let session = data.lock().unwrap().session.clone();
        if let Some(s) = state.image_capture.session_mut(&session) {
            if s.frame.as_ref() == Some(frame) {
                s.frame = None;
            }
        }
    }
}
