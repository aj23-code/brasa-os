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
        drm::control::{connector, crtc, Device as _, Mode as DrmMode, ModeTypeFlags},
        input::{DeviceCapability, Libinput},
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::DeviceFd,
    wayland::dmabuf::{DmabufFeedback, DmabufFeedbackBuilder},
};
use tracing::{error, info, warn};

use crate::{
    backend::Backend,
    edid,
    output_management::{self, HeadChange, HeadState, ModeState},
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
    /// Every input device, to set up again when Settings changes.
    devices: Vec<smithay::reexports::input::Device>,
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
    /// The GPU apps draw with and the buffer formats it takes from them;
    /// None on software GPUs (no GPU buffers from apps there).
    import: Option<(libc::dev_t, FormatSet)>,
    /// The drawing GPU's render node: app buffers are tagged with it, which
    /// the framebuffer exporter checks before showing one directly.
    render_node: DrmNode,
    manager: Manager,
    outputs: HashMap<crtc::Handle, OutputSurface>,
    /// Connected screens that are turned off (in settings, or by a display tool).
    off: Vec<Head>,
    _token: RegistrationToken,
}

/// A connected screen: which it is and what it can show.
#[derive(Clone, Debug)]
struct Head {
    connector: connector::Handle,
    /// The connector's name, e.g. "HDMI-A-1".
    name: String,
    identity: edid::Identity,
    size_mm: (u32, u32),
    subpixel: smithay::output::Subpixel,
    modes: Vec<DrmMode>,
    /// The display controllers that can drive it.
    crtcs: Vec<crtc::Handle>,
    /// While turned off: how it was, so turning it on puts it back (its
    /// panels included, which stay attached to the same output).
    kept: Option<Kept>,
}

#[derive(Clone, Debug)]
struct Kept {
    output: Output,
    mode: DrmMode,
    scale: f64,
    position: (i32, i32),
}

impl Head {
    /// How Brasa's settings know this screen.
    fn id(&self) -> String {
        let id = self.identity.id();
        if id.is_empty() { self.name.clone() } else { id }
    }

    fn preferred(&self) -> DrmMode {
        self.modes.iter().find(|m| m.mode_type().contains(ModeTypeFlags::PREFERRED)).copied().unwrap_or(self.modes[0])
    }

    fn mode_states(&self) -> Vec<ModeState> {
        self.modes
            .iter()
            .map(|m| {
                let wl = WlMode::from(*m);
                ModeState { width: wl.size.w, height: wl.size.h, refresh: wl.refresh, preferred: m.mode_type().contains(ModeTypeFlags::PREFERRED) }
            })
            .collect()
    }

    /// The mode matching a request (see `output_management::find_mode`).
    fn find_mode(&self, wanted: (i32, i32, i32)) -> Option<DrmMode> {
        output_management::find_mode(&self.mode_states(), wanted).map(|i| self.modes[i])
    }

    fn state(&self, enabled: bool) -> HeadState {
        let description = [self.identity.make.as_str(), self.identity.model.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
        HeadState {
            name: self.name.clone(),
            description: if description.is_empty() { self.name.clone() } else { format!("{description} ({})", self.name) },
            make: self.identity.make.clone(),
            model: self.identity.model.clone(),
            serial: self.identity.serial.clone(),
            size_mm: (self.size_mm.0 as i32, self.size_mm.1 as i32),
            modes: self.mode_states(),
            enabled,
            current: None,
            position: (0, 0),
            scale: 1.0,
        }
    }
}

struct OutputSurface {
    output: Output,
    head: Head,
    drm: Surface,
    global: GlobalId,
    redraw: Redraw,
    /// Turned off while idle (DPMS): nothing is drawn.
    dark: bool,
    /// The next frame repaints everything (after waking).
    repaint_all: bool,
    /// The colour temperature its gamma table shows (night light); 0 when
    /// unknown (just set up, or back from another console).
    kelvin: u32,
    /// Frame timing, summarised now and then (`FrameStats`).
    stats: FrameStats,
    /// Which buffer formats to ask apps for (`ScanoutFeedback`).
    feedback: Option<ScanoutFeedback>,
}

/// Buffer formats to ask apps for on one screen. Normally the ones the GPU
/// draws from. A window the screen could show as it is (a full-screen game)
/// is asked for formats the screen itself takes too (the scanout tranche):
/// then the display hardware shows the app's own frames, with no copy into
/// Brasa's picture of the screen (direct scanout), which is quicker and
/// lower-latency. Smithay falls back to copying whenever it can't.
#[derive(Clone)]
struct ScanoutFeedback {
    render: DmabufFeedback,
    scanout: DmabufFeedback,
}

impl ScanoutFeedback {
    fn new(render_dev: libc::dev_t, render_formats: &FormatSet, display_dev: libc::dev_t, planes: &smithay::backend::drm::Planes) -> Option<Self> {
        // Only formats Brasa can also draw from, so a frame the screen turns
        // down can still be copied.
        let screen: FormatSet = planes.primary.iter().chain(planes.overlay.iter())
            .flat_map(|p| p.formats.iter().copied())
            .filter(|f| render_formats.contains(f))
            .collect();
        let render = DmabufFeedbackBuilder::new(render_dev, render_formats.iter().copied()).build().ok()?;
        let scanout = DmabufFeedbackBuilder::new(render_dev, render_formats.iter().copied())
            .add_preference_tranche(display_dev, Some(smithay::reexports::wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_feedback_v1::TrancheFlags::Scanout), screen)
            .build()
            .ok()?;
        Some(ScanoutFeedback { render, scanout })
    }
}

/// Frame timing for one screen, for finding stutter: a debug switch, off
/// unless the file `$XDG_RUNTIME_DIR/brasa/frame-stats` exists. Then each
/// screen's timing is written to the log every few seconds. It can be switched
/// on and off without logging out: `touch` the file, watch
/// `journalctl -t brasa-compositor`, then remove it. While off, nothing is
/// counted; the file is looked for once every few seconds.
struct FrameStats {
    /// The switch file existed when last looked for.
    on: bool,
    since: std::time::Instant,
    /// Frames drawn and sent to the screen, and ones with nothing new.
    drawn: u32,
    empty: u32,
    /// Time spent building and drawing frames on the CPU side.
    work: Duration,
    worst_work: Duration,
    /// Frames the screen showed more than a refresh and a half after they were
    /// sent: they missed a refresh (the GPU was late), which is a stutter.
    late: u32,
    worst_wait: Duration,
    sent_at: Option<std::time::Instant>,
    /// Frames the screen showed straight from an app's buffer (direct scanout).
    direct: u32,
    /// How the full-screen window was last shown, if one was on top.
    fullscreen: Option<String>,
    /// The last frame's elements while a full-screen window was on top,
    /// top first (`render::describe`).
    scene: Vec<String>,
}

impl FrameStats {
    const EVERY: Duration = Duration::from_secs(5);

    fn new() -> Self {
        FrameStats { on: false, since: std::time::Instant::now(), drawn: 0, empty: 0, work: Duration::ZERO, worst_work: Duration::ZERO, late: 0, worst_wait: Duration::ZERO, sent_at: None, direct: 0, fullscreen: None, scene: Vec::new() }
    }

    fn rendered(&mut self, work: Duration, drawn: bool) {
        if !self.on {
            return;
        }
        if drawn {
            self.drawn += 1;
        } else {
            self.empty += 1;
        }
        self.work += work;
        self.worst_work = self.worst_work.max(work);
    }

    /// The screen showed the frame sent at `sent_at`.
    fn shown(&mut self, refresh: Duration) {
        let Some(sent) = self.sent_at.take() else { return };
        if !self.on {
            return;
        }
        let wait = sent.elapsed();
        self.worst_wait = self.worst_wait.max(wait);
        if wait > refresh * 3 / 2 {
            self.late += 1;
        }
    }

    /// Every few seconds: log what was counted, if switched on, and look for
    /// the switch file again.
    fn report(&mut self, name: &str, refresh: Duration) {
        if self.since.elapsed() < Self::EVERY {
            return;
        }
        if self.on && self.drawn + self.empty > 0 {
            let frames = self.drawn + self.empty;
            let ms = |d: Duration| (d.as_secs_f64() * 10_000.0).round() / 10.0;
            info!(
                output = name,
                secs = self.since.elapsed().as_secs(),
                drawn = self.drawn,
                empty = self.empty,
                late = self.late,
                direct = self.direct,
                fullscreen = self.fullscreen.as_deref().unwrap_or("none"),
                avg_work_ms = ms(self.work / frames),
                worst_work_ms = ms(self.worst_work),
                worst_wait_ms = ms(self.worst_wait),
                budget_ms = ms(refresh),
                "frame stats"
            );
            if !self.scene.is_empty() {
                info!(output = name, elements = ?self.scene, "full-screen frame");
            }
        }
        let sent_at = self.sent_at;
        *self = FrameStats::new();
        self.sent_at = sent_at;
        self.on = std::env::var_os("XDG_RUNTIME_DIR").is_some_and(|d| std::path::Path::new(&d).join("brasa/frame-stats").exists());
    }
}

/// How long one refresh of `output` lasts.
fn refresh_period(output: &Output) -> Duration {
    let refresh = output.current_mode().map(|m| m.refresh).unwrap_or(60_000).max(1000);
    Duration::from_micros(1_000_000_000 / refresh as u64)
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

    /// Take an app's GPU buffer. It is tagged with the GPU it is for, or
    /// Smithay never considers it for direct scanout.
    pub fn import_dmabuf(&mut self, dmabuf: &smithay::backend::allocator::dmabuf::Dmabuf) -> bool {
        let Some(gpu) = self.gpu.as_mut() else { return false };
        if gpu.renderer.import_dmabuf(dmabuf, None).is_err() {
            return false;
        }
        dmabuf.set_node(Some(gpu.render_node));
        true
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
    Ok(Backend::Udev(UdevData { session, libinput: None, gpu: None, keyboards: Vec::new(), devices: Vec::new() }))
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
                    // Mice and touchpads as Settings says (tap to click by default).
                    crate::settings::configure_device(device, &state.settings.input);
                    u.devices.push(device.clone());
                }
                InputEvent::DeviceRemoved { device } => {
                    u.keyboards.retain(|d| d != device);
                    u.devices.retain(|d| d != device);
                }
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
                        s.kelvin = 0;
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
    let gpu_fd = fd.clone();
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
    let import = (!software).then(|| (render_node.dev_id(), renderer.dmabuf_formats()));

    let token = state.loop_handle.insert_source(notifier, move |event, _meta, state| match event {
        DrmEvent::VBlank(crtc) => {
            if let Backend::Udev(u) = &mut state.backend {
                if let Some(s) = u.gpu.as_mut().and_then(|g| g.outputs.get_mut(&crtc)) {
                    let refresh = refresh_period(&s.output);
                    s.stats.shown(refresh);
                }
            }
            frame_done(state, crtc)
        }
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
    // Explicit sync, where the GPU's driver can wait on sync points (not on
    // software GPUs: their buffers aren't GPU buffers). BRASA_NO_SYNCOBJ=1
    // leaves it out, to rule it out when frames look wrong.
    if !software && std::env::var_os("BRASA_NO_SYNCOBJ").is_none() && state.syncobj_state.is_none() {
        let fd = gpu_fd.clone();
        if smithay::wayland::drm_syncobj::supports_syncobj_eventfd(&fd) {
            state.syncobj_state = Some(smithay::wayland::drm_syncobj::DrmSyncobjState::new::<Brasa>(&state.display_handle, fd));
            info!("explicit sync on");
        }
    }
    // Screen and window captures may use GPU buffers the GPU draws straight
    // into (not on software GPUs, for the same reason).
    let offer = (!software).then(|| crate::image_capture::dmabuf_offer(render_node.dev_id(), renderer.egl_context().dmabuf_render_formats().iter().copied())).flatten();
    state.image_capture.set_dmabuf(offer);

    // Software GPUs (the plain VM card) get every frame in full: their buffer ages
    // are unreliable. BRASA_FULL_REDRAW=1 does the same on a real GPU, to rule
    // out damage tracking when something looks stale.
    let full_redraw = software || std::env::var_os("BRASA_FULL_REDRAW").is_some();
    let no_planes = software || std::env::var_os("BRASA_NO_PLANES").is_some();
    data.gpu = Some(Gpu { node, full_redraw, no_planes, software, renderer, import, render_node, manager, outputs: HashMap::new(), off: Vec::new(), _token: token });
    scan_connectors(state);
    Ok(())
}

/// The screen's EDID, if the connector has one.
fn read_edid(device: &impl smithay::reexports::drm::control::Device, handle: connector::Handle) -> Option<edid::Identity> {
    let props = device.get_properties(handle).ok()?;
    let (ids, values) = props.as_props_and_values();
    ids.iter().zip(values).find_map(|(id, value)| {
        let info = device.get_property(*id).ok()?;
        if info.name().to_str() != Ok("EDID") || *value == 0 {
            return None;
        }
        edid::parse(&device.get_property_blob(*value).ok()?)
    })
}

/// Set up newly connected screens and drop unplugged ones. New screens get
/// their saved arrangement from Brasa's settings, else their preferred mode
/// to the right of the others.
fn scan_connectors(state: &mut Brasa) {
    let dh = state.display_handle.clone();
    let settings = state.settings.clone();
    let Backend::Udev(data) = &mut state.backend else { return };
    let Some(gpu) = &mut data.gpu else { return };
    let Ok(res) = gpu.manager.device().resource_handles() else { return };

    let mut connected: Vec<Head> = Vec::new();
    {
        let device = gpu.manager.device();
        for &handle in res.connectors() {
            let Ok(info) = device.get_connector(handle, true) else { continue };
            if info.state() != connector::State::Connected || info.modes().is_empty() {
                continue;
            }
            let crtcs = info.encoders().iter().filter_map(|e| device.get_encoder(*e).ok()).flat_map(|e| res.filter_crtcs(e.possible_crtcs())).collect();
            connected.push(Head {
                connector: handle,
                name: format!("{}-{}", info.interface().as_str(), info.interface_id()),
                identity: read_edid(device, handle).unwrap_or_default(),
                size_mm: info.size().unwrap_or((0, 0)),
                subpixel: info.subpixel().into(),
                modes: info.modes().to_vec(),
                crtcs,
                kept: None,
            });
        }
    }

    // Unplugged.
    let gone: Vec<crtc::Handle> = gpu.outputs.iter().filter(|(_, s)| !connected.iter().any(|c| c.connector == s.head.connector)).map(|(c, _)| *c).collect();
    let mut removed = Vec::new();
    for crtc in gone {
        if let Some(s) = gpu.outputs.remove(&crtc) {
            info!(output = s.output.name(), "screen unplugged");
            dh.remove_global::<Brasa>(s.global);
            removed.push(s.output);
        }
    }
    gpu.off.retain(|h| connected.iter().any(|c| c.connector == h.connector));

    // Plugged in: on or off as saved (but never every screen off).
    let new: Vec<Head> = connected.into_iter().filter(|h| !gpu.outputs.values().any(|s| s.head.connector == h.connector) && !gpu.off.iter().any(|o| o.connector == h.connector)).collect();
    let (mut on, mut off): (Vec<Head>, Vec<Head>) = new.into_iter().partition(|h| settings.display(&h.id(), &h.name).map(|d| d.enabled).unwrap_or(true));
    if gpu.outputs.is_empty() && on.is_empty() && !off.is_empty() {
        on.push(off.remove(0));
    }
    for h in &off {
        info!(output = h.name, "screen connected, kept off as saved");
    }
    gpu.off.extend(off);

    for output in removed {
        state.space.unmap_output(&output);
    }
    for head in on {
        let saved = settings.display(&head.id(), &head.name).cloned();
        let wanted = saved.as_ref().and_then(|d| Some((d.width? as i32, d.height? as i32, d.refresh.map(|r| (r * 1000.0).round() as i32).unwrap_or(0))));
        let mode = wanted.and_then(|w| head.find_mode(w));
        let scale = saved.as_ref().and_then(|d| d.scale).filter(|s| output_management::SCALES.contains(s));
        let position = saved.as_ref().and_then(|d| Some((d.x?, d.y?)));
        enable(state, head, mode, scale, position);
    }
    screens_changed(state);
}

/// Smithay's scale for a number: whole numbers stay whole.
fn scale_of(scale: f64) -> Scale {
    if scale.fract() == 0.0 { Scale::Integer(scale as i32) } else { Scale::Fractional(scale) }
}

/// Turn a screen on: a display controller, the mode, a wl_output, and a place
/// in the layout. What isn't given is as it was before it was turned off,
/// else the preferred mode, the scale for its density, and to the right of
/// the others.
fn enable(state: &mut Brasa, mut head: Head, mode: Option<DrmMode>, scale: Option<f64>, position: Option<(i32, i32)>) -> bool {
    let kept = head.kept.take();
    let mode = mode.or(kept.as_ref().map(|k| k.mode)).unwrap_or_else(|| head.preferred());
    let scale = scale.or(kept.as_ref().map(|k| k.scale)).unwrap_or_else(|| pick_scale(WlMode::from(mode).size.w, head.size_mm.0) as f64);
    let position = position.or(kept.as_ref().map(|k| k.position));
    let dh = state.display_handle.clone();
    let Backend::Udev(data) = &mut state.backend else { return false };
    let Some(gpu) = &mut data.gpu else { return false };
    let Some(crtc) = head.crtcs.iter().copied().find(|c| !gpu.outputs.contains_key(c)) else {
        warn!(output = head.name, "no free display controller");
        gpu.off.push(head);
        return false;
    };
    let planes = gpu.manager.device().planes(&crtc).ok();
    let feedback = match (&gpu.import, &planes) {
        (Some((dev, formats)), Some(planes)) if !gpu.no_planes => ScanoutFeedback::new(*dev, formats, gpu.node.dev_id(), planes),
        _ => None,
    };
    let make = if head.identity.make.is_empty() { "Unknown".into() } else { head.identity.make.clone() };
    let model = if head.identity.model.is_empty() { "Unknown".into() } else { head.identity.model.clone() };
    let output = kept.map(|k| k.output).unwrap_or_else(|| Output::new(head.name.clone(), PhysicalProperties { size: (head.size_mm.0 as i32, head.size_mm.1 as i32).into(), subpixel: head.subpixel, make, model }));
    let wl_mode = WlMode::from(mode);
    let global = output.create_global::<Brasa>(&dh);
    output.set_preferred(WlMode::from(head.preferred()));
    output.change_current_state(Some(wl_mode), None, Some(scale_of(scale)), None);
    let drm = gpu.manager.initialize_output::<_, OutputElement>(crtc, mode, &[head.connector], &output, planes, &mut gpu.renderer, &DrmOutputRenderElements::default());
    match drm {
        Ok(drm) => {
            if std::env::var_os("BRASA_DEBUG_DAMAGE").is_some() {
                // Tint everything that gets repainted, to see the damage.
                drm.with_compositor(|c| c.set_debug_flags(smithay::backend::renderer::DebugFlags::TINT));
            }
            info!(output = head.name, id = head.id(), size = ?wl_mode.size, refresh = wl_mode.refresh, scale, "screen ready");
            gpu.outputs.insert(crtc, OutputSurface { output: output.clone(), head, drm, global, redraw: Redraw::Idle, dark: false, repaint_all: false, kelvin: 0, stats: FrameStats::new(), feedback });
        }
        Err(err) => {
            warn!(output = head.name, "could not set up the screen: {err}");
            dh.remove_global::<Brasa>(global);
            gpu.off.push(head);
            return false;
        }
    }
    let (x, y) = position.unwrap_or_else(|| {
        let right = state.space.outputs().filter(|o| *o != &output).filter_map(|o| state.space.output_geometry(o)).map(|g| g.loc.x + g.size.w).max().unwrap_or(0);
        (right, 0)
    });
    output.change_current_state(None, None, None, Some((x, y).into()));
    state.space.map_output(&output, (x, y));
    true
}

/// Turn a screen off (it stays listed, so it can be turned on again).
fn disable(state: &mut Brasa, name: &str) {
    let dh = state.display_handle.clone();
    let Backend::Udev(data) = &mut state.backend else { return };
    let Some(gpu) = &mut data.gpu else { return };
    let Some(crtc) = gpu.outputs.iter().find(|(_, s)| s.head.name == name).map(|(c, _)| *c) else { return };
    let Some(s) = gpu.outputs.remove(&crtc) else { return };
    let _ = s.drm.with_compositor(|c| c.clear());
    dh.remove_global::<Brasa>(s.global.clone());
    info!(output = name, "screen turned off");
    let output = s.output.clone();
    let mut head = s.head.clone();
    head.kept = Some(Kept {
        output: output.clone(),
        mode: s.head.modes.iter().copied().find(|m| Some(WlMode::from(*m)) == output.current_mode()).unwrap_or_else(|| s.head.preferred()),
        scale: output.current_scale().fractional_scale(),
        position: (output.current_location().x, output.current_location().y),
    });
    gpu.off.push(head);
    drop(s);
    state.space.unmap_output(&output);
}

/// After screens were added, removed or rearranged: keep the pointer on a
/// screen, lay out panels and windows again, tell display tools.
fn screens_changed(state: &mut Brasa) {
    if let Some(geo) = state.space.outputs().next().and_then(|o| state.space.output_geometry(o)) {
        let p = state.pointer.current_location();
        let on_a_screen = state.space.outputs().filter_map(|o| state.space.output_geometry(o)).any(|g| g.to_f64().contains(p));
        if !on_a_screen || p == (0.0, 0.0).into() {
            state.pointer.set_location(geo.to_f64().loc + geo.size.to_f64().to_point().downscale(2.0));
        }
    }
    crate::shell::outputs_changed(state);
    output_management::refresh(state);
}

/// Every connected screen, on or off, for display tools.
pub fn heads(state: &Brasa) -> Vec<HeadState> {
    let Backend::Udev(u) = &state.backend else { return Vec::new() };
    let Some(gpu) = &u.gpu else { return Vec::new() };
    let mut heads: Vec<HeadState> = gpu
        .outputs
        .values()
        .map(|s| {
            let mut h = s.head.state(true);
            let current = s.output.current_mode();
            h.current = s.head.modes.iter().position(|m| Some(WlMode::from(*m)) == current);
            h.position = state.space.output_geometry(&s.output).map(|g| (g.loc.x, g.loc.y)).unwrap_or((0, 0));
            h.scale = s.output.current_scale().fractional_scale();
            h
        })
        .chain(gpu.off.iter().map(|h| h.state(false)))
        .collect();
    heads.sort_by(|a, b| a.name.cmp(&b.name));
    heads
}

/// Change screens: on or off, mode, position, scale. Checked first; with
/// `test_only` nothing changes.
pub fn apply_heads(state: &mut Brasa, changes: &[HeadChange], test_only: bool) -> Result<(), String> {
    output_management::check(&heads(state), changes)?;
    if test_only {
        return Ok(());
    }
    for c in changes.iter().filter(|c| !c.enabled) {
        disable(state, &c.name);
    }
    let mut problems = Vec::new();
    for c in changes.iter().filter(|c| c.enabled) {
        let Backend::Udev(u) = &mut state.backend else { break };
        let Some(gpu) = &mut u.gpu else { break };
        // Off: turn it on as asked.
        if let Some(i) = gpu.off.iter().position(|h| h.name == c.name) {
            let head = gpu.off.remove(i);
            let mode = c.mode.and_then(|m| head.find_mode(m));
            if !enable(state, head, mode, c.scale, c.position) {
                problems.push(format!("{} could not be turned on", c.name));
            }
            continue;
        }
        // On: change what was asked.
        let Some((&crtc, s)) = gpu.outputs.iter().find(|(_, s)| s.head.name == c.name) else { continue };
        let output = s.output.clone();
        if let Some(mode) = c.mode.and_then(|m| s.head.find_mode(m)) {
            if output.current_mode() != Some(WlMode::from(mode)) {
                match gpu.manager.use_mode::<_, OutputElement>(&crtc, mode, &mut gpu.renderer, &DrmOutputRenderElements::default()) {
                    Ok(()) => {
                        output.change_current_state(Some(WlMode::from(mode)), None, None, None);
                        info!(output = c.name, size = ?WlMode::from(mode).size, "mode changed");
                    }
                    Err(err) => problems.push(format!("{}: {err}", c.name)),
                }
            }
        }
        if let Some(scale) = c.scale {
            output.change_current_state(None, None, Some(scale_of(scale)), None);
        }
        if let Some((x, y)) = c.position {
            output.change_current_state(None, None, None, Some((x, y).into()));
            state.space.map_output(&output, (x, y));
        }
    }
    screens_changed(state);
    state.queue_redraw_all();
    if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
}

pub fn input_devices(u: &UdevData) -> Vec<smithay::reexports::input::Device> {
    u.devices.clone()
}

/// Draw every screen in full next frame.
pub fn repaint_all(state: &mut Brasa) {
    let Backend::Udev(u) = &mut state.backend else { return };
    let Some(gpu) = &mut u.gpu else { return };
    for s in gpu.outputs.values_mut() {
        s.repaint_all = true;
    }
}

/// Screens on or off (idle): off clears each display controller (DPMS off);
/// on repaints everything.
pub fn set_power(state: &mut Brasa, on: bool) {
    let Backend::Udev(u) = &mut state.backend else { return };
    let Some(gpu) = &mut u.gpu else { return };
    for s in gpu.outputs.values_mut() {
        if on {
            s.dark = false;
            s.repaint_all = true;
            s.redraw = Redraw::Idle;
        } else if !s.dark {
            s.dark = true;
            if let Err(err) = s.drm.with_compositor(|c| c.clear()) {
                warn!(output = s.head.name, "could not turn the screen off: {err}");
            }
        }
    }
    info!(on, "screens");
    if on {
        state.queue_redraw_all();
    }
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
        (s.output.clone(), s.dark)
    };
    let (output, dark) = output;
    if dark {
        // Off while idle: draw nothing until woken.
        set_redraw(state, crtc, Redraw::Idle);
        return;
    }
    if !state.backend_active() {
        set_redraw(state, crtc, Redraw::Idle);
        return;
    }
    let work_started = std::time::Instant::now();
    render::prepare(state, &output);
    let time = state.clock.now().into();
    let pointer = state.pointer.current_location();
    let Brasa { backend, space, theme, wallpaper, cursors, cursor_status, dnd_icon, blur_cache, lock, minimized, closing, screencopy, image_capture, window_preview, snap_preview, switcher, .. } = state;
    let Backend::Udev(u) = backend else { return };
    let Some(gpu) = &mut u.gpu else { return };
    let Some(surface) = gpu.outputs.get_mut(&crtc) else { return };
    let blur = (!gpu.software && std::env::var_os("BRASA_NO_BLUR").is_none()).then_some(blur_cache);
    let mut scene = Scene { space, theme, wallpaper, cursors, cursor_status, pointer, dnd_icon: dnd_icon.as_ref(), time, show_cursor: true, blur, lock, minimizing: minimized, closing, snap: snap_preview.clone(), switcher: switcher.as_ref() };
    let mut elements = render::output_elements(&mut gpu.renderer, &mut scene, &output);
    set_vrr(surface, vrr_wanted(scene.space, &output));
    let clear = render::clear_color(theme);
    if gpu.full_redraw || std::mem::take(&mut surface.repaint_all) {
        // A fresh full-screen backdrop each frame makes the whole frame count as
        // changed, so nothing relies on buffer ages.
        elements.push(render::full_damage_backdrop(&output, clear));
    }
    // Software GPUs: compose everything into one buffer (no cursor or overlay
    // planes, no direct scanout of client buffers).
    // A full-screen game's frames may be in another format than Brasa's
    // picture of the screen (8-bit against 10-bit): the screen may still show
    // them as they are. Smithay tests each frame with the display first and
    // composes it as usual when the screen turns it down.
    let flags = if gpu.no_planes { FrameFlags::empty() } else { FrameFlags::DEFAULT | FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY };
    let started = std::time::Instant::now();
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
    // Apps capturing this screen get the same scene.
    if let Ok(frame) = &result {
        crate::screencopy::after_render(screencopy, &mut gpu.renderer, &output, &elements, clear, !frame.is_empty, time);
        crate::image_capture::after_render(image_capture, scene.space, &mut gpu.renderer, &output, &elements, clear, !frame.is_empty, time);
    }
    // The dock's window pictures, drawn with the same GPU.
    crate::window_preview::after_render(window_preview, &mut gpu.renderer, theme);
    // A slow frame holds up input too (keys arrive late, and repeat).
    let took = started.elapsed();
    if took > Duration::from_millis(50) {
        warn!(output = surface.head.name, ?took, "slow frame");
    }
    let drawn = matches!(&result, Ok(f) if !f.is_empty);
    if surface.stats.on {
        surface.stats.rendered(work_started.elapsed(), drawn);
        if let Ok(frame) = &result {
            if drawn && matches!(frame.primary_element, smithay::backend::drm::compositor::PrimaryPlaneElement::Element(_)) {
                surface.stats.direct += 1;
            }
            let top = crate::shell::top_window(scene.space, Some(&output)).filter(|w| crate::shell::is_fullscreen(w));
            if let Some(s) = top.and_then(|w| smithay::wayland::seat::WaylandFocus::wl_surface(w)) {
                let shown = frame.states.element_render_state(&*s).map(|r| format!("{:?}", r.presentation_state));
                surface.stats.fullscreen = shown.or(surface.stats.fullscreen.take());
                let scale = smithay::utils::Scale::from(output.current_scale().fractional_scale());
                surface.stats.scene = elements
                    .iter()
                    .take(16)
                    .map(|e| {
                        let shown = frame.states.element_render_state(smithay::backend::renderer::element::Element::id(e).clone()).map(|r| format!("{:?}", r.presentation_state)).unwrap_or_else(|| "-".into());
                        format!("{} [{shown}]", render::describe(e, &mut gpu.renderer, scale))
                    })
                    .collect();
            }
        }
    }
    let feedback = surface.feedback.clone();
    surface.stats.report(&surface.head.name, refresh_period(&output));
    let next = match result {
        Ok(frame) if !frame.is_empty => match surface.drm.queue_frame(()) {
            Ok(()) => {
                surface.stats.sent_at = Some(std::time::Instant::now());
                Redraw::Waiting { again: false }
            }
            Err(err) => {
                warn!("could not show the frame: {err}");
                Redraw::Idle
            }
        },
        Ok(_) => {
            // Nothing changed on screen. Wait about one refresh before drawing
            // again, so an app that redraws without changing anything doesn't
            // spin the CPU.
            let delay = refresh_period(&output);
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
        if let Some(fb) = &feedback {
            send_feedback(state, &output, &states, fb);
        }
    }
    state.send_frames(&output);
    // Windows in motion: draw again next frame.
    if crate::anim::tick(state) {
        state.queue_redraw(&output);
    }
}

/// Tell each window on `output` which buffer formats to use: the screen's own
/// for one the screen showed (or could show) as it is, else the GPU's.
fn send_feedback(state: &Brasa, output: &Output, states: &smithay::backend::renderer::element::RenderElementStates, fb: &ScanoutFeedback) {
    use smithay::backend::renderer::element::utils::select_dmabuf_feedback;
    use smithay::desktop::utils::surface_primary_scanout_output;
    for window in state.space.elements() {
        window.send_dmabuf_feedback(output, surface_primary_scanout_output, |surface, _| {
            select_dmabuf_feedback(surface, states, &fb.render, &fb.scanout)
        });
    }
}

/// Variable refresh rate while a full-screen window (a game, a video) is on
/// top: the screen waits for each of its frames instead of a fixed beat, so
/// there's no stutter when the frame rate dips. Off on the desktop, where a
/// steady beat is smoother for the pointer and animations. `BRASA_VRR=off`
/// turns it off altogether. Only screens that can switch it without going
/// blank (no modeset) get it.
fn vrr_wanted(space: &smithay::desktop::Space<smithay::desktop::Window>, output: &Output) -> bool {
    if std::env::var("BRASA_VRR").is_ok_and(|v| v == "off") {
        return false;
    }
    crate::shell::top_window(space, Some(output)).is_some_and(crate::shell::is_fullscreen)
}

fn set_vrr(surface: &mut OutputSurface, want: bool) {
    let connector = surface.head.connector;
    let name = surface.head.name.clone();
    surface.drm.with_compositor(|c| {
        if c.vrr_enabled() == want {
            return;
        }
        let can = matches!(c.vrr_supported(connector), Ok(smithay::backend::drm::VrrSupport::Supported));
        if want && !can {
            return;
        }
        match c.use_vrr(want) {
            Ok(()) => info!(output = name, on = want, "variable refresh rate"),
            Err(err) => warn!(output = name, "could not switch variable refresh rate: {err}"),
        }
    });
}

impl UdevData {
    /// Night light: write each screen's gamma table for `kelvin` where it
    /// shows something else. Screens without one (some virtual GPUs) stay as
    /// they are.
    pub fn set_temperature(&mut self, kelvin: u32) {
        if !self.session.is_active() {
            return;
        }
        let Some(gpu) = &mut self.gpu else { return };
        for (crtc, s) in gpu.outputs.iter_mut() {
            if s.kelvin == kelvin {
                continue;
            }
            s.kelvin = kelvin;
            let device = gpu.manager.device();
            let size = match device.get_crtc(*crtc) {
                Ok(info) => info.gamma_length() as usize,
                Err(_) => continue,
            };
            if size < 2 {
                continue;
            }
            let [r, g, b] = crate::night::ramps(kelvin, size);
            match device.set_gamma(*crtc, &r, &g, &b) {
                Ok(()) => info!(output = s.head.name, kelvin, "night light"),
                Err(err) => warn!(output = s.head.name, "could not set the colour table: {err}"),
            }
        }
    }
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
