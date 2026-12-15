//! The picture on a canvas: drawn at a zoom and offset the window keeps, with
//! the wheel zooming around the pointer, dragging to pan and a double-click
//! switching between fitting the window and actual size.
//!
//! The zoom and pan maths are plain functions ([`View`]) so they can be tested
//! without a window.

use std::time::{Duration, Instant};

use iced::advanced::image as raster;
use iced::mouse::{self, Button, ScrollDelta};
use iced::widget::canvas::{Action, Event, Frame, Geometry, Program};
use iced::widget::image::Handle;
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector};

/// Smallest and largest zoom: 2% and 3200%.
pub const MIN_SCALE: f32 = 0.02;
pub const MAX_SCALE: f32 = 32.0;
/// One wheel notch or button press zooms by this much.
pub const STEP: f32 = 1.25;

/// How a picture sits in its view: the picture's size in pixels, the view's
/// size, the zoom (screen pixels per picture pixel) and how far the
/// picture's centre is from the view's centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub picture: Size,
    pub area: Size,
    pub scale: f32,
    pub offset: Vector,
}

/// The zoom that fits the whole picture in the view, never enlarging a small
/// one (it shows at actual size, as most viewers do).
pub fn fit_scale(picture: Size, area: Size) -> f32 {
    if picture.width <= 0.0 || picture.height <= 0.0 || area.width <= 0.0 || area.height <= 0.0 {
        return 1.0;
    }
    (area.width / picture.width).min(area.height / picture.height).min(1.0)
}

impl View {
    /// Zoom to `scale`, keeping the point `anchor` (relative to the view's
    /// centre) over the same spot of the picture.
    pub fn zoom_to(self, scale: f32, anchor: Vector) -> View {
        let scale = scale.clamp(MIN_SCALE, MAX_SCALE);
        let ratio = scale / self.scale;
        let offset = anchor - (anchor - self.offset) * ratio;
        View { scale, offset, ..self }.clamped()
    }

    /// Move the picture by `delta` screen pixels.
    pub fn pan(self, delta: Vector) -> View {
        View { offset: self.offset + delta, ..self }.clamped()
    }

    /// Keep the picture from leaving the view: centred along a side where it
    /// is smaller than the view, its edges no further in than the view's
    /// where it is larger.
    pub fn clamped(self) -> View {
        let shown = Size::new(self.picture.width * self.scale, self.picture.height * self.scale);
        let limit = |picture: f32, area: f32, offset: f32| {
            if picture <= area {
                0.0
            } else {
                let room = (picture - area) / 2.0;
                offset.clamp(-room, room)
            }
        };
        View {
            offset: Vector::new(limit(shown.width, self.area.width, self.offset.x), limit(shown.height, self.area.height, self.offset.y)),
            ..self
        }
    }

    /// Bigger than the view along either side, so there is something to pan.
    pub fn can_pan(&self) -> bool {
        self.picture.width * self.scale > self.area.width + 0.5 || self.picture.height * self.scale > self.area.height + 0.5
    }

    /// Where the picture is drawn, in the view's own coordinates.
    pub fn bounds(&self) -> Rectangle {
        let size = Size::new(self.picture.width * self.scale, self.picture.height * self.scale);
        let centre = Point::new(self.area.width / 2.0 + self.offset.x, self.area.height / 2.0 + self.offset.y);
        Rectangle::new(Point::new(centre.x - size.width / 2.0, centre.y - size.height / 2.0), size)
    }
}

/// What the canvas tells the window.
#[derive(Clone, Debug)]
pub enum Input {
    /// The view's size changed.
    Area(Size),
    /// Zoom by a factor around a point (relative to the view's centre).
    ZoomAt(f32, Vector),
    /// Dragged by this much.
    Pan(Vector),
    /// Double-clicked here (relative to the view's centre).
    Toggle(Vector),
}

/// The canvas program: what to draw comes from the window each frame.
pub struct Picture {
    pub handle: Handle,
    pub view: View,
    pub background: Color,
}

#[derive(Default)]
pub struct State {
    area: Size,
    drag: Option<Point>,
    last_click: Option<(Instant, Point)>,
}

const DOUBLE_CLICK: Duration = Duration::from_millis(400);

impl<M> Program<M> for Picture
where
    M: From<Input>,
{
    type State = State;

    fn update(&self, state: &mut State, event: &Event, bounds: Rectangle, cursor: mouse::Cursor) -> Option<Action<M>> {
        if bounds.size() != state.area {
            state.area = bounds.size();
            return Some(Action::publish(Input::Area(bounds.size()).into()));
        }
        let centre = bounds.center();
        match event {
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let at = cursor.position_over(bounds)?;
                let notches = match delta {
                    ScrollDelta::Lines { y, .. } => *y,
                    ScrollDelta::Pixels { y, .. } => *y / 60.0,
                };
                if notches == 0.0 {
                    return None;
                }
                Some(Action::publish(Input::ZoomAt(STEP.powf(notches), at - centre).into()).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let at = cursor.position_over(bounds)?;
                let now = Instant::now();
                if let Some((when, previous)) = state.last_click.take() {
                    if now.duration_since(when) < DOUBLE_CLICK && previous.distance(at) < 8.0 {
                        state.drag = None;
                        return Some(Action::publish(Input::Toggle(at - centre).into()).and_capture());
                    }
                }
                state.last_click = Some((now, at));
                state.drag = Some(at);
                Some(Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let previous = state.drag?;
                state.drag = Some(*position);
                Some(Action::publish(Input::Pan(*position - previous).into()).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => state.drag.take().map(|_| Action::capture()),
            _ => None,
        }
    }

    fn draw(&self, _state: &State, renderer: &Renderer, _theme: &Theme, bounds: Rectangle, _cursor: mouse::Cursor) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.fill_rectangle(Point::ORIGIN, bounds.size(), self.background);
        let view = View { area: bounds.size(), ..self.view };
        // Close up, show the picture's pixels as they are rather than blurred.
        let filter = if view.scale >= 3.0 { raster::FilterMethod::Nearest } else { raster::FilterMethod::Linear };
        let mut image = raster::Image::new(self.handle.clone());
        image.filter_method = filter;
        frame.draw_image(view.bounds(), image);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, state: &State, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Interaction {
        let view = View { area: bounds.size(), ..self.view };
        match (state.drag.is_some(), view.can_pan() && cursor.is_over(bounds)) {
            (true, _) => mouse::Interaction::Grabbing,
            (false, true) => mouse::Interaction::Grab,
            _ => mouse::Interaction::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(scale: f32) -> View {
        View { picture: Size::new(4000.0, 3000.0), area: Size::new(800.0, 600.0), scale, offset: Vector::ZERO }
    }

    #[test]
    fn big_pictures_fit_small_ones_stay_actual_size() {
        assert_eq!(fit_scale(Size::new(4000.0, 3000.0), Size::new(800.0, 600.0)), 0.2);
        assert_eq!(fit_scale(Size::new(1000.0, 500.0), Size::new(800.0, 600.0)), 0.8);
        assert_eq!(fit_scale(Size::new(100.0, 100.0), Size::new(800.0, 600.0)), 1.0);
        assert_eq!(fit_scale(Size::new(0.0, 0.0), Size::new(800.0, 600.0)), 1.0);
    }

    #[test]
    fn zooming_keeps_the_spot_under_the_pointer() {
        let before = view(0.5);
        let anchor = Vector::new(100.0, -50.0);
        // The picture point under the anchor, in picture pixels from its centre.
        let spot = |v: View| (anchor - v.offset) * (1.0 / v.scale);
        let after = before.zoom_to(1.0, anchor);
        let (a, b) = (spot(before), spot(after));
        assert!((a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01, "{a:?} {b:?}");
        assert_eq!(after.scale, 1.0);
    }

    #[test]
    fn zoom_is_limited() {
        assert_eq!(view(1.0).zoom_to(1000.0, Vector::ZERO).scale, MAX_SCALE);
        assert_eq!(view(1.0).zoom_to(0.0001, Vector::ZERO).scale, MIN_SCALE);
    }

    #[test]
    fn panning_stops_at_the_edges_and_small_pictures_stay_centred() {
        // 4000 x 3000 at 100% in 800 x 600: room of 1600 and 1200 each way.
        let moved = view(1.0).pan(Vector::new(5000.0, -5000.0));
        assert_eq!(moved.offset, Vector::new(1600.0, -1200.0));
        let small = view(0.1).pan(Vector::new(50.0, 50.0));
        assert_eq!(small.offset, Vector::ZERO);
        assert!(!view(0.2).can_pan());
        assert!(view(0.3).can_pan());
    }

    #[test]
    fn drawn_centred() {
        let b = view(0.1).bounds();
        assert_eq!(b, Rectangle::new(Point::new(200.0, 150.0), Size::new(400.0, 300.0)));
    }
}
