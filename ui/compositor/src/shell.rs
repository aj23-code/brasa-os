//! Window management: where windows open, focus, maximise and full screen, and
//! the two shell modes.
//!
//! Desktop mode: floating windows open centred in the area the panels leave free
//! (cascading if one is already there), with Kindling title bars when the app lets
//! the compositor draw them. Kiosk mode: every window fills its screen, newest on
//! top, no title bars; closing one shows the one below.

use std::cell::RefCell;

use smithay::{
    desktop::{layer_map_for_output, PopupKind, Window, WindowSurfaceType},
    output::Output,
    reexports::{
        wayland_server::Resource,
        wayland_protocols::xdg::{decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as DecorationMode, shell::server::xdg_toplevel},
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{Logical, Point, Rectangle, Serial, Size, SERIAL_COUNTER},
    wayland::{
        compositor::with_states,
        seat::WaylandFocus,
        shell::{
            wlr_layer::{KeyboardInteractivity, Layer},
            xdg::ToplevelSurface,
        },
    },
};

use crate::{
    config::ShellMode,
    decor::{Button, TitleBar},
    state::Brasa,
    theme::TITLEBAR_HEIGHT,
};

/// Per-window state the compositor keeps.
#[derive(Default)]
pub struct WindowData {
    /// The compositor draws this window's title bar.
    pub ssd: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Where the window was before it was maximised or made full screen.
    pub restore: Option<Rectangle<i32, Logical>>,
    pub title_dirty: bool,
    /// Title bar button under the pointer, and the one held down.
    pub hover: Option<Button>,
    pub pressed: Option<Button>,
    pub titlebar: Option<TitleBar>,
    /// Set while the window sits where the compositor put it (the size it was
    /// placed at): if the app then changes size, it is centred again. Cleared
    /// once the user moves or resizes it.
    pub auto_placed: Option<Size<i32, Logical>>,
    /// Snapped to half its screen (dragged against a side), with `restore`
    /// holding where it was before.
    pub tiled: bool,
    /// Minimised, and where it was when it was.
    pub minimized: bool,
    pub minimized_at: Option<Point<i32, Logical>>,
    /// Motion under way (opening, minimising, resizing; `anim.rs`).
    pub anim: Option<crate::anim::WindowAnim>,
    /// The window's shadow, kept so the damage tracker sees the same element.
    pub shadow: Option<(crate::render::ShadowKey, smithay::backend::renderer::gles::element::PixelShaderElement)>,
    /// When a window not yet shown committed its first picture: it is shown
    /// on its next one (see `FIRST_FRAME_WAIT`).
    pub first_buffer: Option<std::time::Instant>,
    /// An X11 app's notification popup (`X11_NOTIFICATION`): shown in the
    /// main display's corner, on top, never focused, not in the dock or Alt+Tab.
    pub notification: bool,
}

/// The app id xwayland-satellite gives an X11 app's notification popup (Steam's
/// toasts, or any window of type _NET_WM_WINDOW_TYPE_NOTIFICATION), made a
/// window of its own instead of a popup of the app's main window, where it
/// was hidden whenever that window was minimised or in the tray
/// (`pkgs/xwayland-satellite-games.patch`).
pub const X11_NOTIFICATION: &str = "brasa-x11-notification";

/// Gap between a notification popup and the edges of the free area.
const NOTIFICATION_MARGIN: i32 = 12;

pub fn is_notification(window: &Window) -> bool {
    WindowData::with(window, |d| d.notification)
}

/// In the bottom-right corner of the main display's free area (above the
/// dock and clear of the bar), whatever the resolution, on top.
fn place_notification(state: &mut Brasa, window: &Window) {
    let Some(output) = new_window_output(state) else { return };
    let area = usable_area(state, &output);
    let size = window.geometry().size;
    let x = (area.loc.x + area.size.w - size.w - NOTIFICATION_MARGIN).max(area.loc.x);
    let y = (area.loc.y + area.size.h - size.h - NOTIFICATION_MARGIN).max(area.loc.y);
    state.space.map_element(window.clone(), (x, y), false);
    state.space.raise_element(window, false);
    state.queue_redraw_all();
}

/// Keep notification popups above the windows (after another was raised).
fn raise_notifications(state: &mut Brasa) {
    let notes: Vec<Window> = state.space.elements().filter(|w| is_notification(w)).cloned().collect();
    for n in notes {
        state.space.raise_element(&n, false);
    }
}

/// The top window that isn't a notification popup, on `output` if given.
pub fn top_window<'a>(space: &'a smithay::desktop::Space<Window>, output: Option<&'a Output>) -> Option<&'a Window> {
    match output {
        Some(o) => space.elements_for_output(o).filter(|w| !is_notification(w)).last(),
        None => space.elements().filter(|w| !is_notification(w)).last(),
    }
}

/// How long a new window may wait for its second picture before it is shown
/// anyway. Chromium-based apps (Steam, Discord, Claude) commit a black first
/// frame, which flashed whenever one opened or came back from the tray; apps
/// that draw only once are shown after this.
const FIRST_FRAME_WAIT: std::time::Duration = std::time::Duration::from_millis(150);

impl WindowData {
    pub fn with<T>(window: &Window, f: impl FnOnce(&mut WindowData) -> T) -> T {
        let data = window.user_data();
        data.insert_if_missing(|| RefCell::new(WindowData::default()));
        f(&mut data.get::<RefCell<WindowData>>().unwrap().borrow_mut())
    }
}

pub fn is_maximized(window: &Window) -> bool {
    WindowData::with(window, |d| d.maximized)
}

pub fn is_fullscreen(window: &Window) -> bool {
    WindowData::with(window, |d| d.fullscreen)
}

/// Full screen, or a window without a title bar covering a whole screen (a
/// game in "windowed full screen", borderless): either is drawn over the
/// bar and dock while it is in front, and the dock is told it is full screen.
pub fn covers_screen(space: &smithay::desktop::Space<Window>, window: &Window) -> bool {
    if is_fullscreen(window) {
        return true;
    }
    // Maximised on a screen without the bar (nothing to leave room for), a
    // window also covers it, but is no game: it keeps the panels in front.
    if WindowData::with(window, |d| d.ssd || d.minimized || d.maximized || d.tiled) {
        return false;
    }
    let Some(geo) = space.element_geometry(window) else { return false };
    space.outputs().any(|o| space.output_geometry(o).is_some_and(|g| geo.contains_rect(g)))
}

pub fn has_titlebar(window: &Window) -> bool {
    WindowData::with(window, |d| d.ssd && !d.fullscreen)
}

/// Height the compositor draws above the window's own geometry.
pub fn top_decoration_height(window: &Window) -> i32 {
    if has_titlebar(window) { TITLEBAR_HEIGHT } else { 0 }
}

/// The part of an output that panels (bar, dock) leave free, in global coordinates.
pub fn usable_area(state: &Brasa, output: &Output) -> Rectangle<i32, Logical> {
    let output_geo = state.space.output_geometry(output).unwrap_or_default();
    let mut zone = layer_map_for_output(output).non_exclusive_zone();
    zone.loc += output_geo.loc;
    if zone.size.w <= 0 || zone.size.h <= 0 {
        output_geo
    } else {
        zone
    }
}

pub fn usable_area_at(state: &Brasa, point: Point<f64, Logical>) -> Option<Rectangle<i32, Logical>> {
    let output = state
        .space
        .outputs()
        .find(|o| state.space.output_geometry(o).map(|g| g.to_f64().contains(point)).unwrap_or(false))?
        .clone();
    Some(usable_area(state, &output))
}

fn output_for_window(state: &Brasa, window: &Window) -> Option<Output> {
    state
        .space
        .outputs_for_element(window)
        .into_iter()
        .next()
        .or_else(|| state.active_output())
        .or_else(|| state.space.outputs().next().cloned())
}

pub fn new_toplevel(state: &mut Brasa, surface: ToplevelSurface) {
    let window = Window::new_wayland_window(surface.clone());
    WindowData::with(&window, |_| {});
    if state.config.mode == ShellMode::Kiosk {
        if let Some(output) = state.active_output().or_else(|| state.space.outputs().next().cloned()) {
            let geo = state.space.output_geometry(&output).unwrap_or_default();
            surface.with_pending_state(|s| {
                s.states.set(xdg_toplevel::State::Fullscreen);
                s.size = Some(geo.size);
                s.fullscreen_output = output.client_outputs(&surface.wl_surface().client().unwrap()).next();
            });
            WindowData::with(&window, |d| d.fullscreen = true);
        }
    } else if let Some(output) = new_window_output(state) {
        // The largest size it should open at: the free area below a title bar.
        // Apps that remember a bigger size (Firefox) keep to it.
        let area = usable_area(state, &output);
        surface.with_pending_state(|s| {
            s.states.unset(xdg_toplevel::State::Fullscreen);
            s.bounds = Some(Size::from((area.size.w, (area.size.h - TITLEBAR_HEIGHT).max(1))));
        });
    }
    tracing::debug!(kiosk = state.config.mode == ShellMode::Kiosk, "new window");
    state.unmapped.push(window);
}

pub fn toplevel_destroyed(state: &mut Brasa, surface: &ToplevelSurface) {
    state.unmapped.retain(|w| w.toplevel().map(|t| t != surface).unwrap_or(true));
    state.minimized.retain(|w| w.toplevel().map(|t| t != surface).unwrap_or(true));
    let window = state.space.elements().find(|w| w.toplevel() == Some(surface)).cloned();
    if let Some(window) = window {
        start_closing(state, &window);
        state.space.unmap_elem(&window);
    }
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    if focused.is_none() || focused.as_ref() == Some(surface.wl_surface()) {
        focus_top_window(state);
    }
    state.queue_redraw_all();
}

/// Take a picture of a window that is closing, to fade out (not in kiosk
/// mode, nor full screen: games and the installer just go).
fn start_closing(state: &mut Brasa, window: &Window) {
    if state.config.mode == ShellMode::Kiosk || is_fullscreen(window) {
        return;
    }
    let Some(loc) = state.space.element_location(window) else { return };
    let frame = crate::render::frame_rect(window, loc);
    let scale = output_for_window(state, window).map(|o| o.current_scale().integer_scale()).unwrap_or(1);
    let Brasa { backend, theme, closing, .. } = state;
    let Some(renderer) = backend.renderer() else { return };
    if let Some(texture) = crate::render::snapshot(renderer, theme, window, frame, scale) {
        closing.push(crate::anim::Closing { texture, frame: frame.to_f64(), scale, started: std::time::Instant::now(), id: smithay::backend::renderer::element::Id::new() });
    }
}

/// Start a window's motion and keep the screens drawing until it ends.
fn animate(state: &mut Brasa, window: &Window, kind: crate::anim::Kind) {
    if state.config.mode == ShellMode::Kiosk {
        return;
    }
    WindowData::with(window, |d| d.anim = Some(crate::anim::WindowAnim::new(kind)));
    state.queue_redraw_all();
}

/// Where a window minimises to: a square the size of a dock icon in the
/// middle of the dock (the compositor doesn't know where each icon is), or
/// the bottom middle of the screen when there is no dock.
fn dock_target(state: &Brasa, window: &Window) -> Rectangle<f64, Logical> {
    const ICON: f64 = 48.0;
    let output = output_for_window(state, window);
    let dock = output.as_ref().and_then(|o| {
        let map = smithay::desktop::layer_map_for_output(o);
        let out_loc = state.space.output_geometry(o).map(|g| g.loc).unwrap_or_default();
        let found = map.layers().find(|l| l.namespace().contains("dock")).and_then(|l| map.layer_geometry(l)).map(|g| (g, out_loc));
        found
    });
    let (centre_x, centre_y) = match dock {
        Some((g, out)) => ((out.x + g.loc.x) as f64 + g.size.w as f64 / 2.0, (out.y + g.loc.y) as f64 + g.size.h as f64 / 2.0),
        None => {
            let geo = output.and_then(|o| state.space.output_geometry(&o)).unwrap_or_default();
            (geo.loc.x as f64 + geo.size.w as f64 / 2.0, (geo.loc.y + geo.size.h) as f64 - ICON)
        }
    };
    Rectangle::new((centre_x - ICON / 2.0, centre_y - ICON / 2.0).into(), (ICON, ICON).into())
}

pub fn decoration_changed(_state: &mut Brasa, toplevel: &ToplevelSurface) {
    let ssd = toplevel.with_pending_state(|s| s.decoration_mode == Some(DecorationMode::ServerSide));
    // The window may not exist yet (decoration objects can come first); new
    // windows read the pending mode again when they are mapped.
    let _ = ssd;
}

fn read_ssd(window: &Window) -> bool {
    window
        .toplevel()
        .map(|t| t.with_pending_state(|s| s.decoration_mode == Some(DecorationMode::ServerSide)))
        .unwrap_or(false)
}

/// Put a new window on screen, now it has a picture worth showing.
fn show_new_window(state: &mut Brasa, window: &Window) {
    if toplevel_app_id(window).as_deref() == Some(X11_NOTIFICATION) {
        WindowData::with(window, |d| {
            d.notification = true;
            d.ssd = false;
        });
        place_notification(state, window);
        return;
    }
    WindowData::with(window, |d| {
        d.ssd = read_ssd(window);
        d.title_dirty = true;
    });
    place_window(state, window);
    if !is_fullscreen(window) {
        animate(state, window, crate::anim::Kind::Open);
    }
    focus_window(state, window, SERIAL_COUNTER.next_serial());
}

pub fn handle_commit(state: &mut Brasa, surface: &WlSurface) {
    // A toplevel that has not been shown yet.
    if let Some(idx) = state.unmapped.iter().position(|w| w.toplevel().map(|t| t.wl_surface() == surface).unwrap_or(false)) {
        let window = state.unmapped[idx].clone();
        let toplevel = window.toplevel().unwrap().clone();
        if Brasa::toplevel_needs_configure(surface) {
            WindowData::with(&window, |d| d.ssd = read_ssd(&window));
            toplevel.send_configure();
            tracing::debug!("new window: first configure sent");
            return;
        }
        let has_buffer = with_states(surface, |states| {
            states
                .data_map
                .get::<smithay::backend::renderer::utils::RendererSurfaceStateUserData>()
                .map(|s| s.lock().unwrap().buffer().is_some())
                .unwrap_or(false)
        });
        tracing::debug!(has_buffer, "new window committed");
        if !has_buffer {
            return;
        }
        let first = WindowData::with(&window, |d| d.first_buffer);
        match first {
            // Its first picture: wait for the next one, or the time limit.
            None => {
                let now = std::time::Instant::now();
                WindowData::with(&window, |d| d.first_buffer = Some(now));
                use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
                let waiting = window.clone();
                let _ = state.loop_handle.insert_source(Timer::from_duration(FIRST_FRAME_WAIT), move |_, _, state| {
                    if let Some(idx) = state.unmapped.iter().position(|w| w == &waiting) {
                        tracing::debug!("new window shown after the wait");
                        state.unmapped.remove(idx);
                        show_new_window(state, &waiting);
                    }
                    TimeoutAction::Drop
                });
                // Draw, so it gets the frame callback it needs for its next picture.
                state.queue_redraw_all();
            }
            Some(at) => {
                tracing::debug!(waited_ms = at.elapsed().as_millis() as u64, "new window shown on its second picture");
                state.unmapped.remove(idx);
                show_new_window(state, &window);
            }
        }
        return;
    }

    // A shown window whose decoration mode changed.
    if let Some(window) = state.window_for_surface(surface) {
        // A notification popup: no title bar; back in its corner if its size changed.
        if is_notification(&window) {
            if state.space.element_geometry(&window).is_some_and(|g| g.size != window.geometry().size) {
                place_notification(state, &window);
            }
            return;
        }
        let ssd = read_ssd(&window);
        let changed = WindowData::with(&window, |d| {
            let changed = d.ssd != ssd;
            d.ssd = ssd;
            if changed {
                d.title_dirty = true;
            }
            changed
        });
        if changed && is_maximized(&window) {
            fit_maximized(state, &window);
        }
        replace_if_resized(state, &window);
        return;
    }

    // Popups need their first configure.
    if let Some(PopupKind::Xdg(popup)) = state.popups.find_popup(surface) {
        if !popup.is_initial_configure_sent() {
            let _ = popup.send_configure();
        }
        return;
    }

    // Panels: lay them out, configure them, and give keyboard focus to one that asks.
    if let Some(output) = state.output_for_layer(surface) {
        let first = Brasa::layer_needs_configure(surface);
        let mut map = layer_map_for_output(&output);
        let was = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).and_then(|l| map.layer_geometry(l));
        map.arrange();
        let layer = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL).cloned();
        let now = layer.as_ref().and_then(|l| map.layer_geometry(l));
        drop(map);
        // It grew, shrank or moved under the pointer: tell it where the pointer
        // is now. Until the next real move it had the old position, which in
        // the new layout could be over something else (the dock opening its
        // window previews: a card lit up and took the click meant for the icon).
        if was.is_some() && was != now {
            let out = state.space.output_geometry(&output).map(|g| g.loc).unwrap_or_default();
            let pos = state.pointer.current_location();
            let over = |g: Option<smithay::utils::Rectangle<i32, smithay::utils::Logical>>| g.is_some_and(|g| g.to_f64().contains(pos - out.to_f64()));
            if over(was) || over(now) {
                let time = std::time::Duration::from(state.clock.now()).as_millis() as u32;
                state.pointer_motion(pos, time);
            }
        }
        if let Some(layer) = layer {
            if first {
                layer.layer_surface().send_configure();
            }
            let wants_focus = layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                && matches!(layer.layer(), Layer::Top | Layer::Overlay);
            if wants_focus && state.layer_focus.as_ref() != Some(surface) {
                state.layer_focus = Some(surface.clone());
                // Locked: the panel gets the keyboard once the lock screen goes.
                if state.lock.locked {
                    layers_changed(state, &output);
                    return;
                }
                if let Some(keyboard) = state.seat.get_keyboard() {
                    keyboard.set_focus(state, Some(surface.clone()), SERIAL_COUNTER.next_serial());
                }
            } else if !wants_focus && state.layer_focus.as_ref() == Some(surface) {
                state.layer_focus = None;
                focus_top_window(state);
            }
        }
        layers_changed(state, &output);
    }
}

/// Open a window: centred in the free area of the screen under the pointer,
/// stepping down and right if another window already sits there.
/// Where new windows open: the main display (the bar and dock's), as on
/// Windows; else the screen the pointer is on.
fn new_window_output(state: &Brasa) -> Option<Output> {
    main_output(state).or_else(|| state.active_output()).or_else(|| state.space.outputs().next().cloned())
}

fn place_window(state: &mut Brasa, window: &Window) {
    let Some(output) = new_window_output(state) else {
        state.space.map_element(window.clone(), (0, 0), true);
        return;
    };
    if is_fullscreen(window) {
        let geo = state.space.output_geometry(&output).unwrap_or_default();
        state.space.map_element(window.clone(), geo.loc, true);
        return;
    }
    // Borderless and the size of a screen: a game's "full screen".
    if place_if_screen_sized(state, window) {
        return;
    }
    let area = usable_area(state, &output);
    let mut size = window.geometry().size;
    let top = top_decoration_height(window);
    // Too big for the free area: ask the app to fit. It may refuse; then it
    // starts at the area's corner.
    let fit = Size::<i32, Logical>::from((size.w.min(area.size.w), size.h.min(area.size.h - top)));
    if fit != size {
        let toplevel = window.toplevel().unwrap();
        toplevel.with_pending_state(|s| s.size = Some(fit));
        toplevel.send_pending_configure();
        size = fit;
    }
    let loc = placement(state, window, area, size, top);
    WindowData::with(window, |d| d.auto_placed = Some(size));
    state.space.map_element(window.clone(), loc, true);
}

/// Where a floating window of a size goes: centred in the free area, stepping
/// down and right past windows already there, and never above or left of the
/// area (so the title bar stays reachable).
fn placement(state: &Brasa, window: &Window, area: Rectangle<i32, Logical>, size: Size<i32, Logical>, top: i32) -> Point<i32, Logical> {
    let mut loc = Point::<i32, Logical>::from((
        area.loc.x + (area.size.w - size.w) / 2,
        area.loc.y + top + (area.size.h - size.h - top) / 2,
    ));
    // A window filling (or overflowing) the area doesn't cascade.
    let fills = size.w >= area.size.w || size.h + top >= area.size.h;
    if !fills {
        let start = loc;
        for _ in 0..12 {
            let taken = state.space.elements().any(|w| w != window && state.space.element_location(w) == Some(loc));
            if !taken {
                break;
            }
            loc += Point::from((32, 32));
            // Cascading off the bottom or right: start again from the top left.
            if loc.x + size.w > area.loc.x + area.size.w || loc.y + size.h > area.loc.y + area.size.h {
                loc = Point::from((area.loc.x + (loc.x - start.x) % 96 + 16, area.loc.y + top + 16));
            }
        }
    }
    loc.x = loc.x.max(area.loc.x);
    loc.y = loc.y.max(area.loc.y + top);
    loc
}

/// A window the compositor placed changed size before anyone moved it (an app
/// that picks its own size after the first frame): centre it again.
/// A window without a title bar exactly the size of a screen: a game's
/// "full screen" that is really a borderless window (Milo, many Unreal and
/// Proton games). Like Windows, Brasa puts it at that screen's corner, over
/// the bar and dock (`covers_screen`), instead of below the bar. Only for
/// the screen it is on, or, opening, the main display: matching any screen
/// of its size sent a game's first 1920x1080 window to the other screen,
/// and the game then stayed there. True if it did.
fn place_if_screen_sized(state: &mut Brasa, window: &Window) -> bool {
    if WindowData::with(window, |d| d.ssd || d.maximized || d.fullscreen || d.tiled) {
        return false;
    }
    let size = window.geometry().size;
    let mut screens: Vec<Output> = state.space.outputs_for_element(window);
    if screens.is_empty() {
        screens.extend(new_window_output(state));
    }
    let Some(geo) = screens.iter().filter_map(|o| state.space.output_geometry(o)).find(|g| g.size == size) else { return false };
    if state.space.element_location(window) != Some(geo.loc) {
        state.space.map_element(window.clone(), geo.loc, false);
        state.queue_redraw_all();
    }
    WindowData::with(window, |d| d.auto_placed = None);
    true
}

fn replace_if_resized(state: &mut Brasa, window: &Window) {
    // Grown to a whole screen, borderless: a game going "full screen".
    if place_if_screen_sized(state, window) {
        return;
    }
    let placed = WindowData::with(window, |d| d.auto_placed);
    let Some(placed) = placed else { return };
    if is_maximized(window) || is_fullscreen(window) {
        return;
    }
    let size = window.geometry().size;
    if size == placed || size.w <= 0 || size.h <= 0 {
        return;
    }
    let Some(output) = output_for_window(state, window) else { return };
    let area = usable_area(state, &output);
    let loc = placement(state, window, area, size, top_decoration_height(window));
    WindowData::with(window, |d| d.auto_placed = Some(size));
    state.space.map_element(window.clone(), loc, false);
}

pub fn focus_window(state: &mut Brasa, window: &Window, serial: Serial) {
    // A notification popup is clicked, never focused.
    if is_notification(window) {
        return;
    }
    state.space.raise_element(window, true);
    raise_notifications(state);
    if state.layer_focus.is_some() || state.lock.locked {
        return;
    }
    if let (Some(keyboard), Some(surface)) = (state.seat.get_keyboard(), window.wl_surface()) {
        keyboard.set_focus(state, Some(surface.into_owned()), serial);
    }
    state.queue_redraw_all();
}

/// Focus the top window (after one closed, or a panel let go of the keyboard).
pub fn focus_top_window(state: &mut Brasa) {
    if state.lock.locked {
        crate::lock::focus(state);
        return;
    }
    if let Some(layer) = state.layer_focus.clone() {
        if let Some(keyboard) = state.seat.get_keyboard() {
            keyboard.set_focus(state, Some(layer), SERIAL_COUNTER.next_serial());
        }
        return;
    }
    let top = top_window(&state.space, None).cloned();
    match top {
        Some(window) => focus_window(state, &window, SERIAL_COUNTER.next_serial()),
        None => {
            if let Some(keyboard) = state.seat.get_keyboard() {
                keyboard.set_focus(state, None, SERIAL_COUNTER.next_serial());
            }
            // Smithay doesn't report a change to "no focus" (focus_changed is
            // only called for a new surface), so clear the active window here:
            // otherwise the last window minimised stays "active" and the bar
            // keeps its name.
            update_activation(state, None);
        }
    }
}

/// Mark the window holding keyboard focus as active (apps draw it brighter, and
/// its title bar gets the focused colours).
pub fn update_activation(state: &mut Brasa, focused: Option<WlSurface>) {
    for window in state.space.elements().chain(state.unmapped.iter()).chain(state.minimized.iter()) {
        let active = match (&focused, window.toplevel()) {
            (Some(f), Some(t)) => {
                let mut root = f.clone();
                while let Some(parent) = smithay::wayland::compositor::get_parent(&root) {
                    root = parent;
                }
                t.wl_surface() == &root || popup_belongs_to(&root, t.wl_surface())
            }
            _ => false,
        };
        if window.set_activated(active) {
            WindowData::with(window, |d| d.title_dirty = true);
            if let Some(t) = window.toplevel() {
                if t.is_initial_configure_sent() {
                    t.send_pending_configure();
                }
            }
        }
    }
    state.queue_redraw_all();
}

fn popup_belongs_to(surface: &WlSurface, toplevel: &WlSurface) -> bool {
    smithay::desktop::PopupManager::popups_for_surface(toplevel).any(|(p, _)| p.wl_surface() == surface)
}

pub fn set_maximized(state: &mut Brasa, window: &Window, maximize: bool) {
    if state.config.mode == ShellMode::Kiosk || is_fullscreen(window) {
        window.toplevel().unwrap().send_configure();
        return;
    }
    if maximize == is_maximized(window) {
        window.toplevel().unwrap().send_configure();
        return;
    }
    if let Some(loc) = state.space.element_location(window) {
        let from = crate::render::frame_rect(window, loc).to_f64();
        animate(state, window, crate::anim::Kind::Resize { from });
    }
    if maximize {
        let current = state.space.element_geometry(window);
        WindowData::with(window, |d| {
            d.maximized = true;
            // A snapped window keeps where it was before it was snapped.
            if !d.tiled {
                d.restore = current;
            }
            d.tiled = false;
            d.title_dirty = true;
        });
        fit_maximized(state, window);
    } else {
        let restore = WindowData::with(window, |d| {
            d.maximized = false;
            d.title_dirty = true;
            d.restore.take()
        });
        let toplevel = window.toplevel().unwrap();
        toplevel.with_pending_state(|s| {
            s.states.unset(xdg_toplevel::State::Maximized);
            s.size = restore.map(|r| r.size);
        });
        toplevel.send_pending_configure();
        if let Some(r) = restore {
            state.space.map_element(window.clone(), r.loc, true);
        }
    }
    state.queue_redraw_all();
}

/// Size a maximised window to the free area of its screen, below its title bar.
fn fit_maximized(state: &mut Brasa, window: &Window) {
    let Some(output) = output_for_window(state, window) else { return };
    let area = usable_area(state, &output);
    let top = top_decoration_height(window);
    let toplevel = window.toplevel().unwrap();
    toplevel.with_pending_state(|s| {
        s.states.set(xdg_toplevel::State::Maximized);
        s.size = Some(Size::from((area.size.w, area.size.h - top)));
    });
    toplevel.send_pending_configure();
    state.space.map_element(window.clone(), (area.loc.x, area.loc.y + top), true);
}

/// A window dragged against a screen edge: which edge, and the area it
/// would fill (the usable area, or its left or right half).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Snap {
    pub edge: SnapEdge,
    pub area: Rectangle<i32, Logical>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapEdge {
    Left,
    Right,
    Top,
}

/// How close (logical px) the pointer must come to a screen's edge.
const SNAP_REACH: f64 = 4.0;

/// How close (logical px) the pointer must come to an edge another screen
/// continues past: wider, since the pointer doesn't stop there.
const SNAP_REACH_SHARED: f64 = 12.0;

/// The snap zone under the pointer: a screen's left or right edge fills that
/// half of that screen, its top maximises. Edges another screen continues
/// past snap too, within a wider band: let go there to snap, keep going to
/// move the window across.
pub fn snap_zone(state: &Brasa, p: Point<f64, Logical>) -> Option<Snap> {
    if state.config.mode == ShellMode::Kiosk {
        return None;
    }
    let output = state.space.output_under(p).next()?.clone();
    let geo = state.space.output_geometry(&output)?;
    let area = usable_area(state, &output);
    let open_beyond = |x: f64, y: f64| state.space.output_under(Point::from((x, y))).next().is_none();
    let reach = |open: bool| if open { SNAP_REACH } else { SNAP_REACH_SHARED };
    let (left, right) = (geo.loc.x as f64, (geo.loc.x + geo.size.w) as f64);
    let edge = if p.x <= left + reach(open_beyond(left - 2.0, p.y)) {
        SnapEdge::Left
    } else if p.x >= right - 1.0 - reach(open_beyond(right + 1.0, p.y)) {
        SnapEdge::Right
    } else if p.y <= area.loc.y as f64 + reach(open_beyond(p.x, geo.loc.y as f64 - 2.0)) {
        SnapEdge::Top
    } else {
        return None;
    };
    Some(Snap { edge, area: snap_area(area, edge) })
}

/// The part of a usable area an edge's snap fills.
pub fn snap_area(area: Rectangle<i32, Logical>, edge: SnapEdge) -> Rectangle<i32, Logical> {
    let half = area.size.w / 2;
    match edge {
        SnapEdge::Left => Rectangle::new(area.loc, Size::from((half, area.size.h))),
        SnapEdge::Right => Rectangle::new(Point::from((area.loc.x + half, area.loc.y)), Size::from((area.size.w - half, area.size.h))),
        SnapEdge::Top => area,
    }
}

/// Let go in a snap zone: maximise, or fill that half of the screen.
pub fn snap(state: &mut Brasa, window: &Window, snap: Snap) {
    if snap.edge == SnapEdge::Top {
        set_maximized(state, window, true);
        return;
    }
    let Some(current) = state.space.element_geometry(window) else { return };
    if let Some(loc) = state.space.element_location(window) {
        let from = crate::render::frame_rect(window, loc).to_f64();
        animate(state, window, crate::anim::Kind::Resize { from });
    }
    WindowData::with(window, |d| {
        // Snapped again from one side to the other: still back to where it
        // was before the first.
        if !d.tiled {
            d.restore = Some(current);
        }
        d.tiled = true;
        d.auto_placed = None;
        d.title_dirty = true;
    });
    let top = top_decoration_height(window);
    let toplevel = window.toplevel().unwrap();
    toplevel.with_pending_state(|s| s.size = Some(Size::from((snap.area.size.w, snap.area.size.h - top))));
    toplevel.send_pending_configure();
    state.space.map_element(window.clone(), (snap.area.loc.x, snap.area.loc.y + top), true);
    state.queue_redraw_all();
}

/// Dragging a snapped window away: back to the size it had before, under
/// the pointer at the same spot across its width.
pub fn unsnap_under_pointer(state: &mut Brasa, window: &Window, pointer: Point<f64, Logical>) {
    let Some(geo) = state.space.element_geometry(window) else { return };
    let restore = WindowData::with(window, |d| {
        d.tiled = false;
        d.title_dirty = true;
        d.restore.take()
    });
    let Some(r) = restore else { return };
    let toplevel = window.toplevel().unwrap();
    toplevel.with_pending_state(|s| s.size = Some(r.size));
    toplevel.send_pending_configure();
    let ratio = ((pointer.x - geo.loc.x as f64) / geo.size.w.max(1) as f64).clamp(0.0, 1.0);
    let x = pointer.x - r.size.w as f64 * ratio;
    state.space.map_element(window.clone(), (x as i32, geo.loc.y), true);
}

/// Super+D (and Alt+Tab with one window): minimise every window, or, with
/// none showing, bring back the ones this put away.
pub fn toggle_desktop(state: &mut Brasa) {
    let shown: Vec<Window> = state.space.elements().cloned().collect();
    if shown.is_empty() {
        let mut back = std::mem::take(&mut state.input.desktop_shown);
        // Alt+Tab with the one window minimised some other way: bring it back.
        if back.is_empty() && state.minimized.len() == 1 {
            back = state.minimized.clone();
        }
        // Back to front, so the front one ends up in front.
        for w in back.iter().rev() {
            restore_minimized(state, w);
        }
    } else {
        for w in &shown {
            minimize(state, w);
        }
        // Front first.
        state.input.desktop_shown = shown.into_iter().rev().collect();
    }
}

pub fn is_tiled(window: &Window) -> bool {
    WindowData::with(window, |d| d.tiled)
}

/// The screen next to `output` on that side (`true`: right): the nearest
/// whose middle is that way.
fn screen_beside(state: &Brasa, output: &Output, right: bool) -> Option<Output> {
    let here = state.space.output_geometry(output)?;
    let mid = |g: Rectangle<i32, Logical>| (g.loc.x + g.size.w / 2, g.loc.y + g.size.h / 2);
    let (hx, hy) = mid(here);
    state
        .space
        .outputs()
        .filter(|o| *o != output)
        .filter_map(|o| state.space.output_geometry(o).map(|g| (o.clone(), mid(g))))
        .filter(|(_, (x, _))| if right { *x > hx } else { *x < hx })
        .min_by_key(|(_, (x, y))| (x - hx).abs() + (y - hy).abs())
        .map(|(o, _)| o)
}

/// Which half a snapped window fills, if it is snapped.
fn snapped_edge(state: &Brasa, window: &Window, output: &Output) -> Option<SnapEdge> {
    if !is_tiled(window) {
        return None;
    }
    let area = usable_area(state, output);
    let geo = state.space.element_geometry(window)?;
    Some(if geo.loc.x <= area.loc.x + area.size.w / 4 { SnapEdge::Left } else { SnapEdge::Right })
}

/// Super+Left / Super+Right: fill that half of the window's screen. Already
/// there, it goes on to the next screen that way, on the side nearest; a
/// window snapped the other way comes back to where it was.
pub fn snap_to_side(state: &mut Brasa, window: &Window, right: bool) {
    if state.config.mode == ShellMode::Kiosk || is_fullscreen(window) {
        return;
    }
    let Some(output) = output_for_window(state, window) else { return };
    let edge = if right { SnapEdge::Right } else { SnapEdge::Left };
    let (target, edge) = match snapped_edge(state, window, &output) {
        Some(e) if e == edge => match screen_beside(state, &output, right) {
            Some(next) => (next, if right { SnapEdge::Left } else { SnapEdge::Right }),
            None => return,
        },
        Some(_) => {
            unsnap(state, window);
            return;
        }
        None => (output, edge),
    };
    if is_maximized(window) {
        // Keep where it was before it was maximised as where it goes back to.
        let restore = WindowData::with(window, |d| {
            d.maximized = false;
            d.title_dirty = true;
            d.restore.take()
        });
        if let Some(t) = window.toplevel() {
            t.with_pending_state(|s| s.states.unset(xdg_toplevel::State::Maximized));
        }
        if let Some(r) = restore {
            state.space.map_element(window.clone(), r.loc, false);
            WindowData::with(window, |d| d.restore = Some(r));
            snap_keeping_restore(state, window, &target, edge);
            return;
        }
    }
    let area = snap_area(usable_area(state, &target), edge);
    snap(state, window, Snap { edge, area });
}

/// Snap, but keep the restore place already held (from before a maximise).
fn snap_keeping_restore(state: &mut Brasa, window: &Window, output: &Output, edge: SnapEdge) {
    WindowData::with(window, |d| d.tiled = true);
    let area = snap_area(usable_area(state, output), edge);
    snap(state, window, Snap { edge, area });
}

/// Super+Down on a snapped window: back to its size and place from before.
pub fn unsnap(state: &mut Brasa, window: &Window) {
    if let Some(loc) = state.space.element_location(window) {
        let from = crate::render::frame_rect(window, loc).to_f64();
        animate(state, window, crate::anim::Kind::Resize { from });
    }
    let restore = WindowData::with(window, |d| {
        d.tiled = false;
        d.title_dirty = true;
        d.restore.take()
    });
    let Some(r) = restore else { return };
    let toplevel = window.toplevel().unwrap();
    toplevel.with_pending_state(|s| s.size = Some(r.size));
    toplevel.send_pending_configure();
    state.space.map_element(window.clone(), r.loc, true);
    state.queue_redraw_all();
}

/// Super+Shift+Left / Right: the window to the next screen that way, at the
/// same place relative to the screen; maximised, snapped or full screen, it
/// is so on the new one.
pub fn move_to_next_screen(state: &mut Brasa, window: &Window, right: bool) {
    if state.config.mode == ShellMode::Kiosk {
        return;
    }
    let Some(output) = output_for_window(state, window) else { return };
    let Some(target) = screen_beside(state, &output, right) else { return };
    if is_fullscreen(window) {
        set_fullscreen(state, window, true, Some(target));
        return;
    }
    let (Some(from), Some(to)) = (state.space.output_geometry(&output), state.space.output_geometry(&target)) else { return };
    let edge = snapped_edge(state, window, &output);
    let Some(loc) = state.space.element_location(window) else { return };
    // Same place relative to the screen, scaled for a screen of another
    // size, kept on it.
    let size = window.geometry().size;
    let fx = (loc.x - from.loc.x) as f64 / from.size.w.max(1) as f64;
    let fy = (loc.y - from.loc.y) as f64 / from.size.h.max(1) as f64;
    let x = (to.loc.x + (fx * to.size.w as f64) as i32).min(to.loc.x + (to.size.w - size.w).max(0));
    let y = (to.loc.y + (fy * to.size.h as f64) as i32).min(to.loc.y + (to.size.h - size.h).max(0));
    let frame = crate::render::frame_rect(window, loc).to_f64();
    animate(state, window, crate::anim::Kind::Resize { from: frame });
    // Where it goes back to moves with it.
    WindowData::with(window, |d| {
        if let Some(r) = d.restore.as_mut() {
            r.loc.x += to.loc.x - from.loc.x;
            r.loc.y += to.loc.y - from.loc.y;
            r.loc.x = r.loc.x.clamp(to.loc.x, to.loc.x + (to.size.w - r.size.w).max(0));
            r.loc.y = r.loc.y.clamp(to.loc.y, to.loc.y + (to.size.h - r.size.h).max(0));
        }
    });
    state.space.map_element(window.clone(), (x, y), true);
    if is_maximized(window) {
        fit_maximized(state, window);
    } else if let Some(edge) = edge {
        let area = snap_area(usable_area(state, &target), edge);
        snap(state, window, Snap { edge, area });
    }
    state.queue_redraw_all();
}

/// Dragging a maximised window by its title bar: restore its size and keep the
/// pointer at the same spot across the title bar.
pub fn unmaximize_under_pointer(state: &mut Brasa, window: &Window, pointer: Point<f64, Logical>) {
    let Some(geo) = state.space.element_geometry(window) else { return };
    let restore = WindowData::with(window, |d| d.restore);
    set_maximized(state, window, false);
    if let Some(r) = restore {
        let ratio = ((pointer.x - geo.loc.x as f64) / geo.size.w.max(1) as f64).clamp(0.0, 1.0);
        let x = pointer.x - r.size.w as f64 * ratio;
        state.space.map_element(window.clone(), (x as i32, geo.loc.y), true);
    }
}

pub fn set_fullscreen(state: &mut Brasa, window: &Window, fullscreen: bool, output: Option<Output>) {
    let toplevel = window.toplevel().unwrap().clone();
    if state.config.mode == ShellMode::Kiosk {
        toplevel.send_configure();
        return;
    }
    if fullscreen {
        let Some(output) = output.or_else(|| output_for_window(state, window)) else { return };
        let geo = state.space.output_geometry(&output).unwrap_or_default();
        let current = state.space.element_geometry(window);
        WindowData::with(window, |d| {
            // Already full screen (moved to another screen): keep where it
            // goes back to.
            if !d.maximized && !d.fullscreen {
                d.restore = current;
            }
            d.fullscreen = true;
        });
        toplevel.with_pending_state(|s| {
            s.states.set(xdg_toplevel::State::Fullscreen);
            s.size = Some(geo.size);
            s.fullscreen_output = toplevel.wl_surface().client().and_then(|c| output.client_outputs(&c).next());
        });
        toplevel.send_pending_configure();
        state.space.map_element(window.clone(), geo.loc, true);
    } else {
        let (restore, maximized) = WindowData::with(window, |d| {
            d.fullscreen = false;
            d.title_dirty = true;
            (d.restore, d.maximized)
        });
        toplevel.with_pending_state(|s| {
            s.states.unset(xdg_toplevel::State::Fullscreen);
            s.fullscreen_output = None;
            s.size = if maximized { None } else { restore.map(|r| r.size) };
        });
        if maximized {
            fit_maximized(state, window);
        } else {
            toplevel.send_pending_configure();
            if let Some(r) = restore {
                state.space.map_element(window.clone(), r.loc, true);
            }
        }
    }
    state.queue_redraw_all();
}

/// Panels on an output changed: refit maximised and kiosk windows to the new
/// free area.
pub fn layers_changed(state: &mut Brasa, output: &Output) {
    layer_map_for_output(output).arrange();
    let windows: Vec<Window> = state.space.elements().cloned().collect();
    for window in windows {
        if !state.space.outputs_for_element(&window).contains(output) {
            continue;
        }
        if is_maximized(&window) && !is_fullscreen(&window) {
            let area = usable_area(state, output);
            let top = top_decoration_height(&window);
            let want = Size::from((area.size.w, area.size.h - top));
            let current = window.toplevel().unwrap().with_pending_state(|s| s.size);
            if current != Some(want) {
                fit_maximized(state, &window);
            }
        }
    }
    state.queue_redraw(output);
}

/// An output appeared, changed mode or went away: keep every window reachable
/// and refit full-screen ones.
pub fn outputs_changed(state: &mut Brasa) {
    // Which windows are on which screen, as of now (a screen may just have gone).
    state.space.refresh();
    let outputs: Vec<Output> = state.space.outputs().cloned().collect();
    for output in &outputs {
        layer_map_for_output(output).arrange();
    }
    keep_panels_on_main(state);
    let Some(first) = outputs.first().cloned() else { return };
    let windows: Vec<Window> = state.space.elements().cloned().collect();
    for window in windows {
        if state.space.outputs_for_element(&window).is_empty() {
            let area = usable_area(state, &first);
            state.space.map_element(window.clone(), (area.loc.x + 40, area.loc.y + 40 + top_decoration_height(&window)), false);
        }
        if is_fullscreen(&window) {
            if let Some(output) = output_for_window(state, &window) {
                let geo = state.space.output_geometry(&output).unwrap_or_default();
                let toplevel = window.toplevel().unwrap();
                toplevel.with_pending_state(|s| s.size = Some(geo.size));
                toplevel.send_pending_configure();
                state.space.map_element(window.clone(), geo.loc, false);
            }
        } else if is_maximized(&window) {
            fit_maximized(state, &window);
        }
    }
    state.queue_redraw_all();
}

/// Minimise a window: it leaves the screen until the dock (or the app) brings
/// it back. Focus moves to the next window.
pub fn minimize(state: &mut Brasa, window: &Window) {
    if state.config.mode == ShellMode::Kiosk || WindowData::with(window, |d| d.minimized) {
        return;
    }
    let at = state.space.element_location(window);
    let to = dock_target(state, window);
    animate(state, window, crate::anim::Kind::Minimize { to });
    WindowData::with(window, |d| {
        d.minimized = true;
        d.minimized_at = at;
        d.hover = None;
        d.pressed = None;
    });
    state.space.unmap_elem(window);
    state.minimized.push(window.clone());
    focus_top_window(state);
    state.queue_redraw_all();
}

/// Bring a minimised window back where it was, in front, focused.
pub fn restore_minimized(state: &mut Brasa, window: &Window) {
    let Some(i) = state.minimized.iter().position(|w| w == window) else { return };
    state.minimized.remove(i);
    let at = WindowData::with(window, |d| {
        d.minimized = false;
        d.title_dirty = true;
        d.minimized_at.take()
    });
    let loc = at.unwrap_or_else(|| {
        let area = state.active_output().map(|o| usable_area(state, &o)).unwrap_or_default();
        Point::from((area.loc.x + 40, area.loc.y + 40 + top_decoration_height(window)))
    });
    let from = dock_target(state, window);
    state.space.map_element(window.clone(), loc, true);
    animate(state, window, crate::anim::Kind::Restore { from });
    focus_window(state, window, SERIAL_COUNTER.next_serial());
    wake_restored(state, window);
}

/// A window an app minimised itself (Chromium's, Electron's: Claude, Steam)
/// stays minimised in the app, and draws nothing, until a configure with the
/// activated state comes; Wayland has no "restored" event. Send one even if
/// the window was never marked inactive, and a frame callback now rather than
/// at the next repaint, so it draws again straight away.
fn wake_restored(state: &mut Brasa, window: &Window) {
    let Some(toplevel) = window.toplevel() else { return };
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus()).is_some_and(|f| &f == toplevel.wl_surface());
    let activated = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Activated));
    if focused && !activated {
        window.set_activated(true);
    }
    if toplevel.is_initial_configure_sent() {
        toplevel.send_configure();
    }
    if let Some(output) = state.space.outputs_for_element(window).first().cloned() {
        window.send_frame(&output, state.clock.now(), None, |_, _| Some(output.clone()));
    }
    tracing::info!(app = ?toplevel_app_id(window), focused, activated = toplevel.with_pending_state(|s| s.states.contains(xdg_toplevel::State::Activated)), layer_focus = state.layer_focus.is_some(), "restored window woken");
}

fn toplevel_app_id(window: &Window) -> Option<String> {
    let toplevel = window.toplevel()?;
    with_states(toplevel.wl_surface(), |states| {
        states.data_map.get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>().and_then(|d| d.lock().unwrap().app_id.clone())
    })
}

/// Minimise the focused window (Super+M).
pub fn minimize_focused(state: &mut Brasa) {
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    if let Some(window) = focused.and_then(|f| state.window_for_surface(&f)) {
        minimize(state, &window);
    }
}

/// Close the focused window (asks the app; it may show a save prompt).
pub fn close_focused(state: &mut Brasa) {
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    if let Some(window) = focused.and_then(|f| state.window_for_surface(&f)) {
        window.toplevel().unwrap().send_close();
    }
}

/// Bring the next window to the front (Super+Tab), the bottom one first.
pub fn cycle_windows(state: &mut Brasa) {
    let bottom = state.space.elements().next().cloned();
    if let Some(window) = bottom {
        focus_window(state, &window, SERIAL_COUNTER.next_serial());
    }
}

/// Panels that belong on the main display (the menu bar and the dock), by
/// their layer-shell namespace.
pub fn is_main_panel(namespace: &str) -> bool {
    matches!(namespace, "kindling-bar" | "kindling-dock")
}

/// The main display: the one chosen in Settings > Displays, else the
/// leftmost screen (`brasa_config::Settings::main_display`).
pub fn main_output(state: &Brasa) -> Option<Output> {
    let heads: Vec<_> = crate::backend::heads(state).into_iter().filter(|h| h.enabled).collect();
    let ids: Vec<String> = heads
        .iter()
        .map(|h| [h.make.as_str(), h.model.as_str(), h.serial.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" "))
        .collect();
    let screens: Vec<brasa_config::Screen> = heads
        .iter()
        .zip(&ids)
        .map(|(h, id)| brasa_config::Screen { id, connector: &h.name, x: h.position.0, y: h.position.1 })
        .collect();
    let name = state.settings.main_display(&screens)?.to_owned();
    state.space.outputs().find(|o| o.name() == name).cloned()
}

/// The menu bar and dock stay on the main display: one on another screen
/// (the main display changed, or a screen came or went) is moved there, and
/// told its new size. (Closing it instead, for its service to start it again,
/// didn't work: iced_layershell keeps running without the surface.) The main
/// display's connector is also written to $XDG_RUNTIME_DIR/brasa/main-display
/// for the dock (it hides only for windows there).
pub fn keep_panels_on_main(state: &mut Brasa) {
    let Some(main) = main_output(state) else { return };
    let name = main.name();
    if state.main_display.as_deref() != Some(name.as_str()) {
        tracing::info!(output = name, "main display");
        if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(|d| std::path::PathBuf::from(d).join("brasa")) {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(dir.join("main-display"), &name);
        }
        // Changed while running: X11's primary monitor follows at once, so
        // games (Wine/Proton) open there. (xwayland-satellite, patched, also
        // reads the file: at its start and whenever an X11 window is focused.)
        if state.main_display.is_some() && std::env::var_os("DISPLAY").is_some() {
            crate::spawn(&["xrandr".into(), "--output".into(), name.clone(), "--primary".into()], &state.socket_name);
        }
        state.main_display = Some(name);
    }
    let mut moved = false;
    for output in state.space.outputs().cloned().collect::<Vec<_>>() {
        if output == main {
            continue;
        }
        let stray: Vec<_> = layer_map_for_output(&output).layers().filter(|l| is_main_panel(l.namespace())).cloned().collect();
        if stray.is_empty() {
            continue;
        }
        for layer in &stray {
            tracing::info!(from = output.name(), to = main.name(), namespace = layer.namespace(), "panel moved to the main display");
            layer_map_for_output(&output).unmap_layer(layer);
            if let Err(err) = layer_map_for_output(&main).map_layer(layer) {
                tracing::warn!("panel not moved: {err}");
            }
        }
        layers_changed(state, &output);
        moved = true;
    }
    if moved {
        layers_changed(state, &main);
        state.queue_redraw_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_fill_halves_and_the_whole_usable_area() {
        let area = Rectangle::new(Point::from((100, 40)), Size::from((1921, 1000)));
        assert_eq!(snap_area(area, SnapEdge::Left), Rectangle::new(Point::from((100, 40)), Size::from((960, 1000))));
        // The odd pixel goes to the right half, so the halves meet exactly.
        assert_eq!(snap_area(area, SnapEdge::Right), Rectangle::new(Point::from((1060, 40)), Size::from((961, 1000))));
        assert_eq!(snap_area(area, SnapEdge::Top), area);
    }
}
