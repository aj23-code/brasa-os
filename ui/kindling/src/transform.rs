//! Scale and move a piece of interface without changing its layout, for
//! motion: a menu growing from its button, an icon sliding to its new place,
//! the app menu's icons rising in. (iced's own `float` only grows things.)
//!
//! The content keeps its place in the layout; it is drawn scaled about its
//! centre and moved by an offset, and the pointer is mapped back the same
//! way, so it stays clickable while it moves.

use iced::advanced::layout::{self, Layout};
use iced::advanced::renderer;
use iced::advanced::widget::{tree, Operation, Tree, Widget};
use iced::advanced::{mouse, overlay, Clipboard, Shell};
use iced::{Element, Event, Length, Point, Rectangle, Size, Transformation, Vector};

pub struct Transform<'a, M, T, R> {
    content: Element<'a, M, T, R>,
    scale: f32,
    offset: Vector,
}

/// Wrap `content` to scale and move it (identity until told otherwise).
pub fn transform<'a, M, T, R>(content: impl Into<Element<'a, M, T, R>>) -> Transform<'a, M, T, R> {
    Transform { content: content.into(), scale: 1.0, offset: Vector::ZERO }
}

impl<'a, M, T, R> Transform<'a, M, T, R> {
    /// Size relative to its place (1 = as laid out), about its centre.
    pub fn scale(mut self, scale: f32) -> Self {
        self.scale = scale;
        self
    }

    /// How far it is moved from its place, in logical px.
    pub fn offset(mut self, x: f32, y: f32) -> Self {
        self.offset = Vector::new(x, y);
        self
    }

    fn is_identity(&self) -> bool {
        self.scale == 1.0 && self.offset == Vector::ZERO
    }

    fn transformation(&self, bounds: Rectangle) -> Transformation {
        let c = bounds.center();
        Transformation::translate(c.x + self.offset.x, c.y + self.offset.y)
            * Transformation::scale(self.scale)
            * Transformation::translate(-c.x, -c.y)
    }

    /// The pointer as the content sees it (mapped back through the transform).
    fn cursor(&self, bounds: Rectangle, cursor: mouse::Cursor) -> mouse::Cursor {
        if self.is_identity() {
            return cursor;
        }
        match cursor.position() {
            Some(p) => {
                let c = bounds.center();
                let s = if self.scale.abs() < 1e-3 { 1e-3 } else { self.scale };
                let x = (p.x - self.offset.x - c.x) / s + c.x;
                let y = (p.y - self.offset.y - c.y) / s + c.y;
                mouse::Cursor::Available(Point::new(x, y))
            }
            None => cursor,
        }
    }
}

impl<'a, M, T, R> Widget<M, T, R> for Transform<'a, M, T, R>
where
    R: renderer::Renderer,
{
    fn tag(&self) -> tree::Tag {
        self.content.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.content.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.content.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.content.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &R, limits: &layout::Limits) -> layout::Node {
        self.content.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &R, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &R,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, M>,
        viewport: &Rectangle,
    ) {
        let cursor = self.cursor(layout.bounds(), cursor);
        self.content.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &R,
    ) -> mouse::Interaction {
        let cursor = self.cursor(layout.bounds(), cursor);
        self.content.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut R,
        theme: &T,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if self.is_identity() {
            self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let bounds = layout.bounds();
        let cursor = self.cursor(bounds, cursor);
        renderer.with_transformation(self.transformation(bounds), |renderer| {
            self.content.as_widget().draw(tree, renderer, theme, style, layout, cursor, viewport);
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &R,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, M, T, R>> {
        self.content.as_widget_mut().overlay(tree, layout, renderer, viewport, translation)
    }
}

impl<'a, M: 'a, T: 'a, R: renderer::Renderer + 'a> From<Transform<'a, M, T, R>> for Element<'a, M, T, R> {
    fn from(t: Transform<'a, M, T, R>) -> Self {
        Element::new(t)
    }
}

/// A value easing towards its target over time, for one-off entrances
/// (`progress` 0 → 1 along a Kindling curve).
#[derive(Clone, Copy, Debug)]
pub struct Entrance {
    started: std::time::Instant,
    duration: std::time::Duration,
    curve: crate::motion::Curve,
}

impl Entrance {
    pub fn start(duration: std::time::Duration, curve: crate::motion::Curve) -> Self {
        Self { started: std::time::Instant::now(), duration, curve }
    }

    /// Where it is (0 at the start, 1 once arrived; a spring may overshoot),
    /// `delay` after starting.
    pub fn progress_after(&self, delay: std::time::Duration) -> f32 {
        let t = crate::motion::since(self.started).saturating_sub(delay).as_secs_f32() / self.duration.as_secs_f32().max(1e-3);
        let t = t.clamp(0.0, 1.0);
        match self.curve {
            crate::motion::Curve::Spring(s) => s.at_progress(t),
            other => other.easing().value(t),
        }
    }

    /// How long since it started.
    pub fn started_ago(&self) -> std::time::Duration {
        crate::motion::since(self.started)
    }

    pub fn progress(&self) -> f32 {
        self.progress_after(std::time::Duration::ZERO)
    }

    /// Still moving, counting a `tail` of delays after it (staggered items).
    pub fn running(&self, tail: std::time::Duration) -> bool {
        crate::motion::since(self.started) < self.duration + tail
    }
}
