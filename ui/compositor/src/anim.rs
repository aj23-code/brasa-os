//! Window motion, on Kindling's motion tokens (`kindling::motion`):
//!
//! - opening: a springy zoom from 70% while it fades in;
//! - closing: a quick fade (of a picture taken as the app lets go, since its
//!   surfaces are gone by then);
//! - minimising: shrinking into the dock, and growing back out on restore;
//! - maximising and restoring: a spring between the old and new places.
//!
//! A window's motion is a rectangle to draw its frame (title bar and all)
//! into, and how solid it is, changing over time; the renderer scales and
//! moves the window's pieces to fit.

use std::time::{Duration, Instant};

use kindling::motion::{duration, exit, since, Curve, Spring};
use smithay::backend::renderer::gles::GlesTexture;
use smithay::utils::{Logical, Rectangle};

/// What a window is doing.
#[derive(Clone, Copy, Debug)]
pub enum Kind {
    Open,
    /// Shrinking into the dock (`to`, a rectangle there).
    Minimize { to: Rectangle<f64, Logical> },
    /// Growing back out of the dock.
    Restore { from: Rectangle<f64, Logical> },
    /// Maximised or restored: from where its frame was.
    Resize { from: Rectangle<f64, Logical> },
}

#[derive(Clone, Copy, Debug)]
pub struct WindowAnim {
    pub kind: Kind,
    pub started: Instant,
}

/// The opening zoom starts this small.
const OPEN_FROM: f32 = 0.7;
const OPEN_SPRING: Spring = Spring::BOUNCY;
const RESIZE_SPRING: Spring = Spring::SNAPPY;
/// Minimising takes a little longer than a menu, so the eye follows it.
const MINIMIZE: Duration = duration::SLOW;
const RESTORE: Duration = duration::BASE;

impl WindowAnim {
    pub fn new(kind: Kind) -> Self {
        Self { kind, started: Instant::now() }
    }

    fn length(&self) -> Duration {
        match self.kind {
            Kind::Open => OPEN_SPRING.settle(),
            Kind::Minimize { .. } => MINIMIZE,
            Kind::Restore { .. } => RESTORE,
            Kind::Resize { .. } => RESIZE_SPRING.settle(),
        }
    }

    pub fn done(&self) -> bool {
        since(self.started) >= self.length()
    }

    fn t(&self) -> f32 {
        (since(self.started).as_secs_f32() / self.length().as_secs_f32().max(1e-3)).clamp(0.0, 1.0)
    }

    /// Where to draw a frame whose own place is `frame`, and how solid.
    pub fn present(&self, frame: Rectangle<f64, Logical>) -> (Rectangle<f64, Logical>, f32) {
        let t = self.t();
        match self.kind {
            Kind::Open => {
                let p = OPEN_SPRING.at_progress(t);
                let s = (OPEN_FROM + (1.0 - OPEN_FROM) * p) as f64;
                let alpha = (since(self.started).as_secs_f32() / duration::FAST.as_secs_f32()).min(1.0);
                (scaled_about_centre(frame, s), alpha)
            }
            Kind::Minimize { to } => {
                let p = Curve::InOut.easing().value(t);
                (lerp(frame, to, p as f64), 1.0 - 0.7 * p)
            }
            Kind::Restore { from } => {
                let p = Curve::Out.easing().value(t);
                (lerp(from, frame, p as f64), 0.3 + 0.7 * p)
            }
            Kind::Resize { from } => {
                let p = RESIZE_SPRING.at_progress(t);
                (lerp(from, frame, p as f64), 1.0)
            }
        }
    }
}

/// A closed window fading out: a picture of its last frame.
pub struct Closing {
    pub texture: GlesTexture,
    /// Its frame in the global layout, and the scale the picture was taken at.
    pub frame: Rectangle<f64, Logical>,
    pub scale: i32,
    pub started: Instant,
    pub id: smithay::backend::renderer::element::Id,
}

/// The quick fade.
pub fn close_length() -> Duration {
    exit(duration::FAST)
}

impl Closing {
    pub fn alpha(&self) -> f32 {
        let t = (since(self.started).as_secs_f32() / close_length().as_secs_f32()).clamp(0.0, 1.0);
        1.0 - Curve::In.easing().value(t)
    }

    pub fn done(&self) -> bool {
        since(self.started) >= close_length()
    }
}

pub fn lerp(a: Rectangle<f64, Logical>, b: Rectangle<f64, Logical>, p: f64) -> Rectangle<f64, Logical> {
    let l = |x: f64, y: f64| x + (y - x) * p;
    Rectangle::new(
        (l(a.loc.x, b.loc.x), l(a.loc.y, b.loc.y)).into(),
        (l(a.size.w, b.size.w).max(1.0), l(a.size.h, b.size.h).max(1.0)).into(),
    )
}

pub fn scaled_about_centre(r: Rectangle<f64, Logical>, s: f64) -> Rectangle<f64, Logical> {
    let (w, h) = (r.size.w * s, r.size.h * s);
    Rectangle::new((r.loc.x + (r.size.w - w) / 2.0, r.loc.y + (r.size.h - h) / 2.0).into(), (w, h).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rectangle<f64, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn motion_ends_in_place() {
        let frame = rect(100.0, 100.0, 400.0, 300.0);
        let mut a = WindowAnim::new(Kind::Resize { from: rect(0.0, 0.0, 800.0, 600.0) });
        a.started -= Duration::from_secs(2);
        let (at, alpha) = a.present(frame);
        assert!((at.loc.x - 100.0).abs() < 0.5 && (at.size.w - 400.0).abs() < 0.5);
        assert_eq!(alpha, 1.0);
        let mut o = WindowAnim::new(Kind::Open);
        o.started -= Duration::from_secs(2);
        let (at, alpha) = o.present(frame);
        assert!((at.size.w - 400.0).abs() < 0.5);
        assert_eq!(alpha, 1.0);
    }

    #[test]
    fn opening_starts_small_and_clear() {
        let o = WindowAnim::new(Kind::Open);
        let (at, alpha) = o.present(rect(0.0, 0.0, 100.0, 100.0));
        assert!(at.size.w < 75.0);
        assert!(alpha < 0.2);
    }

    #[test]
    fn helpers() {
        let r = scaled_about_centre(rect(0.0, 0.0, 100.0, 50.0), 0.5);
        assert_eq!((r.loc.x, r.loc.y, r.size.w, r.size.h), (25.0, 12.5, 50.0, 25.0));
        let m = lerp(rect(0.0, 0.0, 100.0, 100.0), rect(100.0, 100.0, 0.0, 0.0), 0.5);
        assert_eq!((m.loc.x, m.size.w), (50.0, 50.0));
    }
}

/// Drop finished motion; true while any is still running (then the screens
/// are drawn again next frame).
pub fn tick(state: &mut crate::state::Brasa) -> bool {
    state.closing.retain(|c| !c.done());
    let mut running = !state.closing.is_empty();
    for window in state.space.elements().chain(state.minimized.iter()) {
        crate::shell::WindowData::with(window, |d| {
            if d.anim.is_some_and(|a| a.done()) {
                d.anim = None;
            }
            running |= d.anim.is_some();
        });
    }
    running
}
