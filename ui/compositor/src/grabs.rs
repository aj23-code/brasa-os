//! Moving and resizing windows with the pointer. Adapted from Smithay's smallvil
//! example (MIT).

use std::cell::RefCell;

use smithay::{
    desktop::Window,
    input::pointer::{
        AxisFrame, ButtonEvent, GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent,
        GrabStartData as PointerGrabStartData, MotionEvent, PointerGrab, PointerHandle, PointerInnerHandle,
        RelativeMotionEvent,
    },
    reexports::{wayland_protocols::xdg::shell::server::xdg_toplevel, wayland_server::{protocol::wl_surface::WlSurface, Resource}},
    utils::{Logical, Point, Rectangle, Serial, Size},
    wayland::{compositor, shell::xdg::SurfaceCachedState},
};

use crate::state::Brasa;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;

/// The grab start for a window: the client's own click when it asked (serial
/// given), or the current pointer state for compositor-started moves.
pub fn grab_start(pointer: &PointerHandle<Brasa>, window: &Window, serial: Option<Serial>) -> Option<PointerGrabStartData<Brasa>> {
    match serial {
        Some(serial) => {
            if !pointer.has_grab(serial) {
                return None;
            }
            let start = pointer.grab_start_data()?;
            let (focus, _) = start.focus.as_ref()?;
            let surface = window.toplevel()?.wl_surface();
            if !focus.id().same_client_as(&surface.id()) {
                return None;
            }
            Some(start)
        }
        None => Some(PointerGrabStartData {
            focus: None,
            button: BTN_LEFT,
            location: pointer.current_location(),
        }),
    }
}

pub struct MoveSurfaceGrab {
    pub start_data: PointerGrabStartData<Brasa>,
    pub window: Window,
    pub initial_window_location: Point<i32, Logical>,
    /// Where the window goes if let go now: a screen edge's snap zone.
    pub snap: Option<crate::shell::Snap>,
}

macro_rules! forward_gestures {
    () => {
        fn relative_motion(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, focus: Option<(WlSurface, Point<f64, Logical>)>, event: &RelativeMotionEvent) {
            handle.relative_motion(data, focus, event);
        }
        fn axis(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, details: AxisFrame) {
            handle.axis(data, details)
        }
        fn frame(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>) {
            handle.frame(data);
        }
        fn gesture_swipe_begin(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureSwipeBeginEvent) {
            handle.gesture_swipe_begin(data, event)
        }
        fn gesture_swipe_update(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureSwipeUpdateEvent) {
            handle.gesture_swipe_update(data, event)
        }
        fn gesture_swipe_end(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureSwipeEndEvent) {
            handle.gesture_swipe_end(data, event)
        }
        fn gesture_pinch_begin(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GesturePinchBeginEvent) {
            handle.gesture_pinch_begin(data, event)
        }
        fn gesture_pinch_update(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GesturePinchUpdateEvent) {
            handle.gesture_pinch_update(data, event)
        }
        fn gesture_pinch_end(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GesturePinchEndEvent) {
            handle.gesture_pinch_end(data, event)
        }
        fn gesture_hold_begin(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureHoldBeginEvent) {
            handle.gesture_hold_begin(data, event)
        }
        fn gesture_hold_end(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureHoldEndEvent) {
            handle.gesture_hold_end(data, event)
        }
        fn start_data(&self) -> &PointerGrabStartData<Brasa> {
            &self.start_data
        }
    };
}

impl PointerGrab<Brasa> for MoveSurfaceGrab {
    fn motion(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, _focus: Option<(WlSurface, Point<f64, Logical>)>, event: &MotionEvent) {
        handle.motion(data, None, event);
        let delta = event.location - self.start_data.location;
        let mut new = (self.initial_window_location.to_f64() + delta).to_i32_round::<i32>();
        // Keep the title bar reachable: never above the top of the usable area.
        if let Some(area) = crate::shell::usable_area_at(data, event.location) {
            let top = area.loc.y + crate::shell::top_decoration_height(&self.window);
            new.y = new.y.max(top);
        }
        data.space.map_element(self.window.clone(), new, true);
        // Against a screen edge: show where the window would go.
        self.snap = crate::shell::snap_zone(data, event.location);
        data.snap_preview = self.snap.map(|s| (s.area, self.window.clone()));
        data.queue_redraw_all();
    }

    fn button(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &ButtonEvent) {
        handle.button(data, event);
        if !handle.current_pressed().contains(&self.start_data.button) {
            let snap = self.snap.take();
            handle.unset_grab(self, data, event.serial, event.time, true);
            if let Some(snap) = snap {
                crate::shell::snap(data, &self.window, snap);
            }
        }
    }

    fn unset(&mut self, data: &mut Brasa) {
        data.snap_preview = None;
        data.queue_redraw_all();
    }

    forward_gestures!();
}

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct ResizeEdge: u32 {
        const TOP          = 0b0001;
        const BOTTOM       = 0b0010;
        const LEFT         = 0b0100;
        const RIGHT        = 0b1000;
        const TOP_LEFT     = Self::TOP.bits() | Self::LEFT.bits();
        const BOTTOM_LEFT  = Self::BOTTOM.bits() | Self::LEFT.bits();
        const TOP_RIGHT    = Self::TOP.bits() | Self::RIGHT.bits();
        const BOTTOM_RIGHT = Self::BOTTOM.bits() | Self::RIGHT.bits();
    }
}

impl From<xdg_toplevel::ResizeEdge> for ResizeEdge {
    fn from(x: xdg_toplevel::ResizeEdge) -> Self {
        Self::from_bits(x as u32).unwrap_or(ResizeEdge::BOTTOM_RIGHT)
    }
}

pub struct ResizeSurfaceGrab {
    start_data: PointerGrabStartData<Brasa>,
    window: Window,
    edges: ResizeEdge,
    initial_rect: Rectangle<i32, Logical>,
    last_window_size: Size<i32, Logical>,
}

impl ResizeSurfaceGrab {
    pub fn start(start_data: PointerGrabStartData<Brasa>, window: Window, edges: ResizeEdge, initial_rect: Rectangle<i32, Logical>) -> Self {
        ResizeSurfaceState::with(window.toplevel().unwrap().wl_surface(), |state| {
            *state = ResizeSurfaceState::Resizing { edges, initial_rect };
        });
        Self { start_data, window, edges, initial_rect, last_window_size: initial_rect.size }
    }
}

impl PointerGrab<Brasa> for ResizeSurfaceGrab {
    fn motion(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, _focus: Option<(WlSurface, Point<f64, Logical>)>, event: &MotionEvent) {
        handle.motion(data, None, event);
        let mut delta = event.location - self.start_data.location;
        let mut w = self.initial_rect.size.w;
        let mut h = self.initial_rect.size.h;
        if self.edges.intersects(ResizeEdge::LEFT | ResizeEdge::RIGHT) {
            if self.edges.intersects(ResizeEdge::LEFT) {
                delta.x = -delta.x;
            }
            w = (self.initial_rect.size.w as f64 + delta.x) as i32;
        }
        if self.edges.intersects(ResizeEdge::TOP | ResizeEdge::BOTTOM) {
            if self.edges.intersects(ResizeEdge::TOP) {
                delta.y = -delta.y;
            }
            h = (self.initial_rect.size.h as f64 + delta.y) as i32;
        }
        let (min, max) = compositor::with_states(self.window.toplevel().unwrap().wl_surface(), |states| {
            let mut guard = states.cached_state.get::<SurfaceCachedState>();
            let d = guard.current();
            (d.min_size, d.max_size)
        });
        let max_w = if max.w == 0 { i32::MAX } else { max.w };
        let max_h = if max.h == 0 { i32::MAX } else { max.h };
        // Never smaller than a title bar's worth of buttons.
        self.last_window_size = Size::from((w.max(min.w.max(160)).min(max_w), h.max(min.h.max(60)).min(max_h)));
        let xdg = self.window.toplevel().unwrap();
        xdg.with_pending_state(|state| {
            state.states.set(xdg_toplevel::State::Resizing);
            state.size = Some(self.last_window_size);
        });
        xdg.send_pending_configure();
    }

    fn button(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &ButtonEvent) {
        handle.button(data, event);
        let pressed = handle.current_pressed();
        if !pressed.contains(&BTN_LEFT) && !pressed.contains(&BTN_RIGHT) {
            handle.unset_grab(self, data, event.serial, event.time, true);
            let xdg = self.window.toplevel().unwrap();
            xdg.with_pending_state(|state| {
                state.states.unset(xdg_toplevel::State::Resizing);
                state.size = Some(self.last_window_size);
            });
            xdg.send_pending_configure();
            ResizeSurfaceState::with(xdg.wl_surface(), |state| {
                *state = ResizeSurfaceState::WaitingForLastCommit { edges: self.edges, initial_rect: self.initial_rect };
            });
        }
    }

    fn unset(&mut self, _data: &mut Brasa) {}

    forward_gestures!();
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Default)]
enum ResizeSurfaceState {
    #[default]
    Idle,
    Resizing { edges: ResizeEdge, initial_rect: Rectangle<i32, Logical> },
    WaitingForLastCommit { edges: ResizeEdge, initial_rect: Rectangle<i32, Logical> },
}

impl ResizeSurfaceState {
    fn with<F: FnOnce(&mut Self) -> T, T>(surface: &WlSurface, cb: F) -> T {
        compositor::with_states(surface, |states| {
            states.data_map.insert_if_missing(RefCell::<Self>::default);
            cb(&mut states.data_map.get::<RefCell<Self>>().unwrap().borrow_mut())
        })
    }

    fn commit(&mut self) -> Option<(ResizeEdge, Rectangle<i32, Logical>)> {
        match *self {
            Self::Resizing { edges, initial_rect } => Some((edges, initial_rect)),
            Self::WaitingForLastCommit { edges, initial_rect } => {
                *self = Self::Idle;
                Some((edges, initial_rect))
            }
            Self::Idle => None,
        }
    }
}

/// When resizing from the top or left, the window must move as it shrinks or grows.
pub fn resize_commit(state: &mut Brasa, surface: &WlSurface) {
    let Some(window) = state.space.elements().find(|w| w.toplevel().map(|t| t.wl_surface() == surface).unwrap_or(false)).cloned() else {
        return;
    };
    let Some(mut loc) = state.space.element_location(&window) else { return };
    let geometry = window.geometry();
    let new: Point<Option<i32>, Logical> = ResizeSurfaceState::with(surface, |s| {
        s.commit()
            .and_then(|(edges, initial)| {
                edges.intersects(ResizeEdge::TOP_LEFT).then(|| {
                    let x = edges.intersects(ResizeEdge::LEFT).then_some(initial.loc.x + (initial.size.w - geometry.size.w));
                    let y = edges.intersects(ResizeEdge::TOP).then_some(initial.loc.y + (initial.size.h - geometry.size.h));
                    (x, y).into()
                })
            })
            .unwrap_or_default()
    });
    if let Some(x) = new.x {
        loc.x = x;
    }
    if let Some(y) = new.y {
        loc.y = y;
    }
    if new.x.is_some() || new.y.is_some() {
        state.space.map_element(window, loc, false);
    }
}

/// A held click on a panel (the dock, the bar). Smithay's own click grab keeps
/// sending the pointer relative to where the surface was when the button went
/// down; a panel that grows or shrinks meanwhile (the dock opening its window
/// previews, taller, under a held icon) then got positions off by the change,
/// so the icon froze and the release was missed. This one looks up where the
/// panel is now on every move. Otherwise the same as smithay's `ClickGrab`.
pub struct PanelClickGrab {
    pub start_data: PointerGrabStartData<Brasa>,
}

impl PointerGrab<Brasa> for PanelClickGrab {
    fn motion(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, _focus: Option<(WlSurface, Point<f64, Logical>)>, event: &MotionEvent) {
        let focus = self.start_data.focus.clone().map(|(surface, at)| {
            let now = data.layer_origin(&surface).unwrap_or(at);
            (surface, now)
        });
        handle.motion(data, focus, event);
    }

    fn relative_motion(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, focus: Option<(WlSurface, Point<f64, Logical>)>, event: &RelativeMotionEvent) {
        handle.relative_motion(data, focus, event);
    }

    fn button(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &ButtonEvent) {
        handle.button(data, event);
        if handle.current_pressed().is_empty() {
            handle.unset_grab(self, data, event.serial, event.time, false);
        }
    }

    fn axis(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, details: AxisFrame) {
        handle.axis(data, details);
    }

    fn frame(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureSwipeBeginEvent) {
        handle.gesture_swipe_begin(data, event);
    }

    fn gesture_swipe_update(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureSwipeUpdateEvent) {
        handle.gesture_swipe_update(data, event);
    }

    fn gesture_swipe_end(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureSwipeEndEvent) {
        handle.gesture_swipe_end(data, event);
    }

    fn gesture_pinch_begin(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GesturePinchBeginEvent) {
        handle.gesture_pinch_begin(data, event);
    }

    fn gesture_pinch_update(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GesturePinchUpdateEvent) {
        handle.gesture_pinch_update(data, event);
    }

    fn gesture_pinch_end(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GesturePinchEndEvent) {
        handle.gesture_pinch_end(data, event);
    }

    fn gesture_hold_begin(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureHoldBeginEvent) {
        handle.gesture_hold_begin(data, event);
    }

    fn gesture_hold_end(&mut self, data: &mut Brasa, handle: &mut PointerInnerHandle<'_, Brasa>, event: &GestureHoldEndEvent) {
        handle.gesture_hold_end(data, event);
    }

    fn start_data(&self) -> &PointerGrabStartData<Brasa> {
        &self.start_data
    }

    fn unset(&mut self, _data: &mut Brasa) {}
}
