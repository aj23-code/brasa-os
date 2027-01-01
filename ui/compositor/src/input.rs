//! Keyboard, mouse and touchpad input: shortcuts, focus, title bars and edges.
//!
//! Shortcuts (Super is the Windows/Command key), much as on Windows:
//!   Super (tapped alone)   open or close the app menu
//!   Alt+Tab                switch windows (Alt+Shift+Tab: backwards); let go of Alt to stay
//!   Super+Tab              next window
//!   Super+Enter            open a terminal (chosen in Settings, else BRASA_TERMINAL: COSMIC Terminal in the Brasa session)
//!   Super+E                open the file manager
//!   Super+I                open Settings
//!   Super+D                show the desktop (again: bring the windows back)
//!   Super+Q, Alt+F4        close the focused window
//!   Super+Up / Super+Down  maximise / restore (Down on a snapped window: restore)
//!   Super+Left / Right     snap to that half of the screen (again: to the next screen)
//!   Super+Shift+Left/Right move the window to the next screen
//!   Super+F                full screen on/off
//!   Super+M                minimise (the dock brings it back)
//!   Super+L                lock the screen
//!   Print, Super+Shift+S   screenshot of an area (Shift+Print: every screen)
//!   Super+V                clipboard history
//!   Super+drag             move a window from anywhere in it; Super+right-drag resizes
//!   Ctrl+Alt+F1..F12       switch to another console (on a real session)
//!   Ctrl+Alt+Backspace     quit the compositor (ends the session)

use std::time::{Duration, Instant};

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Event, GestureBeginEvent, GestureEndEvent,
        GesturePinchUpdateEvent as _, GestureSwipeUpdateEvent as _, InputBackend, InputEvent, KeyState,
        KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    desktop::{layer_map_for_output, Window, WindowSurfaceType},
    input::{
        keyboard::{keysyms, FilterResult, ModifiersState},
        pointer::{
            AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, GestureHoldBeginEvent, GestureHoldEndEvent,
            GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent, GestureSwipeBeginEvent,
            GestureSwipeEndEvent, GestureSwipeUpdateEvent, MotionEvent, RelativeMotionEvent,
        },
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{
        pointer_constraints::{with_pointer_constraint, PointerConstraint},
        shell::wlr_layer::{KeyboardInteractivity, Layer},
    },
};

use crate::{
    config::ShellMode,
    decor::{button_at, Button},
    grabs::ResizeEdge,
    shell::{self, WindowData},
    state::Brasa,
    theme::TITLEBAR_HEIGHT,
};

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
/// How far outside a window's frame its edges can be grabbed to resize it.
const EDGE: i32 = 8;

/// What is under the pointer.
#[derive(Clone)]
pub enum Under {
    Surface(WlSurface, Point<f64, Logical>),
    TitleBar(Window, Point<f64, Logical>),
    Edge(Window, ResizeEdge),
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// A volume key (of a keyboard, a headset's wheel or a knob): "up",
    /// "down", "mute" or "mic-mute", for `kindling-panel-test volume`.
    Volume(&'static str),
    Terminal,
    Close,
    Cycle,
    Maximize,
    Restore,
    Fullscreen,
    Minimize,
    Lock,
    Quit,
    Vt(i32),
    /// The power button (Settings decides what it does).
    PowerButton,
    /// Print: a screenshot of an area (`true`: of every screen).
    Screenshot(bool),
    /// Super+V: clipboard history.
    Clipboard,
    /// Super tapped alone: the app menu (a second tap closes it).
    AppMenu,
    /// Alt+Tab (`true`: Alt+Shift+Tab, backwards); also the arrow keys
    /// while it is open.
    Switch(bool),
    /// Alt let go (or Enter) while Alt+Tab is open: go to the window picked.
    SwitchCommit,
    /// Escape while Alt+Tab is open.
    SwitchCancel,
    /// Super+E: the file manager.
    Files,
    /// Super+I: Settings.
    Settings,
    /// Super+D: show the desktop, or bring the windows back.
    ShowDesktop,
    /// Super+Left / Super+Right (`true`: right).
    SnapSide(bool),
    /// Super+Shift+Left / Right (`true`: right): to the next screen.
    MoveScreen(bool),
}


/// Remembered between events.
#[derive(Default)]
pub struct InputState {
    last_title_click: Option<(Instant, Point<f64, Logical>)>,
    /// Super was held at the start of the current pointer drag.
    pub suppressed_keys: Vec<u32>,
    /// Super is down and nothing else was pressed since: let go, it opens
    /// the app menu.
    super_tap: bool,
    /// The windows Super+D minimised (front first), to bring back on the next.
    pub desktop_shown: Vec<Window>,
    /// Run once the key event is passed on (a let-go of Super or Alt goes
    /// to the app too, so the app doesn't think it is still held).
    after_key: Option<Action>,
}

impl Brasa {
    pub fn process_input_event<I: InputBackend>(&mut self, event: InputEvent<I>) {
        crate::idle::wake(self);
        match event {
            InputEvent::Keyboard { event } => self.on_key::<I>(event),
            InputEvent::PointerMotion { event } => self.on_relative_motion::<I>(event),
            InputEvent::PointerMotionAbsolute { event } => self.on_absolute_motion::<I>(event),
            InputEvent::PointerButton { event } => self.on_button::<I>(event),
            InputEvent::PointerAxis { event } => self.on_axis::<I>(event),
            InputEvent::SwitchToggle { event } => {
                use smithay::backend::input::{Switch, SwitchState, SwitchToggleEvent};
                if event.switch() == Some(Switch::Lid) && event.state() == SwitchState::On {
                    crate::power::lid_closed(self);
                }
            }
            InputEvent::GestureSwipeBegin { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_swipe_begin(self, &GestureSwipeBeginEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), fingers: event.fingers() });
            }
            InputEvent::GestureSwipeUpdate { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time: event.time_msec(), delta: event.delta() });
            }
            InputEvent::GestureSwipeEnd { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_swipe_end(self, &GestureSwipeEndEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), cancelled: event.cancelled() });
            }
            InputEvent::GesturePinchBegin { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_pinch_begin(self, &GesturePinchBeginEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), fingers: event.fingers() });
            }
            InputEvent::GesturePinchUpdate { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_pinch_update(
                    self,
                    &GesturePinchUpdateEvent { time: event.time_msec(), delta: event.delta(), scale: event.scale(), rotation: event.rotation() },
                );
            }
            InputEvent::GesturePinchEnd { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_pinch_end(self, &GesturePinchEndEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), cancelled: event.cancelled() });
            }
            InputEvent::GestureHoldBegin { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_hold_begin(self, &GestureHoldBeginEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), fingers: event.fingers() });
            }
            InputEvent::GestureHoldEnd { event } => {
                let pointer = self.pointer.clone();
                pointer.gesture_hold_end(self, &GestureHoldEndEvent { serial: SERIAL_COUNTER.next_serial(), time: event.time_msec(), cancelled: event.cancelled() });
            }
            _ => {}
        }
    }

    fn on_key<I: InputBackend>(&mut self, event: I::KeyboardKeyEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let time = Event::time_msec(&event);
        let code = event.key_code();
        let state = event.state();
        let keyboard = self.seat.get_keyboard().unwrap();
        let kiosk = self.config.mode == ShellMode::Kiosk;
        let action = keyboard.input::<Option<Action>, _>(self, code, state, serial, time, |data, mods, handle| {
            let raw = code.raw();
            let sym = handle.modified_sym().raw();
            let is_super = sym == keysyms::KEY_Super_L || sym == keysyms::KEY_Super_R;
            let is_alt = sym == keysyms::KEY_Alt_L || sym == keysyms::KEY_Alt_R || sym == keysyms::KEY_Meta_L || sym == keysyms::KEY_Meta_R;
            if state == KeyState::Released {
                // Super tapped alone: the app menu. Alt let go: Alt+Tab ends
                // on the window picked.
                if is_super && std::mem::take(&mut data.input.super_tap) && !kiosk && !data.lock.locked {
                    data.input.after_key = Some(Action::AppMenu);
                }
                if is_alt && !mods.alt && data.switcher.is_some() {
                    data.input.after_key = Some(Action::SwitchCommit);
                }
                // Swallow the release of a key whose press was a shortcut.
                if let Some(i) = data.input.suppressed_keys.iter().position(|k| *k == raw) {
                    data.input.suppressed_keys.swap_remove(i);
                    return FilterResult::Intercept(None);
                }
                return FilterResult::Forward;
            }
            // Any other key with Super down (Super+E, Shift+Super...) is not a tap.
            data.input.super_tap = is_super && !mods.ctrl && !mods.alt && !mods.shift;
            // Alt+Tab open: the arrows move the pick, Enter goes, Escape leaves.
            if data.switcher.is_some() {
                let a = match sym {
                    keysyms::KEY_Left | keysyms::KEY_Up => Some(Action::Switch(true)),
                    keysyms::KEY_Right | keysyms::KEY_Down => Some(Action::Switch(false)),
                    keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(Action::SwitchCommit),
                    keysyms::KEY_Escape => Some(Action::SwitchCancel),
                    _ => None,
                };
                if let Some(a) = a {
                    data.input.suppressed_keys.push(raw);
                    return FilterResult::Intercept(Some(a));
                }
            }
            // Locked: like a kiosk, only console switching and quitting.
            let action = shortcut(mods, sym, handle.raw_latin_sym_or_raw_current_sym().map(|s| s.raw()), kiosk || data.lock.locked);
            match action {
                Some(a) => {
                    data.input.suppressed_keys.push(raw);
                    FilterResult::Intercept(Some(a))
                }
                None => FilterResult::Forward,
            }
        });
        if let Some(Some(action)) = action {
            self.run(action);
        }
        if let Some(action) = self.input.after_key.take() {
            self.run(action);
        }
    }

    fn run(&mut self, action: Action) {
        match action {
            Action::Terminal => {
                // The terminal chosen in Settings, else the session's.
                let chosen: Option<Vec<String>> = self.settings.apps.terminal.as_ref().map(|t| t.split_whitespace().map(str::to_string).collect()).filter(|v: &Vec<String>| !v.is_empty());
                let cmd = chosen.unwrap_or_else(|| vec![self.config.terminal.clone()]);
                crate::spawn(&cmd, &self.socket_name)
            }
            Action::PowerButton => crate::power::button(self),
            Action::Screenshot(all) => crate::spawn(&["brasa-screenshot".to_string(), if all { "screen" } else { "area" }.to_string()], &self.socket_name),
            Action::Volume(what) => crate::spawn(&["kindling-panel-test".to_string(), "volume".to_string(), what.to_string()], &self.socket_name),
            Action::Clipboard => crate::spawn(&["kindling-panel-test".to_string(), "clipboard".to_string()], &self.socket_name),
            // The menu is the shell's program again; run a second time, it closes.
            Action::AppMenu => crate::spawn(&["kindling-panel-test".to_string(), "apps".to_string()], &self.socket_name),
            // The file manager chosen for folders (xdg-open), at home.
            Action::Files => {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
                crate::spawn(&["xdg-open".to_string(), home], &self.socket_name)
            }
            Action::Settings => crate::spawn(&["brasa-settings".to_string()], &self.socket_name),
            Action::Switch(back) => crate::switcher::step(self, back),
            Action::SwitchCommit => crate::switcher::commit(self),
            Action::SwitchCancel => crate::switcher::cancel(self),
            Action::ShowDesktop => shell::toggle_desktop(self),
            Action::SnapSide(right) => {
                if let Some(w) = self.focused_window() {
                    shell::snap_to_side(self, &w, right);
                }
            }
            Action::MoveScreen(right) => {
                if let Some(w) = self.focused_window() {
                    shell::move_to_next_screen(self, &w, right);
                }
            }
            Action::Close => shell::close_focused(self),
            Action::Minimize => shell::minimize_focused(self),
            Action::Cycle => shell::cycle_windows(self),
            Action::Maximize | Action::Restore => {
                if let Some(w) = self.focused_window() {
                    if action == Action::Restore && shell::is_tiled(&w) {
                        shell::unsnap(self, &w);
                    } else {
                        shell::set_maximized(self, &w, action == Action::Maximize);
                    }
                }
            }
            Action::Fullscreen => {
                if let Some(w) = self.focused_window() {
                    let on = !shell::is_fullscreen(&w);
                    shell::set_fullscreen(self, &w, on, None);
                }
            }
            Action::Quit => {
                tracing::info!("quit requested from the keyboard");
                self.loop_signal.stop();
            }
            Action::Vt(n) => crate::backend::change_vt(self, n),
            // Through logind, so the lock screen starts the same way as from
            // the bar's menu or before sleep (brasa-lockd).
            Action::Lock => crate::spawn(&["loginctl".into(), "lock-session".into()], &self.socket_name),
        }
    }

    pub fn focused_window(&self) -> Option<Window> {
        let focus = self.seat.get_keyboard()?.current_focus()?;
        self.window_for_surface(&focus)
    }

    /// What is under a point, front to back, matching the drawing order.
    pub fn under(&self, pos: Point<f64, Logical>) -> Under {
        let Some(output) = self
            .space
            .outputs()
            .find(|o| self.space.output_geometry(o).map(|g| g.to_f64().contains(pos)).unwrap_or(false))
            .cloned()
        else {
            return Under::Nothing;
        };
        let output_geo = self.space.output_geometry(&output).unwrap();
        // Locked: only the lock screen is there.
        if self.lock.locked {
            return match self.lock.surface_for(&output) {
                Some(s) => Under::Surface(s.clone(), output_geo.loc.to_f64()),
                None => Under::Nothing,
            };
        }
        let map = layer_map_for_output(&output);
        let layer_hit = |layer: Layer| {
            let local = pos - output_geo.loc.to_f64();
            map.layer_under(layer, local).and_then(|l| {
                let geo = map.layer_geometry(l)?;
                l.surface_under(local - geo.loc.to_f64(), WindowSurfaceType::ALL)
                    .map(|(s, p)| Under::Surface(s, (p + geo.loc + output_geo.loc).to_f64()))
            })
        };
        if let Some(hit) = layer_hit(Layer::Overlay) {
            return hit;
        }
        let windows: Vec<&Window> = self.space.elements_for_output(&output).collect();
        let fullscreen_on_top = windows.iter().rev().find(|w| !shell::is_notification(w)).map(|w| shell::covers_screen(&self.space, w)).unwrap_or(false);
        if !fullscreen_on_top {
            if let Some(hit) = layer_hit(Layer::Top) {
                return hit;
            }
        }
        for window in windows.iter().rev() {
            let Some(loc) = self.space.element_location(window) else { continue };
            let geo = window.geometry();
            let render_origin = loc - geo.loc;
            let local = pos - render_origin.to_f64();
            let titlebar = shell::has_titlebar(window);
            let top = if titlebar { TITLEBAR_HEIGHT } else { 0 };
            // The window as it looks: its geometry (inside any shadow the app
            // draws) and the title bar above it.
            let (x0, y0) = (loc.x as f64, (loc.y - top) as f64);
            let (x1, y1) = ((loc.x + geo.size.w) as f64, (loc.y + geo.size.h) as f64);
            let inside = pos.x >= x0 && pos.x < x1 && pos.y >= y0 && pos.y < y1;
            // Its menus first: they may reach past its edges.
            if let Some((s, p)) = window.surface_under(local, WindowSurfaceType::POPUP) {
                return Under::Surface(s, (p + render_origin).to_f64());
            }
            if inside {
                if let Some((s, p)) = window.surface_under(local, WindowSurfaceType::ALL) {
                    return Under::Surface(s, (p + render_origin).to_f64());
                }
            }
            if shell::is_fullscreen(window) {
                continue;
            }
            // Its title bar.
            if titlebar {
                let bar = smithay::utils::Rectangle::new(Point::from((loc.x, loc.y - TITLEBAR_HEIGHT)), smithay::utils::Size::from((geo.size.w, TITLEBAR_HEIGHT)));
                if bar.to_f64().contains(pos) {
                    return Under::TitleBar((*window).clone(), pos - bar.loc.to_f64());
                }
            }
            // A band just outside its edges, for resizing: every window, also
            // those drawing their own title bar and shadow (COSMIC's apps
            // leave resizing to the compositor), which the band then covers.
            if !shell::is_maximized(window) && self.config.mode == ShellMode::Desktop {
                let e = EDGE as f64;
                if !inside && pos.x >= x0 - e && pos.x <= x1 + e && pos.y >= y0 - e && pos.y <= y1 + e {
                    let mut edges = ResizeEdge::empty();
                    if pos.x < x0 {
                        edges |= ResizeEdge::LEFT;
                    }
                    if pos.x >= x1 {
                        edges |= ResizeEdge::RIGHT;
                    }
                    if pos.y < y0 {
                        edges |= ResizeEdge::TOP;
                    }
                    if pos.y >= y1 {
                        edges |= ResizeEdge::BOTTOM;
                    }
                    if !edges.is_empty() {
                        return Under::Edge((*window).clone(), edges);
                    }
                }
            }
            // The rest of its shadow.
            if let Some((s, p)) = window.surface_under(local, WindowSurfaceType::ALL) {
                return Under::Surface(s, (p + render_origin).to_f64());
            }
        }
        if let Some(hit) = layer_hit(Layer::Bottom).or_else(|| layer_hit(Layer::Background)) {
            return hit;
        }
        Under::Nothing
    }

    pub fn pointer_motion(&mut self, pos: Point<f64, Logical>, time: u32) {
        let serial = SERIAL_COUNTER.next_serial();
        let under = self.under(pos);
        let focus = match &under {
            Under::Surface(s, p) => Some((s.clone(), *p)),
            _ => None,
        };
        self.update_hover(&under);
        let pointer = self.pointer.clone();
        pointer.motion(self, focus.clone(), &MotionEvent { location: pos, serial, time });
        pointer.frame(self);
        // A game's pointer lock or confinement is switched off when the
        // pointer leaves it (smithay does that); switch it back on when the
        // pointer is over the game again, or it never would be.
        if let Some((surface, origin)) = focus {
            with_pointer_constraint(&surface, &pointer, |constraint| {
                if let Some(c) = constraint {
                    if !c.is_active() {
                        let inside = match c.region() {
                            Some(r) => r.contains((pos - origin).to_i32_round()),
                            None => true,
                        };
                        if inside {
                            tracing::debug!(?pos, "pointer constraint on again");
                            c.activate();
                        }
                    }
                }
            });
        }
        self.queue_redraw_all();
    }

    /// Hover state of title bar buttons, and the cursor shape over bars and edges.
    fn update_hover(&mut self, under: &Under) {
        let mut hovered: Option<(Window, Option<Button>)> = None;
        match under {
            Under::TitleBar(w, p) => {
                hovered = Some((w.clone(), button_at(w.geometry().size.w, *p)));
                if !self.pointer.is_grabbed() {
                    self.cursor_status = CursorImageStatus::Named(CursorIcon::Default);
                }
            }
            Under::Edge(_, edges) => {
                if !self.pointer.is_grabbed() {
                    self.cursor_status = CursorImageStatus::Named(edge_cursor(*edges));
                }
            }
            Under::Nothing => {
                if !self.pointer.is_grabbed() {
                    self.cursor_status = CursorImageStatus::Named(CursorIcon::Default);
                }
            }
            Under::Surface(..) => {}
        }
        for window in self.space.elements() {
            let want = match &hovered {
                Some((w, b)) if w == window => *b,
                _ => None,
            };
            WindowData::with(window, |d| {
                if d.hover != want {
                    d.hover = want;
                }
            });
        }
    }

    fn clamp_to_outputs(&self, pos: Point<f64, Logical>) -> Point<f64, Logical> {
        let mut best = pos;
        let mut best_d = f64::MAX;
        for output in self.space.outputs() {
            let Some(g) = self.space.output_geometry(output) else { continue };
            let g = g.to_f64();
            let x = pos.x.clamp(g.loc.x, g.loc.x + g.size.w - 1.0);
            let y = pos.y.clamp(g.loc.y, g.loc.y + g.size.h - 1.0);
            let d = (x - pos.x).powi(2) + (y - pos.y).powi(2);
            if d < best_d {
                best_d = d;
                best = (x, y).into();
            }
        }
        best
    }

    fn on_relative_motion<I: InputBackend>(&mut self, event: I::PointerMotionEvent) {
        let pointer = self.pointer.clone();
        let current = pointer.current_location();
        let under = self.under(current);
        let focus = match &under {
            Under::Surface(s, p) => Some((s.clone(), *p)),
            _ => None,
        };
        // A game or app that locked or confined the pointer.
        let mut locked = false;
        let mut confine_region = None;
        if let Some((surface, origin)) = pointer.current_focus().zip(focus.as_ref().map(|f| f.1)) {
            with_pointer_constraint(&surface, &pointer, |constraint| match constraint {
                Some(c) if c.is_active() => match &*c {
                    PointerConstraint::Locked(_) => locked = true,
                    PointerConstraint::Confined(confine) => confine_region = Some((confine.region().cloned(), origin)),
                },
                _ => {}
            });
        }
        pointer.relative_motion(
            self,
            focus.clone(),
            &RelativeMotionEvent { delta: event.delta(), delta_unaccel: event.delta_unaccel(), utime: event.time() },
        );
        if locked {
            pointer.frame(self);
            return;
        }
        let mut pos = self.clamp_to_outputs(current + event.delta());
        if let Some((region, origin)) = confine_region {
            let inside = |p: Point<f64, Logical>| match &region {
                Some(r) => r.contains((p - origin).to_i32_round()),
                None => focus.as_ref().map(|(s, _)| matches!(self.under(p), Under::Surface(ref o, _) if o == s)).unwrap_or(true),
            };
            if !inside(pos) {
                pos = current;
            }
        }
        self.pointer_motion(pos, event.time_msec());
    }

    fn on_absolute_motion<I: InputBackend>(&mut self, event: I::PointerMotionAbsoluteEvent) {
        // Absolute devices (a tablet, the VM's pointer, a nested window) span the
        // output they belong to: the one at the top left of the layout. (Not the
        // first in the space's list, which changes when a screen is turned off
        // and on again, so the pointer would jump to another screen.)
        let Some(geo) = top_left(self.space.outputs().filter_map(|o| self.space.output_geometry(o))) else { return };
        let pos = event.position_transformed(geo.size) + geo.loc.to_f64();
        self.pointer_motion(pos, event.time_msec());
    }

    fn on_button<I: InputBackend>(&mut self, event: I::PointerButtonEvent) {
        let serial = SERIAL_COUNTER.next_serial();
        let button = event.button_code();
        let state = event.state();
        let pointer = self.pointer.clone();
        let pos = pointer.current_location();
        let mods = self.seat.get_keyboard().map(|k| k.modifier_state()).unwrap_or_default();
        if state == ButtonState::Pressed {
            self.input.super_tap = false;
        }
        // Alt+Tab's panel showing: a click on a card goes to that window;
        // anywhere else does nothing while it is open.
        if self.switcher.as_ref().is_some_and(|s| s.shown) {
            if state == ButtonState::Pressed {
                if let Some(i) = crate::switcher::card_at(self, pos) {
                    if let Some(s) = self.switcher.as_mut() {
                        s.index = i;
                    }
                    crate::switcher::commit(self);
                }
            }
            return;
        }

        if state == ButtonState::Pressed && !pointer.is_grabbed() {
            let under = self.under(pos);
            let desktop = self.config.mode == ShellMode::Desktop;
            match &under {
                Under::Surface(surface, _) => {
                    if let Some(window) = self.toplevel_window_of(surface) {
                        shell::focus_window(self, &window, serial);
                        if desktop && mods.logo && (button == BTN_LEFT || button == BTN_RIGHT) {
                            // Super+drag: move or resize from anywhere in the window.
                            if button == BTN_LEFT {
                                self.start_move(&self.seat.clone(), &window, None);
                            } else {
                                let edges = nearest_edges(self, &window, pos);
                                self.start_resize(&self.seat.clone(), &window, edges, None);
                            }
                            return;
                        }
                    } else {
                        self.focus_layer_on_click(surface);
                    }
                }
                Under::TitleBar(window, p) => {
                    shell::focus_window(self, window, serial);
                    let b = button_at(window.geometry().size.w, *p);
                    WindowData::with(window, |d| d.pressed = b);
                    if b.is_none() && button == BTN_LEFT {
                        let now = Instant::now();
                        let double = self
                            .input
                            .last_title_click
                            .map(|(t, at)| now - t < Duration::from_millis(400) && (at - pos).x.abs() < 6.0 && (at - pos).y.abs() < 6.0)
                            .unwrap_or(false);
                        if double {
                            self.input.last_title_click = None;
                            let on = !shell::is_maximized(window);
                            shell::set_maximized(self, window, on);
                        } else {
                            self.input.last_title_click = Some((now, pos));
                            self.start_move(&self.seat.clone(), window, None);
                        }
                    }
                    self.queue_redraw_all();
                    return;
                }
                Under::Edge(window, edges) => {
                    shell::focus_window(self, window, serial);
                    if button == BTN_LEFT {
                        self.start_resize(&self.seat.clone(), window, *edges, None);
                    }
                    return;
                }
                Under::Nothing => {}
            }
        }

        if state == ButtonState::Released {
            // A title bar button acts on release, if the pointer is still on it.
            let pressed: Vec<(Window, Button)> = self
                .space
                .elements()
                .filter_map(|w| WindowData::with(w, |d| d.pressed.take()).map(|b| (w.clone(), b)))
                .collect();
            for (window, b) in pressed {
                let still = matches!(self.under(pos), Under::TitleBar(ref w, p) if *w == window && button_at(w.geometry().size.w, p) == Some(b));
                if still {
                    match b {
                        Button::Close => window.toplevel().unwrap().send_close(),
                        Button::Minimize => shell::minimize(self, &window),
                        Button::Maximize => {
                            let on = !shell::is_maximized(&window);
                            shell::set_maximized(self, &window, on);
                        }
                    }
                }
                self.queue_redraw_all();
            }
        }

        pointer.button(self, &ButtonEvent { button, state, serial, time: event.time_msec() });
        // A press on a panel: swap smithay's click grab for one that follows
        // the panel if it changes size while held (grabs::PanelClickGrab).
        if state == ButtonState::Pressed && pointer.with_grab(|_, g| g.is::<smithay::input::pointer::ClickGrab<Brasa>>()) == Some(true) {
            if let Some(start) = pointer.grab_start_data() {
                if start.focus.as_ref().is_some_and(|(s, _)| self.layer_origin(s).is_some()) {
                    pointer.set_grab(self, crate::grabs::PanelClickGrab { start_data: start }, serial, smithay::input::pointer::Focus::Keep);
                }
            }
        }
        pointer.frame(self);
    }

    /// Where a panel's surface is now, in global coordinates, if `surface` is
    /// one (the main surface of a layer-shell surface).
    pub fn layer_origin(&self, surface: &WlSurface) -> Option<Point<f64, Logical>> {
        self.space.outputs().find_map(|output| {
            let map = layer_map_for_output(output);
            let layer = map.layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)?;
            if layer.wl_surface() != surface {
                return None;
            }
            let geo = map.layer_geometry(layer)?;
            let out = self.space.output_geometry(output)?;
            Some((geo.loc + out.loc).to_f64())
        })
    }

    fn toplevel_window_of(&self, surface: &WlSurface) -> Option<Window> {
        let mut root = surface.clone();
        while let Some(parent) = smithay::wayland::compositor::get_parent(&root) {
            root = parent;
        }
        if let Some(w) = self.window_for_surface(&root) {
            return Some(w);
        }
        // A popup: find the window that owns it.
        let popup = self.popups.find_popup(&root)?;
        let top = smithay::desktop::find_popup_root_surface(&popup).ok()?;
        self.window_for_surface(&top)
    }

    /// Clicking a panel that accepts the keyboard on demand (a search field) focuses it.
    fn focus_layer_on_click(&mut self, surface: &WlSurface) {
        let Some(output) = self.output_for_layer(surface) else { return };
        let map = layer_map_for_output(&output);
        let Some(layer) = map.layer_for_surface(surface, WindowSurfaceType::ALL).cloned() else { return };
        drop(map);
        if layer.cached_state().keyboard_interactivity != KeyboardInteractivity::None {
            if let Some(keyboard) = self.seat.get_keyboard() {
                keyboard.set_focus(self, Some(layer.wl_surface().clone()), SERIAL_COUNTER.next_serial());
            }
        }
    }

    fn on_axis<I: InputBackend>(&mut self, event: I::PointerAxisEvent) {
        let source = event.source();
        let h = event.amount(Axis::Horizontal).unwrap_or_else(|| event.amount_v120(Axis::Horizontal).unwrap_or(0.0) * 15.0 / 120.0);
        let v = event.amount(Axis::Vertical).unwrap_or_else(|| event.amount_v120(Axis::Vertical).unwrap_or(0.0) * 15.0 / 120.0);
        let mut frame = AxisFrame::new(event.time_msec()).source(source);
        if h != 0.0 {
            frame = frame.value(Axis::Horizontal, h);
            if let Some(d) = event.amount_v120(Axis::Horizontal) {
                frame = frame.v120(Axis::Horizontal, d as i32);
            }
        }
        if v != 0.0 {
            frame = frame.value(Axis::Vertical, v);
            if let Some(d) = event.amount_v120(Axis::Vertical) {
                frame = frame.v120(Axis::Vertical, d as i32);
            }
        }
        if source == AxisSource::Finger {
            if event.amount(Axis::Horizontal) == Some(0.0) {
                frame = frame.stop(Axis::Horizontal);
            }
            if event.amount(Axis::Vertical) == Some(0.0) {
                frame = frame.stop(Axis::Vertical);
            }
        }
        let pointer = self.pointer.clone();
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}

fn shortcut(mods: &ModifiersState, sym: u32, latin: Option<u32>, kiosk: bool) -> Option<Action> {
    let key = latin.unwrap_or(sym);
    if sym == keysyms::KEY_XF86PowerOff {
        return Some(Action::PowerButton);
    }
    if mods.ctrl && mods.alt && (keysyms::KEY_XF86Switch_VT_1..=keysyms::KEY_XF86Switch_VT_12).contains(&sym) {
        return Some(Action::Vt((sym - keysyms::KEY_XF86Switch_VT_1 + 1) as i32));
    }
    if mods.ctrl && mods.alt && key == keysyms::KEY_BackSpace {
        return Some(Action::Quit);
    }
    // Volume keys, everywhere (they can't leave an app).
    match sym {
        keysyms::KEY_XF86AudioRaiseVolume => return Some(Action::Volume("up")),
        keysyms::KEY_XF86AudioLowerVolume => return Some(Action::Volume("down")),
        keysyms::KEY_XF86AudioMute => return Some(Action::Volume("mute")),
        keysyms::KEY_XF86AudioMicMute => return Some(Action::Volume("mic-mute")),
        _ => {}
    }
    if kiosk {
        // A kiosk shows one app; no window shortcuts that could escape it.
        return None;
    }
    if sym == keysyms::KEY_Print && !mods.ctrl && !mods.alt && !mods.logo {
        return Some(Action::Screenshot(mods.shift));
    }
    if mods.alt && !mods.ctrl && !mods.logo && key == keysyms::KEY_F4 {
        return Some(Action::Close);
    }
    if mods.alt && !mods.ctrl && !mods.logo && (key == keysyms::KEY_Tab || sym == keysyms::KEY_ISO_Left_Tab) {
        return Some(Action::Switch(mods.shift));
    }
    if !mods.logo || mods.ctrl || mods.alt {
        return None;
    }
    if mods.shift {
        return match key {
            keysyms::KEY_s | keysyms::KEY_S => Some(Action::Screenshot(false)),
            keysyms::KEY_Left => Some(Action::MoveScreen(false)),
            keysyms::KEY_Right => Some(Action::MoveScreen(true)),
            _ => None,
        };
    }
    match key {
        keysyms::KEY_Return | keysyms::KEY_KP_Enter => Some(Action::Terminal),
        keysyms::KEY_q | keysyms::KEY_Q => Some(Action::Close),
        keysyms::KEY_Tab => Some(Action::Cycle),
        keysyms::KEY_Up => Some(Action::Maximize),
        keysyms::KEY_Down => Some(Action::Restore),
        keysyms::KEY_f | keysyms::KEY_F => Some(Action::Fullscreen),
        keysyms::KEY_m | keysyms::KEY_M => Some(Action::Minimize),
        keysyms::KEY_l | keysyms::KEY_L => Some(Action::Lock),
        keysyms::KEY_v | keysyms::KEY_V => Some(Action::Clipboard),
        keysyms::KEY_e | keysyms::KEY_E => Some(Action::Files),
        keysyms::KEY_i | keysyms::KEY_I => Some(Action::Settings),
        keysyms::KEY_d | keysyms::KEY_D => Some(Action::ShowDesktop),
        keysyms::KEY_Left => Some(Action::SnapSide(false)),
        keysyms::KEY_Right => Some(Action::SnapSide(true)),
        _ => None,
    }
}

fn nearest_edges(state: &Brasa, window: &Window, pos: Point<f64, Logical>) -> ResizeEdge {
    let Some(geo) = state.space.element_geometry(window) else { return ResizeEdge::BOTTOM_RIGHT };
    let mut edges = ResizeEdge::empty();
    edges |= if pos.x < geo.loc.x as f64 + geo.size.w as f64 / 2.0 { ResizeEdge::LEFT } else { ResizeEdge::RIGHT };
    edges |= if pos.y < geo.loc.y as f64 + geo.size.h as f64 / 2.0 { ResizeEdge::TOP } else { ResizeEdge::BOTTOM };
    edges
}

fn edge_cursor(edges: ResizeEdge) -> CursorIcon {
    match edges {
        e if e == ResizeEdge::TOP_LEFT => CursorIcon::NwResize,
        e if e == ResizeEdge::TOP_RIGHT => CursorIcon::NeResize,
        e if e == ResizeEdge::BOTTOM_LEFT => CursorIcon::SwResize,
        e if e == ResizeEdge::BOTTOM_RIGHT => CursorIcon::SeResize,
        e if e == ResizeEdge::TOP => CursorIcon::NResize,
        e if e == ResizeEdge::BOTTOM => CursorIcon::SResize,
        e if e == ResizeEdge::LEFT => CursorIcon::WResize,
        _ => CursorIcon::EResize,
    }
}

/// The screen at the top left of the layout: leftmost, then topmost.
fn top_left(screens: impl Iterator<Item = smithay::utils::Rectangle<i32, Logical>>) -> Option<smithay::utils::Rectangle<i32, Logical>> {
    screens.min_by_key(|g| (g.loc.x, g.loc.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_input_follows_the_top_left_screen() {
        use smithay::utils::Rectangle;
        let right = Rectangle::<i32, Logical>::new((1280, 0).into(), (1280, 800).into());
        let left = Rectangle::<i32, Logical>::new((0, 0).into(), (1280, 800).into());
        // Whatever order the screens were turned on in.
        assert_eq!(top_left([right, left].into_iter()), Some(left));
        assert_eq!(top_left([left, right].into_iter()), Some(left));
        assert_eq!(top_left([right].into_iter()), Some(right));
        assert_eq!(top_left(std::iter::empty()), None);
    }

    fn mods(logo: bool, ctrl: bool, alt: bool) -> ModifiersState {
        ModifiersState { logo, ctrl, alt, ..Default::default() }
    }

    #[test]
    fn desktop_shortcuts() {
        assert_eq!(shortcut(&mods(true, false, false), keysyms::KEY_Return, None, false), Some(Action::Terminal));
        assert_eq!(shortcut(&mods(true, false, false), keysyms::KEY_q, None, false), Some(Action::Close));
        assert_eq!(shortcut(&mods(true, false, false), keysyms::KEY_m, None, false), Some(Action::Minimize));
        assert_eq!(shortcut(&mods(false, false, true), keysyms::KEY_F4, None, false), Some(Action::Close));
        assert_eq!(shortcut(&mods(false, false, false), keysyms::KEY_q, None, false), None);
        assert_eq!(shortcut(&mods(false, false, false), keysyms::KEY_Print, None, false), Some(Action::Screenshot(false)));
        assert_eq!(shortcut(&mods(true, false, false), keysyms::KEY_v, None, false), Some(Action::Clipboard));
        assert_eq!(shortcut(&mods(false, false, false), keysyms::KEY_XF86AudioRaiseVolume, None, false), Some(Action::Volume("up")));
        assert_eq!(shortcut(&mods(false, false, false), keysyms::KEY_XF86AudioMute, None, true), Some(Action::Volume("mute")));
    }

    #[test]
    fn kiosk_keeps_only_quit_and_console_switching() {
        assert_eq!(shortcut(&mods(true, false, false), keysyms::KEY_Return, None, true), None);
        assert_eq!(shortcut(&mods(false, false, true), keysyms::KEY_F4, None, true), None);
        assert_eq!(shortcut(&mods(false, true, true), keysyms::KEY_BackSpace, None, true), Some(Action::Quit));
        assert_eq!(shortcut(&mods(false, true, true), keysyms::KEY_XF86Switch_VT_2, None, true), Some(Action::Vt(2)));
    }

    #[test]
    fn shortcuts_follow_the_latin_key_on_other_layouts() {
        // On a non-Latin layout the q key produces another symbol; its Latin
        // equivalent still triggers the shortcut.
        assert_eq!(shortcut(&mods(true, false, false), 0x6ca, Some(keysyms::KEY_q), false), Some(Action::Close));
    }
}
