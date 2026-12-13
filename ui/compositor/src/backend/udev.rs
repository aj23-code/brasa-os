//! Real screens: DRM/KMS for output, GBM + EGL (OpenGL ES) for drawing, libinput
//! for keyboards and mice, all through the login session (libseat, via logind).
//!
//! One GPU drives every screen (the primary one; Blaze and Spark have a single
//! GPU). A software-rendered GPU (a VM's virtual card) is accepted too, so the
//! test VM runs the real code path.

use std::{collections::HashMap, path::Path, time::Duration};

use smithay::{
    backend::{
        allocator::{
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
            Fourcc, Modifier,
        },
        drm::{
            compositor::FrameFlags,
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
        },
        egl::{EGLContext, EGLDevice, EGLDisplay},
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{gles::GlesRenderer, ImportDma, ImportMemWl},
        session::{libseat::LibSeatSession, Event as SessionEvent, Session},
        udev::{all_gpus, primary_gpu, UdevBackend, UdevEvent},
    },
    output::{Mode as WlMode, Output, PhysicalProperties, Scale},
    reexports::{
        calloop::{timer::{TimeoutAction, Timer}, EventLoop, RegistrationToken},
        drm::control::{connector, crtc, Device as _, ModeTypeFlags},
        input::{DeviceCapability, Libinput},
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::DeviceFd,
    wayland::dmabuf::DmabufFeedbackBuilder,
};
use tracing::{error, info, warn};

use crate::{
    backend::Backend,
    render::{self, OutputElement, Scene},
    state::Brasa,
};

const FORMATS: &[Fourcc] = &[Fourcc::Abgr2101010, Fourcc::Argb2101010, Fourcc::Abgr8888, Fourcc::Argb8888];

type Manager = DrmOutputManager<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;
type Surface = DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

pub struct UdevData {
    pub session: LibSeatSession,
    libinput: Option<Libinput>,
    gpu: Option<Gpu>,
    keyboards: Vec<smithay::reexports::input::Device>,
}

struct Gpu {
    node: DrmNode,
    /// Every frame drawn in full (see add_gpu).
    full_redraw: bool,
    /// Drawing on the CPU: no blur.
    software: bool,
    /// No cursor or overlay planes, no direct scanout: everything composed into one buffer.
    no_planes: bool,
    renderer: GlesRenderer,
    manager: Manager,
    outputs: HashMap<crtc::Handle, OutputSurface>,
    _token: RegistrationToken,
}

struct OutputSurface {
    output: Output,
    connector: connector::Handle,
    drm: Surface,
    global: GlobalId,
    redraw: Redraw,
}

/// Where an output is in its draw cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Redraw {
    Idle,
    /// A draw is scheduled.
    Queued,
    /// A frame is on its way to the screen; `again` if something changed meanwhile.
    Waiting { again: bool },
}

impl UdevData {
    /// A GPU that draws in hardware (not software rendering).
    pub fn has_hardware_gpu(&self) -> bool {
        self.gpu.as_ref().is_some_and(|g| !g.software)
    }

    pub fn seat_name(&self) -> String {
        self.session.seat()
    }

    pub fn renderer(&mut self) -> Option<&mut GlesRenderer> {
        self.gpu.as_mut().map(|g| &mut g.renderer)
    }

    pub fn change_vt(&mut self, vt: i32) {
        if let Err(err) = self.session.change_vt(vt) {
            warn!("could not switch to console {vt}: {err}");
        }
    }
}

/// Open the login session before anything else (it names the seat).
pub fn session() -> Result<Backend, String> {
    let (session, notifier) = LibSeatSession::new().map_err(|e| e.to_string())?;
    SESSION_NOTIFIER.with(|n| *n.borrow_mut() = Some(notifier));
    Ok(Backend::Udev(UdevData { session, libinput: None, gpu: None, keyboards: Vec::new() }))
}

thread_local! {
    static SESSION_NOTIFIER: std::cell::RefCell<Option<smithay::backend::session::libseat::LibSeatSessionNotifier>> = const { std::cell::RefCell::new(None) };
}

pub fn init(event_loop: &mut EventLoop<'static, Brasa>, state: &mut Brasa) -> Result<(), Box<dyn std::error::Error>> {
    let Backend::Udev(data) = &mut state.backend else { return Err("no session".into()) };
    let seat = data.session.seat();

    // Input.
    let mut libinput = Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(data.session.clone().into());
    libinput.udev_assign_seat(&seat).map_err(|_| "libinput could not open the seat")?;
    let input_backend = LibinputInputBackend::new(libinput.clone());
    data.libinput = Some(libinput);
    event_loop.handle().insert_source(input_backend, |mut event, _, state| {
        use smithay::backend::input::InputEvent;
        if let Backend::Udev(u) = &mut state.backend {
            match &mut event {
                InputEvent::DeviceAdded { device } => {
                    if device.has_capability(DeviceCapability::Keyboard) {
                        u.keyboards.push(device.clone());
                    }
                    // Tap to click on touchpads, as people expect.
                    let _ = device.config_tap_set_enabled(true);
                }
                InputEvent::DeviceRemoved { device } => u.keyboards.retain(|d| d != device),
                _ => {}
            }
        }
        state.process_input_event(event);
    })?;

    // Switching consoles away and back.
    let notifier = SESSION_NOTIFIER.with(|n| n.borrow_mut().take()).ok_or("session notifier missing")?;
    event_loop.handle().insert_source(notifier, |event, _, state| match event {
        SessionEvent::PauseSession => {
            info!("session paused (switched away)");
            if let Backend::Udev(u) = &mut state.backend {
                if let Some(l) = &mut u.libinput {
                    l.suspend();
                }
                if let Some(gpu) = &mut u.gpu {
                    gpu.manager.pause();
                }
            }
        }
        SessionEvent::ActivateSession => {
            info!("session active again");
            if let Backend::Udev(u) = &mut state.backend {
                if let Some(l) = &mut u.libinput {
                    let _ = l.resume();
                }
                if let Some(gpu) = &mut u.gpu {
                    if let Err(err) = gpu.manager.activate(false) {
                        error!("could not take the screens back: {err}");
                    }
                    for s in gpu.outputs.values_mut() {
                        s.redraw = Redraw::Idle;
                    }
                }
            }
            state.queue_redraw_all();
        }
    })?;

    // The GPU.
    let primary = primary_gpu(&seat)
        .ok()
        .flatten()
        .and_then(|p| DrmNode::from_path(p).ok())
        .or_else(|| all_gpus(&seat).ok()?.into_iter().find_map(|p| DrmNode::from_path(p).ok()))
        .ok_or("no GPU found")?;
    let udev = UdevBackend::new(&seat)?;
    let path = udev
        .device_list()
        .find(|(id, _)| *id == primary.dev_id() || primary.node_with_type(NodeType::Primary).and_then(|n| n.ok()).map(|n| n.dev_id()) == Some(*id))
        .map(|(_, p)| p.to_path_buf())
        .ok_or("primary GPU has no device node")?;
    add_gpu(state, &path)?;

    event_loop.handle().insert_source(udev, |event, _, state| match event {
        UdevEvent::Changed { device_id } => {
            let ours = matches!(&state.backend, Backend::Udev(u) if u.gpu.as_ref().map(|g| g.node.dev_id()) == Some(device_id));
            if ours {
                scan_connectors(state);
            }
        }
        UdevEvent::Added { .. } | UdevEvent::Removed { .. } => {}
    })?;
    Ok(())
}

fn add_gpu(state: &mut Brasa, path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let Backend::Udev(data) = &mut state.backend else { return Err("no session".into()) };
    let fd = data.session.open(path, OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK)?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let node = DrmNode::from_file(&fd)?;
    let (drm, notifier) = DrmDevice::new(fd.clone(), true)?;
    let gbm = GbmDevice::new(fd)?;

    let display = unsafe { EGLDisplay::new(gbm.clone())? };
    let software = EGLDevice::device_for_display(&display).map(|d| d.is_software()).unwrap_or(false);
    if software {
        warn!("GPU {path:?} draws in software (a virtual machine?); everything works, just slower");
    }
    let render_node = EGLDevice::device_for_display(&display)
        .ok()
        .and_then(|d| d.try_get_render_node().ok().flatten())
        .unwrap_or(node);
    let context = EGLContext::new(&display)?;
    let renderer = unsafe { GlesRenderer::new(context)? };

    let allocator = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
    let exporter = GbmFramebufferExporter::new(gbm.clone(), Some(render_node));
    let render_formats: FormatSet = renderer
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .filter(|f| !software || f.modifier == Modifier::Linear)
        .copied()
        .collect();
    let manager = DrmOutputManager::new(drm, allocator, exporter, Some(gbm), FORMATS.iter().copied(), render_formats);

    let token = state.loop_handle.insert_source(notifier, move |event, _meta, state| match event {
        DrmEvent::VBlank(crtc) => frame_done(state, crtc),
        DrmEvent::Error(err) => error!("display error: {err:?}"),
    })?;

    // Clients may share buffers with us (dmabuf) when the GPU can import them.
    state.shm_state.update_formats(renderer.shm_formats());
    // Not on software GPUs: their buffers carry no "finished drawing" fence, so
    // the compositor could read them half-drawn. Apps use shared memory there,
    // as they do under KWin on the same virtual card.
    let dmabuf_formats = renderer.dmabuf_formats();
    if !software && dmabuf_formats.iter().next().is_some() {
        match DmabufFeedbackBuilder::new(render_node.dev_id(), dmabuf_formats).build() {
            Ok(feedback) => {
                state.dmabuf_global = Some(state.dmabuf_state.create_global_with_default_feedback::<Brasa>(&state.display_handle, &feedback));
            }
            Err(err) => warn!("no dmabuf support: {err}"),
        }
    }

    // Software GPUs (the plain VM card) get every frame in full: their buffer ages
    // are unreliable. BRASA_FULL_REDRAW=1 does the same on a real GPU, to rule
    // out damage tracking when something looks stale.
    let full_redraw = software || std::env::var_os("BRASA_FULL_REDRAW").is_some();
    let no_planes = software || std::env::var_os("BRASA_NO_PLANES").is_some();
    data.gpu = Some(Gpu { node, full_redraw, no_planes, software, renderer, manager, outputs: HashMap::new(), _token: token });
    scan_connectors(state);
    Ok(())
}

/// Set up newly connected screens and drop unplugged ones.
fn scan_connectors(state: &mut Brasa) {
    let dh = state.display_handle.clone();
    let Backend::Udev(data) = &mut state.backend else { return };
    let Some(gpu) = &mut data.gpu else { return };
    let Ok(res) = gpu.manager.device().resource_handles() else { return };

    let mut connected = Vec::new();
    for &handle in res.connectors() {
        let Ok(info) = gpu.manager.device().get_connector(handle, true) else { continue };
        if info.state() == connector::State::Connected && !info.modes().is_empty() {
            connected.push(info);
        }
    }

    // Unplugged.
    let gone: Vec<crtc::Handle> = gpu
        .outputs
        .iter()
        .filter(|(_, s)| !connected.iter().any(|c| c.handle() == s.connector))
        .map(|(c, _)| *c)
        .collect();
    let mut removed = Vec::new();
    for crtc in gone {
        if let Some(s) = gpu.outputs.remove(&crtc) {
            info!(output = s.output.name(), "screen unplugged");
            dh.remove_global::<Brasa>(s.global);
            removed.push(s.output);
        }
    }

    // Plugged in: pick a display controller and mode for each new screen...
    let mut plans = Vec::new();
    {
        let device = gpu.manager.device();
        for info in connected {
            if gpu.outputs.values().any(|s| s.connector == info.handle()) {
                continue;
            }
            let used: Vec<crtc::Handle> = gpu.outputs.keys().copied().chain(plans.iter().map(|(_, c, _, _)| *c)).collect();
            let crtc = info
                .encoders()
                .iter()
                .filter_map(|e| device.get_encoder(*e).ok())
                .flat_map(|e| res.filter_crtcs(e.possible_crtcs()))
                .find(|c| !used.contains(c));
            let Some(crtc) = crtc else {
                warn!("no free display controller for {:?}", info.interface());
                continue;
            };
            let mode = info
                .modes()
                .iter()
                .find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED))
                .copied()
                .unwrap_or(info.modes()[0]);
            let planes = device.planes(&crtc).ok();
            plans.push((info, crtc, mode, planes));
        }
    }

    // ...then set each one up.
    let mut added = Vec::new();
    for (info, crtc, mode, planes) in plans {
        let name = format!("{}-{}", info.interface().as_str(), info.interface_id());
        let (phys_w, phys_h) = info.size().unwrap_or((0, 0));
        let output = Output::new(
            name.clone(),
            PhysicalProperties { size: (phys_w as i32, phys_h as i32).into(), subpixel: info.subpixel().into(), make: "Unknown".into(), model: "Unknown".into() },
        );
        let wl_mode = WlMode::from(mode);
        let scale = pick_scale(wl_mode.size.w, phys_w);
        let global = output.create_global::<Brasa>(&dh);
        output.set_preferred(wl_mode);
        output.change_current_state(Some(wl_mode), None, Some(Scale::Integer(scale)), None);
        let drm = gpu.manager.initialize_output::<_, OutputElement>(
            crtc,
            mode,
            &[info.handle()],
            &output,
            planes,
            &mut gpu.renderer,
            &DrmOutputRenderElements::default(),
        );
        match drm {
            Ok(drm) => {
                if std::env::var_os("BRASA_DEBUG_DAMAGE").is_some() {
                    // Tint everything that gets repainted, to see the damage.
                    drm.with_compositor(|c| c.set_debug_flags(smithay::backend::renderer::DebugFlags::TINT));
                }
                info!(output = name, size = ?wl_mode.size, refresh = wl_mode.refresh, scale, "screen ready");
                gpu.outputs.insert(crtc, OutputSurface { output: output.clone(), connector: info.handle(), drm, global, redraw: Redraw::Idle });
                added.push(output);
            }
            Err(err) => {
                warn!(output = name, "could not set up the screen: {err}");
                dh.remove_global::<Brasa>(global);
            }
        }
    }

    for output in removed {
        state.space.unmap_output(&output);
    }
    // New screens go to the right of the others.
    for output in added {
        let x: i32 = state.space.outputs().filter_map(|o| state.space.output_geometry(o)).map(|g| g.loc.x + g.size.w).max().unwrap_or(0);
        output.change_current_state(None, None, None, Some((x, 0).into()));
        state.space.map_output(&output, (x, 0));
    }
    // Start the pointer in the middle of the first screen.
    if let Some(geo) = state.space.outputs().next().and_then(|o| state.space.output_geometry(o)) {
        let p = state.pointer.current_location();
        if !geo.to_f64().contains(p) || p == (0.0, 0.0).into() {
            state.pointer.set_location(geo.to_f64().loc + geo.size.to_f64().to_point().downscale(2.0));
        }
    }
    crate::shell::outputs_changed(state);
}

/// 2x on high-density screens (above ~180 dpi), 1x otherwise.
fn pick_scale(width_px: i32, width_mm: u32) -> i32 {
    if width_mm == 0 {
        return 1;
    }
    let dpi = width_px as f64 / (width_mm as f64 / 25.4);
    if dpi > 180.0 { 2 } else { 1 }
}

fn crtc_for(state: &Brasa, output: &Output) -> Option<crtc::Handle> {
    let Backend::Udev(u) = &state.backend else { return None };
    u.gpu.as_ref()?.outputs.iter().find(|(_, s)| &s.output == output).map(|(c, _)| *c)
}

pub fn queue_redraw(state: &mut Brasa, output: &Output) {
    let Some(crtc) = crtc_for(state, output) else { return };
    let Backend::Udev(u) = &mut state.backend else { return };
    let Some(s) = u.gpu.as_mut().and_then(|g| g.outputs.get_mut(&crtc)) else { return };
    match s.redraw {
        Redraw::Idle => {
            s.redraw = Redraw::Queued;
            state.loop_handle.insert_idle(move |state| render_output(state, crtc));
        }
        Redraw::Waiting { .. } => s.redraw = Redraw::Waiting { again: true },
        Redraw::Queued => {}
    }
}

fn render_output(state: &mut Brasa, crtc: crtc::Handle) {
    let output = {
        let Backend::Udev(u) = &state.backend else { return };
        let Some(s) = u.gpu.as_ref().and_then(|g| g.outputs.get(&crtc)) else { return };
        if s.redraw != Redraw::Queued {
            return;
        }
        s.output.clone()
    };
    if !state.backend_active() {
        set_redraw(state, crtc, Redraw::Idle);
        return;
    }
    render::prepare(state, &output);
    let time = state.clock.now().into();
    let pointer = state.pointer.current_location();
    let Brasa { backend, space, theme, wallpaper, cursors, cursor_status, dnd_icon, blur_cache, lock, .. } = state;
    let Backend::Udev(u) = backend else { return };
    let Some(gpu) = &mut u.gpu else { return };
    let Some(surface) = gpu.outputs.get_mut(&crtc) else { return };
    let blur = (!gpu.software && std::env::var_os("BRASA_NO_BLUR").is_none()).then_some(blur_cache);
    let mut scene = Scene { space, theme, wallpaper, cursors, cursor_status, pointer, dnd_icon: dnd_icon.as_ref(), time, show_cursor: true, blur, lock };
    let mut elements = render::output_elements(&mut gpu.renderer, &mut scene, &output);
    let clear = render::clear_color(theme);
    if gpu.full_redraw {
        // A fresh full-screen backdrop each frame makes the whole frame count as
        // changed, so nothing relies on buffer ages.
        elements.push(render::full_damage_backdrop(&output, clear));
    }
    // Software GPUs: compose everything into one buffer (no cursor or overlay
    // planes, no direct scanout of client buffers).
    let flags = if gpu.no_planes { FrameFlags::empty() } else { FrameFlags::DEFAULT };
    let result = surface.drm.render_frame(&mut gpu.renderer, &elements, clear, flags);
    if debug_frames() {
        let outcome = match &result {
            Ok(f) if f.is_empty => "empty".to_string(),
            Ok(_) => "drawn".to_string(),
            Err(e) => format!("error {e:?}"),
        };
        info!(elements = elements.len(), outcome, "frame");
    }
    let render_states = result.as_ref().ok().map(|f| f.states.clone());
    let next = match result {
        Ok(frame) if !frame.is_empty => match surface.drm.queue_frame(()) {
            Ok(()) => Redraw::Waiting { again: false },
            Err(err) => {
                warn!("could not show the frame: {err}");
                Redraw::Idle
            }
        },
        Ok(_) => {
            // Nothing changed on screen. Wait about one refresh before drawing
            // again, so an app that redraws without changing anything doesn't
            // spin the CPU.
            let refresh = output.current_mode().map(|m| m.refresh).unwrap_or(60_000).max(1000);
            let delay = Duration::from_micros(1_000_000_000 / refresh as u64);
            state.loop_handle.insert_source(Timer::from_duration(delay), move |_, _, state| {
                frame_done(state, crtc);
                TimeoutAction::Drop
            }).ok();
            Redraw::Waiting { again: false }
        }
        Err(err) => {
            warn!("could not draw: {err:?}");
            Redraw::Idle
        }
    };
    set_redraw(state, crtc, next);
    if let Some(states) = render_states {
        state.update_primary_outputs(&output, &states);
    }
    state.send_frames(&output);
}

fn set_redraw(state: &mut Brasa, crtc: crtc::Handle, redraw: Redraw) {
    if let Backend::Udev(u) = &mut state.backend {
        if let Some(s) = u.gpu.as_mut().and_then(|g| g.outputs.get_mut(&crtc)) {
            s.redraw = redraw;
        }
    }
}

/// `BRASA_DEBUG_FRAMES=1`: log every frame drawn and every frame that reaches
/// the screen.
pub fn debug_frames() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("BRASA_DEBUG_FRAMES").is_some())
}

/// A frame reached the screen (or the idle wait ended): draw again if asked.
fn frame_done(state: &mut Brasa, crtc: crtc::Handle) {
    if debug_frames() {
        info!("frame done");
    }
    let Backend::Udev(u) = &mut state.backend else { return };
    let Some(s) = u.gpu.as_mut().and_then(|g| g.outputs.get_mut(&crtc)) else { return };
    let _ = s.drm.frame_submitted();
    let again = matches!(s.redraw, Redraw::Waiting { again: true });
    if again {
        s.redraw = Redraw::Queued;
        state.loop_handle.insert_idle(move |state| render_output(state, crtc));
    } else {
        s.redraw = Redraw::Idle;
    }
}

impl Brasa {
    fn backend_active(&self) -> bool {
        match &self.backend {
            Backend::Udev(u) => u.session.is_active(),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pick_scale;

    #[test]
    fn scale_follows_pixel_density() {
        assert_eq!(pick_scale(1920, 527), 1); // 24" 1080p
        assert_eq!(pick_scale(2560, 597), 1); // 27" 1440p
        assert_eq!(pick_scale(3840, 344), 2); // 15.6" 4K laptop
        assert_eq!(pick_scale(1920, 0), 1); // unknown size (a VM)
    }
}
