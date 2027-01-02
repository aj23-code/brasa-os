//! The compositor's state and the Wayland protocols it speaks.

use std::{ffi::OsString, sync::Arc, time::Duration};

use smithay::{
    backend::renderer::utils::on_commit_buffer_handler,
    delegate_compositor, delegate_cursor_shape, delegate_data_control, delegate_data_device, delegate_dmabuf, delegate_fractional_scale,
    delegate_layer_shell, delegate_output, delegate_pointer_constraints, delegate_pointer_gestures,
    delegate_presentation, delegate_primary_selection, delegate_relative_pointer, delegate_seat, delegate_shm,
    delegate_single_pixel_buffer, delegate_viewporter, delegate_xdg_activation, delegate_xdg_decoration,
    delegate_xdg_shell,
    desktop::{
        find_popup_root_surface, get_popup_toplevel_coords, layer_map_for_output,
        utils::{surface_primary_scanout_output, with_surfaces_surface_tree},
        LayerSurface, PopupKeyboardGrab, PopupKind, PopupManager, PopupPointerGrab, PopupUngrabStrategy, Space,
        Window, WindowSurfaceType,
    },
    input::{
        keyboard::XkbConfig,
        pointer::{CursorImageStatus, CursorImageSurfaceData, Focus, PointerHandle},
        Seat, SeatHandler, SeatState,
    },
    output::Output,
    reexports::{
        calloop::{generic::Generic, Interest, LoopHandle, LoopSignal, Mode as CalloopMode, PostAction},
        wayland_protocols::xdg::{decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode, shell::server::xdg_toplevel},
        wayland_server::{
            backend::{ClientData, ClientId, DisconnectReason},
            protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_seat::WlSeat, wl_surface::WlSurface},
            Client, Display, DisplayHandle, Resource,
        },
    },
    utils::{Clock, Logical, Monotonic, Point, Rectangle, Serial, SERIAL_COUNTER},
    wayland::{
        buffer::BufferHandler,
        compositor::{add_blocker, add_pre_commit_hook, get_parent, is_sync_subsurface, with_states, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState, SurfaceAttributes},
        dmabuf::get_dmabuf,
        cursor_shape::CursorShapeManagerState,
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        fractional_scale::{with_fractional_scale, FractionalScaleHandler, FractionalScaleManagerState},
        output::{OutputHandler, OutputManagerState},
        pointer_constraints::{with_pointer_constraint, PointerConstraintsHandler, PointerConstraintsState},
        pointer_gestures::PointerGesturesState,
        presentation::PresentationState,
        relative_pointer::RelativePointerManagerState,
        selection::{
            data_device::{set_data_device_focus, ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler},
            primary_selection::{set_primary_focus, PrimarySelectionHandler, PrimarySelectionState},
            wlr_data_control::{DataControlHandler, DataControlState},
            SelectionHandler,
        },
        shell::{
            wlr_layer::{Layer, LayerSurface as WlrLayerSurface, LayerSurfaceData, WlrLayerShellHandler, WlrLayerShellState},
            xdg::{
                decoration::{XdgDecorationHandler, XdgDecorationState},
                PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
            },
        },
        shm::{ShmHandler, ShmState},
        single_pixel_buffer::SinglePixelBufferState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
        xdg_activation::{XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData},
    },
};
use tracing::{info, warn};

use crate::{
    backend::Backend,
    config::{Config, ShellMode},
    grabs::{MoveSurfaceGrab, ResizeEdge, ResizeSurfaceGrab},
    shell::WindowData,
    theme::Theme,
};

// Protocol states are kept alive here for their globals even where nothing reads them.
#[allow(dead_code)]
pub struct Brasa {
    pub display_handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, Brasa>,
    pub loop_signal: LoopSignal,
    pub clock: Clock<Monotonic>,
    pub socket_name: OsString,
    pub config: Config,
    pub theme: Theme,
    pub backend: Backend,

    pub space: Space<Window>,
    pub popups: PopupManager,
    /// Toplevels that have not drawn their first frame yet. They are placed (and
    /// shown) once their size is known, so they open centred instead of jumping.
    pub unmapped: Vec<Window>,
    /// The main display's connector, as last worked out (shell::keep_panels_on_main).
    pub main_display: Option<String>,
    /// Minimised windows: out of the space (not drawn, no input) until restored.
    pub minimized: Vec<Window>,
    pub foreign_toplevels: crate::foreign_toplevel::ForeignToplevelState,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub xdg_decoration_state: XdgDecorationState,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub dmabuf_global: Option<DmabufGlobal>,
    /// Explicit sync (linux-drm-syncobj): apps say when a buffer is drawn
    /// and learn when Brasa is done with it. NVIDIA's driver relies on it;
    /// Mesa and Xwayland use it when offered. None until a GPU that
    /// supports it is set up.
    pub syncobj_state: Option<smithay::wayland::drm_syncobj::DrmSyncobjState>,
    pub output_manager_state: OutputManagerState,
    pub seat_state: SeatState<Brasa>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    /// Clipboard managers (wlr-data-control): the clipboard history
    /// (cliphist) watches what is copied and can put an old entry back.
    pub data_control_state: DataControlState,
    pub presentation_state: PresentationState,
    pub viewporter_state: ViewporterState,
    pub fractional_scale_state: FractionalScaleManagerState,
    pub xdg_activation_state: XdgActivationState,
    pub single_pixel_buffer_state: SinglePixelBufferState,
    pub cursor_shape_state: CursorShapeManagerState,
    pub pointer_constraints_state: PointerConstraintsState,
    pub relative_pointer_state: RelativePointerManagerState,
    pub pointer_gestures_state: PointerGesturesState,
    pub session_lock_state: smithay::wayland::session_lock::SessionLockManagerState,
    /// The session lock: while locked only the lock screen is drawn and gets input.
    pub lock: crate::lock::LockState,
    pub idle_inhibit_state: smithay::wayland::idle_inhibit::IdleInhibitManagerState,
    /// When the person last did anything, for locking after idle.
    pub idle: crate::idle::IdleState,
    /// Brasa's settings file, and a watch on it.
    pub settings: brasa_config::Settings,
    pub settings_watch: brasa_config::Watch,
    /// Holds logind's power-button and lid inhibitor (desktop mode).
    pub power_keys: Option<std::process::Child>,
    /// Display settings for tools (wlr-output-management).
    pub output_management: crate::output_management::OutputManagementState,
    /// Screen capture for screenshots and screen sharing (wlr-screencopy).
    pub screencopy: crate::screencopy::ScreencopyState,
    pub image_capture: crate::image_capture::ImageCaptureState,
    /// The dock's live window pictures (Brasa's window-preview protocol).
    pub window_preview: crate::window_preview::WindowPreviewState,
    /// Where a window being dragged would snap to (drawn under it), if anywhere.
    pub snap_preview: Option<(Rectangle<i32, Logical>, Window)>,
    /// Alt+Tab, while it is held.
    pub switcher: Option<crate::switcher::Switcher>,

    pub seat: Seat<Brasa>,
    pub pointer: PointerHandle<Brasa>,
    pub cursor_status: CursorImageStatus,
    pub dnd_icon: Option<WlSurface>,
    /// Layer surface holding keyboard focus because it asked for it (a launcher,
    /// a menu), so clicks on windows don't steal it back while it is open.
    pub layer_focus: Option<WlSurface>,
    pub input: crate::input::InputState,

    // Drawing.
    pub painter: crate::decor::Painter,
    pub cursors: crate::cursor::Cursors,
    pub wallpaper: crate::render::Wallpaper,
    /// Blur textures behind glass panels, per output.
    pub blur_cache: std::collections::HashMap<String, crate::blur::OutputBlur>,
    /// Closed windows fading out (pictures of their last frame).
    pub closing: Vec<crate::anim::Closing>,
}

impl Brasa {
    pub fn new(display: Display<Brasa>, loop_handle: LoopHandle<'static, Brasa>, loop_signal: LoopSignal, config: Config, backend: Backend) -> Self {
        let dh = display.handle();
        let clock = Clock::new();

        let socket = ListeningSocketSource::new_auto().expect("no free Wayland socket name");
        let socket_name = socket.socket_name().to_os_string();
        loop_handle
            .insert_source(socket, |stream, _, state| {
                if let Err(err) = state.display_handle.insert_client(stream, Arc::new(ClientState::default())) {
                    warn!("could not add a client: {err}");
                }
            })
            .expect("could not listen on the Wayland socket");
        loop_handle
            .insert_source(Generic::new(display, Interest::READ, CalloopMode::Level), |_, display, state| {
                // Safety: the display is never dropped while the loop runs.
                unsafe {
                    display.get_mut().dispatch_clients(state).unwrap();
                }
                Ok(PostAction::Continue)
            })
            .expect("could not watch the Wayland display");
        info!(socket = ?socket_name, "listening");

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        let xdg_decoration_state = XdgDecorationState::new::<Self>(&dh);
        let layer_shell_state = WlrLayerShellState::new::<Self>(&dh);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        let output_manager_state = OutputManagerState::new_with_xdg_output::<Self>(&dh);
        let mut seat_state = SeatState::new();
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        // Any app may use it, as with screen capture (no sandbox filter yet).
        let data_control_state = DataControlState::new::<Self, _>(&dh, Some(&primary_selection_state), |_| true);
        let presentation_state = PresentationState::new::<Self>(&dh, clock.id() as u32);
        let viewporter_state = ViewporterState::new::<Self>(&dh);
        let fractional_scale_state = FractionalScaleManagerState::new::<Self>(&dh);
        let xdg_activation_state = XdgActivationState::new::<Self>(&dh);
        let single_pixel_buffer_state = SinglePixelBufferState::new::<Self>(&dh);
        let cursor_shape_state = CursorShapeManagerState::new::<Self>(&dh);
        let pointer_constraints_state = PointerConstraintsState::new::<Self>(&dh);
        let relative_pointer_state = RelativePointerManagerState::new::<Self>(&dh);
        let pointer_gestures_state = PointerGesturesState::new::<Self>(&dh);
        // Any client may lock the session (and only it can unlock again).
        let session_lock_state = smithay::wayland::session_lock::SessionLockManagerState::new::<Self, _>(&dh, |_| true);
        let idle_inhibit_state = smithay::wayland::idle_inhibit::IdleInhibitManagerState::new::<Self>(&dh);
        let (settings, settings_watch) = crate::settings::load();
        let output_management = crate::output_management::OutputManagementState::new(&dh);
        let screencopy = crate::screencopy::ScreencopyState::new(&dh);
        let image_capture = crate::image_capture::ImageCaptureState::new(&dh);
        let window_preview = crate::window_preview::WindowPreviewState::new(&dh);

        let mut seat = seat_state.new_wl_seat(&dh, backend.seat_name());
        // The layouts chosen in Settings, else the session's.
        let (layout, variant, options) = crate::settings::keyboard_layout(&settings.input, &config);
        let xkb = XkbConfig { layout: &layout, variant: &variant, options, ..Default::default() };
        let pointer = seat.add_pointer();
        if let Err(err) = seat.add_keyboard(xkb, settings.input.repeat_delay as i32, settings.input.repeat_rate as i32) {
            warn!("keyboard layout {:?} failed ({err:?}), using the default", config.keyboard_layout);
            seat.add_keyboard(XkbConfig::default(), 400, 30).expect("no keyboard");
        }

        let foreign_toplevels = crate::foreign_toplevel::ForeignToplevelState::new(&dh);
        let power_keys = if config.mode == ShellMode::Desktop { crate::power::take_over() } else { None };
        // The look chosen in Settings, else the session's default.
        let look = kindling::appearance::resolve(&settings.appearance);
        kindling::set_accent(look.accent);
        let theme = Theme::new(look.mode);
        let wallpaper = crate::render::Wallpaper::new(settings.appearance.wallpaper_path().or_else(|| config.wallpaper.clone()), look.mode == kindling::Mode::Dark);
        Brasa {
            display_handle: dh,
            loop_handle,
            loop_signal,
            clock,
            socket_name,
            theme,
            config,
            backend,
            space: Space::default(),
            popups: PopupManager::default(),
            unmapped: Vec::new(),
            main_display: None,
            minimized: Vec::new(),
            foreign_toplevels,
            compositor_state,
            xdg_shell_state,
            xdg_decoration_state,
            layer_shell_state,
            shm_state,
            dmabuf_state: DmabufState::new(),
            dmabuf_global: None,
            syncobj_state: None,
            output_manager_state,
            seat_state,
            data_device_state,
            primary_selection_state,
            data_control_state,
            presentation_state,
            viewporter_state,
            fractional_scale_state,
            xdg_activation_state,
            single_pixel_buffer_state,
            cursor_shape_state,
            pointer_constraints_state,
            relative_pointer_state,
            pointer_gestures_state,
            session_lock_state,
            lock: Default::default(),
            idle_inhibit_state,
            idle: Default::default(),
            settings,
            settings_watch,
            power_keys,
            output_management,
            screencopy,
            image_capture,
            window_preview,
            snap_preview: None,
            switcher: None,
            seat,
            pointer,
            cursor_status: CursorImageStatus::default_named(),
            dnd_icon: None,
            layer_focus: None,
            input: Default::default(),
            painter: crate::decor::Painter::new(),
            cursors: crate::cursor::Cursors::load(),
            wallpaper,
            blur_cache: Default::default(),
            closing: Vec::new(),
        }
    }

    pub fn window_for_surface(&self, surface: &WlSurface) -> Option<Window> {
        self.space
            .elements()
            .chain(self.unmapped.iter())
            .chain(self.minimized.iter())
            .find(|w| w.toplevel().map(|t| t.wl_surface() == surface).unwrap_or(false))
            .cloned()
    }

    pub fn output_for_layer(&self, surface: &WlSurface) -> Option<Output> {
        self.space
            .outputs()
            .find(|o| layer_map_for_output(o).layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).is_some())
            .cloned()
    }

    /// Record which output each visible surface was drawn on, from a frame's
    /// render states. Frame callbacks go out promptly only to surfaces whose
    /// primary output is known (others get one a second).
    pub fn update_primary_outputs(&self, output: &Output, states: &smithay::backend::renderer::element::RenderElementStates) {
        use smithay::backend::renderer::element::default_primary_scanout_output_compare as compare;
        use smithay::desktop::utils::update_surface_primary_scanout_output as update;
        for window in self.space.elements() {
            window.with_surfaces(|surface, data| { update(surface, output, data, states, compare); });
        }
        let map = layer_map_for_output(output);
        for layer in map.layers() {
            layer.with_surfaces(|surface, data| { update(surface, output, data, states, compare); });
        }
        drop(map);
        if let CursorImageStatus::Surface(surface) = &self.cursor_status {
            with_surfaces_surface_tree(surface, |s, data| { update(s, output, data, states, compare); });
        }
        if let Some(icon) = &self.dnd_icon {
            with_surfaces_surface_tree(icon, |s, data| { update(s, output, data, states, compare); });
        }
    }

    /// Send frame callbacks to everything shown on an output, after it was drawn.
    pub fn send_frames(&self, output: &Output) {
        let time = self.clock.now();
        let throttle = Some(Duration::from_secs(1));
        for window in self.space.elements() {
            let on = self.space.outputs_for_element(window).contains(output);
            if crate::backend::udev::debug_frames() {
                let primary = window.toplevel().and_then(|t| {
                    with_states(t.wl_surface(), |states| smithay::desktop::utils::surface_primary_scanout_output(t.wl_surface(), states))
                });
                tracing::info!(on_output = on, primary = ?primary.map(|o| o.name()), "frame callbacks for a window");
            }
            if on {
                window.send_frame(output, time, throttle, surface_primary_scanout_output);
            }
        }
        // Windows not yet shown still need callbacks, or they never draw a frame.
        for window in &self.unmapped {
            window.send_frame(output, time, throttle, |_, _| Some(output.clone()));
        }
        // Minimised windows get one a second (the throttle): Chromium-based
        // apps (Claude, Steam) stall waiting for one and froze while minimised.
        for window in &self.minimized {
            window.send_frame(output, time, throttle, |_, _| None);
        }
        // A panel is on exactly one output: this one. (Its recorded primary
        // output went stale when it moved to the main display, and it then got
        // callbacks only once a second: the dock lagged.)
        let map = layer_map_for_output(output);
        for layer in map.layers() {
            layer.send_frame(output, time, throttle, |_, _| Some(output.clone()));
        }
        drop(map);
        if let CursorImageStatus::Surface(surface) = &self.cursor_status {
            with_surfaces_surface_tree(surface, |_, states| {
                with_fractional_scale(states, |f| f.set_preferred_scale(output.current_scale().fractional_scale()));
            });
            smithay::desktop::utils::send_frames_surface_tree(surface, output, time, throttle, |_, _| Some(output.clone()));
        }
        if let Some(icon) = &self.dnd_icon {
            smithay::desktop::utils::send_frames_surface_tree(icon, output, time, throttle, |_, _| Some(output.clone()));
        }
        // The lock screen on this output, or it never draws again.
        if let Some(surface) = self.lock.surface_for(output) {
            smithay::desktop::utils::send_frames_surface_tree(surface, output, time, throttle, |_, _| Some(output.clone()));
        }
    }

    /// Ask the backend to draw every output again.
    pub fn queue_redraw_all(&mut self) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in outputs {
            self.queue_redraw(&output);
        }
    }

    pub fn queue_redraw(&mut self, output: &Output) {
        crate::backend::queue_redraw(self, output);
    }

    fn unconstrain_popup(&self, popup: &PopupSurface) {
        let kind = PopupKind::Xdg(popup.clone());
        let Ok(root) = find_popup_root_surface(&kind) else { return };
        // The area a popup must stay inside, relative to its parent's geometry.
        let (parent_loc, output_geo) = if let Some(window) = self.window_for_surface(&root) {
            let Some(geo) = self.space.element_geometry(&window) else { return };
            let output = self.space.outputs_for_element(&window).into_iter().next().or_else(|| self.space.outputs().next().cloned());
            let Some(output) = output else { return };
            (geo.loc, self.space.output_geometry(&output).unwrap_or_default())
        } else if let Some(output) = self.output_for_layer(&root) {
            let map = layer_map_for_output(&output);
            let Some(layer) = map.layer_for_surface(&root, WindowSurfaceType::TOPLEVEL) else { return };
            let Some(layer_geo) = map.layer_geometry(layer) else { return };
            let output_geo = self.space.output_geometry(&output).unwrap_or_default();
            (layer_geo.loc + output_geo.loc, output_geo)
        } else {
            return;
        };
        let mut target = output_geo;
        target.loc -= get_popup_toplevel_coords(&kind);
        target.loc -= parent_loc;
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }
}

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}

// ---- Surfaces ----

impl CompositorHandler for Brasa {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        // Hold back a commit whose GPU buffer is still being drawn, until the
        // buffer is ready; otherwise half-drawn frames reach the screen. With
        // explicit sync the app names the point that says "drawn" (its
        // acquire point); otherwise the buffer's own fence says so.
        add_pre_commit_hook::<Self, _>(surface, |state, _dh, surface| {
            let (dmabuf, acquire) = with_states(surface, |data| {
                let acquire = data.cached_state.get::<smithay::wayland::drm_syncobj::DrmSyncobjCachedState>().pending().acquire_point.clone();
                let dmabuf = data.cached_state.get::<SurfaceAttributes>().pending().buffer.as_ref().and_then(|b| match b {
                    BufferAssignment::NewBuffer(buffer) => get_dmabuf(buffer).cloned().ok(),
                    _ => None,
                });
                (dmabuf, acquire)
            });
            let Some(dmabuf) = dmabuf else { return };
            let Some(client) = surface.client() else { return };
            if let Some(Ok((blocker, source))) = acquire.map(|a| a.generate_blocker()) {
                let client = client.clone();
                let added = state.loop_handle.insert_source(source, move |_, _, state| {
                    let dh = state.display_handle.clone();
                    state.client_compositor_state(&client).blocker_cleared(state, &dh);
                    Ok(())
                });
                if added.is_ok() {
                    add_blocker(surface, blocker);
                    return;
                }
            }
            let Ok((blocker, source)) = dmabuf.generate_blocker(Interest::READ) else { return };
            let added = state.loop_handle.insert_source(source, move |_, _, state| {
                let dh = state.display_handle.clone();
                state.client_compositor_state(&client).blocker_cleared(state, &dh);
                Ok(())
            });
            if added.is_ok() {
                add_blocker(surface, blocker);
            }
        });
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        self.backend.early_import(surface);

        if !is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self.window_for_surface(&root) {
                window.on_commit();
                crate::image_capture::window_changed(self, &window);
            }
        }

        self.popups.commit(surface);
        crate::shell::handle_commit(self, surface);
        crate::grabs::resize_commit(self, surface);

        if let CursorImageStatus::Surface(cursor) = &self.cursor_status {
            if cursor == surface {
                with_states(surface, |states| {
                    if let Some(mut attrs) = states.data_map.get::<CursorImageSurfaceData>().map(|a| a.lock().unwrap()) {
                        if let Some(delta) = states.cached_state.get::<SurfaceAttributes>().current().buffer_delta.take() {
                            attrs.hotspot -= delta;
                        }
                    }
                });
            }
        }

        self.queue_redraw_all();
    }
}

impl BufferHandler for Brasa {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl ShmHandler for Brasa {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl DmabufHandler for Brasa {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: smithay::backend::allocator::dmabuf::Dmabuf, notifier: ImportNotifier) {
        if self.backend.import_dmabuf(&dmabuf) {
            let _ = notifier.successful::<Brasa>();
        } else {
            notifier.failed();
        }
    }
}

// ---- Windows ----

impl XdgShellHandler for Brasa {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        crate::shell::new_toplevel(self, surface);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        crate::shell::toplevel_destroyed(self, &surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, _positioner: PositionerState) {
        self.unconstrain_popup(&surface);
        if let Err(err) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            warn!("could not track popup: {err}");
        }
    }

    fn reposition_request(&mut self, surface: PopupSurface, positioner: PositionerState, token: u32) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain_popup(&surface);
        surface.send_repositioned(token);
    }

    fn grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Brasa>::from_resource(&seat) else { return };
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else { return };
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else { return };
        if let Some(keyboard) = seat.get_keyboard() {
            if keyboard.is_grabbed() && !(keyboard.has_grab(serial) || keyboard.has_grab(grab.previous_serial().unwrap_or(serial))) {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        if let Some(pointer) = seat.get_pointer() {
            if pointer.is_grabbed() && !(pointer.has_grab(serial) || pointer.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial()))) {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<Brasa>::from_resource(&seat) else { return };
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            self.start_move(&seat, &window, Some(serial));
        }
    }

    fn resize_request(&mut self, surface: ToplevelSurface, seat: WlSeat, serial: Serial, edges: xdg_toplevel::ResizeEdge) {
        let Some(seat) = Seat::<Brasa>::from_resource(&seat) else { return };
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            self.start_resize(&seat, &window, edges.into(), Some(serial));
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            crate::shell::set_maximized(self, &window, true);
        } else {
            surface.send_configure();
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            crate::shell::set_maximized(self, &window, false);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, output: Option<WlOutput>) {
        let output = output.as_ref().and_then(Output::from_resource);
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            crate::shell::set_fullscreen(self, &window, true, output);
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            crate::shell::set_fullscreen(self, &window, false, None);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            crate::shell::minimize(self, &window);
        }
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for_surface(surface.wl_surface()) {
            WindowData::with(&window, |d| d.title_dirty = true);
            self.queue_redraw_all();
        }
    }
}

impl XdgDecorationHandler for Brasa {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        // Brasa draws title bars itself unless the app insists on its own, so
        // every app that lets us gets the same Kindling chrome.
        let mode = if self.config.mode == ShellMode::Kiosk { DecorationMode::ClientSide } else { DecorationMode::ServerSide };
        toplevel.with_pending_state(|state| state.decoration_mode = Some(mode));
        crate::shell::decoration_changed(self, &toplevel);
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, mode: DecorationMode) {
        let mode = match mode {
            DecorationMode::ServerSide if self.config.mode == ShellMode::Desktop => DecorationMode::ServerSide,
            _ => DecorationMode::ClientSide,
        };
        toplevel.with_pending_state(|state| state.decoration_mode = Some(mode));
        crate::shell::decoration_changed(self, &toplevel);
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.new_decoration(toplevel.clone());
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }
}

// ---- Panels (bar, dock, wallpaper, overlays) ----

impl WlrLayerShellHandler for Brasa {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(&mut self, surface: WlrLayerSurface, wl_output: Option<WlOutput>, _layer: Layer, namespace: String) {
        // The menu bar and dock go on the main display; other panels where
        // they ask, else under the pointer.
        let main = if crate::shell::is_main_panel(&namespace) { crate::shell::main_output(self) } else { None };
        let output = wl_output
            .as_ref()
            .and_then(Output::from_resource)
            .or(main)
            .or_else(|| self.active_output())
            .or_else(|| self.space.outputs().next().cloned());
        let Some(output) = output else {
            surface.send_close();
            return;
        };
        let mut map = layer_map_for_output(&output);
        if let Err(err) = map.map_layer(&LayerSurface::new(surface, namespace)) {
            warn!("could not map layer surface: {err}");
        }
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let wl = surface.wl_surface().clone();
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in outputs {
            let mut map = layer_map_for_output(&output);
            let layer = map.layers().find(|l| l.layer_surface() == &surface).cloned();
            if let Some(layer) = layer {
                map.unmap_layer(&layer);
                drop(map);
                crate::shell::layers_changed(self, &output);
            }
        }
        if self.layer_focus.as_ref() == Some(&wl) {
            self.layer_focus = None;
            crate::shell::focus_top_window(self);
        }
    }

    fn new_popup(&mut self, _parent: WlrLayerSurface, popup: PopupSurface) {
        self.unconstrain_popup(&popup);
    }
}

// ---- Input focus, clipboard, cursor ----

impl SeatHandler for Brasa {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<Brasa> {
        &mut self.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor_status = image;
        self.queue_redraw_all();
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let dh = &self.display_handle;
        let client = focused.and_then(|s| dh.get_client(s.id()).ok());
        set_data_device_focus(dh, seat, client.clone());
        set_primary_focus(dh, seat, client);
        crate::shell::update_activation(self, focused.cloned());
    }
}

impl SelectionHandler for Brasa {
    type SelectionUserData = ();
}

impl DataDeviceHandler for Brasa {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for Brasa {
    fn started(&mut self, _source: Option<smithay::reexports::wayland_server::protocol::wl_data_source::WlDataSource>, icon: Option<WlSurface>, _seat: Seat<Self>) {
        self.dnd_icon = icon;
    }

    fn dropped(&mut self, _target: Option<WlSurface>, _validated: bool, _seat: Seat<Self>) {
        self.dnd_icon = None;
    }
}

impl ServerDndGrabHandler for Brasa {}

impl DataControlHandler for Brasa {
    fn data_control_state(&self) -> &DataControlState {
        &self.data_control_state
    }
}

impl PrimarySelectionHandler for Brasa {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}

impl OutputHandler for Brasa {}

impl FractionalScaleHandler for Brasa {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let scale = self
            .active_output()
            .map(|o| o.current_scale().fractional_scale())
            .unwrap_or(1.0);
        with_states(&surface, |states| {
            with_fractional_scale(states, |f| f.set_preferred_scale(scale));
        });
    }
}

impl XdgActivationHandler for Brasa {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn token_created(&mut self, _token: XdgActivationToken, data: XdgActivationTokenData) -> bool {
        // Only hand out tokens to apps that have keyboard focus right now.
        let Some((serial, seat)) = data.serial else { return false };
        let Some(seat) = Seat::<Brasa>::from_resource(&seat) else { return false };
        let Some(keyboard) = seat.get_keyboard() else { return false };
        keyboard.last_enter().map(|s| serial.is_no_older_than(&s)).unwrap_or(false)
    }

    fn request_activation(&mut self, _token: XdgActivationToken, token_data: XdgActivationTokenData, surface: WlSurface) {
        if token_data.timestamp.elapsed() < Duration::from_secs(10) {
            if let Some(window) = self.window_for_surface(&surface) {
                crate::shell::focus_window(self, &window, SERIAL_COUNTER.next_serial());
            }
        }
    }
}

impl smithay::wayland::tablet_manager::TabletSeatHandler for Brasa {
    fn tablet_tool_image(&mut self, _tool: &smithay::backend::input::TabletToolDescriptor, image: CursorImageStatus) {
        self.cursor_status = image;
    }
}

impl PointerConstraintsHandler for Brasa {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        let focused = pointer.current_focus().as_ref() == Some(surface);
        with_pointer_constraint(surface, pointer, |constraint| {
            if let Some(c) = constraint {
                // Logged to follow games' pointer handling (Milo's offset pointer).
                let kind = match &*c {
                    smithay::wayland::pointer_constraints::PointerConstraint::Locked(_) => "lock",
                    smithay::wayland::pointer_constraints::PointerConstraint::Confined(_) => "confine",
                };
                tracing::debug!(kind, focused, pointer = ?pointer.current_location(), "pointer constraint asked for");
                if focused {
                    c.activate();
                }
            }
        });
    }

    fn cursor_position_hint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>, location: Point<f64, Logical>) {
        let active = with_pointer_constraint(surface, pointer, |c| c.is_some_and(|c| c.is_active()));
        let origin = self
            .window_for_surface(surface)
            .and_then(|w| self.space.element_location(&w).map(|l| l - w.geometry().loc))
            .unwrap_or_default();
        tracing::debug!(active, ?location, ?origin, pointer = ?pointer.current_location(), "pointer position hint");
        if active {
            pointer.set_location(origin.to_f64() + location);
        }
    }
}

impl Brasa {
    pub fn start_move(&mut self, seat: &Seat<Brasa>, window: &Window, serial: Option<Serial>) {
        let Some(pointer) = seat.get_pointer() else { return };
        let Some(start_data) = crate::grabs::grab_start(&pointer, window, serial) else { return };
        if crate::shell::is_fullscreen(window) || self.config.mode == ShellMode::Kiosk {
            return;
        }
        // Dragging a maximised window takes it back to its floating size first,
        // under the pointer.
        if crate::shell::is_maximized(window) {
            crate::shell::unmaximize_under_pointer(self, window, pointer.current_location());
        } else if crate::shell::is_tiled(window) {
            crate::shell::unsnap_under_pointer(self, window, pointer.current_location());
        }
        let Some(initial) = self.space.element_location(window) else { return };
        WindowData::with(window, |d| d.auto_placed = None);
        let grab = MoveSurfaceGrab { start_data, window: window.clone(), initial_window_location: initial, snap: None };
        pointer.set_grab(self, grab, serial.unwrap_or_else(|| SERIAL_COUNTER.next_serial()), Focus::Clear);
    }

    pub fn start_resize(&mut self, seat: &Seat<Brasa>, window: &Window, edges: ResizeEdge, serial: Option<Serial>) {
        let Some(pointer) = seat.get_pointer() else { return };
        let Some(start_data) = crate::grabs::grab_start(&pointer, window, serial) else { return };
        if crate::shell::is_fullscreen(window) || crate::shell::is_maximized(window) || self.config.mode == ShellMode::Kiosk {
            return;
        }
        let Some(loc) = self.space.element_location(window) else { return };
        WindowData::with(window, |d| d.auto_placed = None);
        let size = window.geometry().size;
        let toplevel = window.toplevel().unwrap();
        toplevel.with_pending_state(|state| state.states.set(xdg_toplevel::State::Resizing));
        toplevel.send_pending_configure();
        let grab = ResizeSurfaceGrab::start(start_data, window.clone(), edges, Rectangle::new(loc, size));
        pointer.set_grab(self, grab, serial.unwrap_or_else(|| SERIAL_COUNTER.next_serial()), Focus::Clear);
    }

    /// The output under the pointer.
    pub fn active_output(&self) -> Option<Output> {
        let pos = self.pointer.current_location();
        self.space
            .outputs()
            .find(|o| self.space.output_geometry(o).map(|g| g.to_f64().contains(pos)).unwrap_or(false))
            .cloned()
    }

    /// True once a layer surface has had its first configure, used to send it.
    pub fn layer_needs_configure(surface: &WlSurface) -> bool {
        with_states(surface, |states| {
            states
                .data_map
                .get::<LayerSurfaceData>()
                .map(|d| !d.lock().unwrap().initial_configure_sent)
                .unwrap_or(false)
        })
    }

    pub fn toplevel_needs_configure(surface: &WlSurface) -> bool {
        with_states(surface, |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .map(|d| !d.lock().unwrap().initial_configure_sent)
                .unwrap_or(false)
        })
    }
}

delegate_compositor!(Brasa);
delegate_shm!(Brasa);
delegate_dmabuf!(Brasa);

impl smithay::wayland::drm_syncobj::DrmSyncobjHandler for Brasa {
    fn drm_syncobj_state(&mut self) -> Option<&mut smithay::wayland::drm_syncobj::DrmSyncobjState> {
        self.syncobj_state.as_mut()
    }
}
smithay::delegate_drm_syncobj!(Brasa);
delegate_xdg_shell!(Brasa);
delegate_xdg_decoration!(Brasa);
delegate_layer_shell!(Brasa);
delegate_seat!(Brasa);
delegate_data_device!(Brasa);
delegate_primary_selection!(Brasa);
delegate_data_control!(Brasa);
delegate_output!(Brasa);
delegate_presentation!(Brasa);
delegate_viewporter!(Brasa);
delegate_fractional_scale!(Brasa);
delegate_xdg_activation!(Brasa);
delegate_single_pixel_buffer!(Brasa);
delegate_cursor_shape!(Brasa);
delegate_pointer_constraints!(Brasa);
delegate_relative_pointer!(Brasa);
delegate_pointer_gestures!(Brasa);
