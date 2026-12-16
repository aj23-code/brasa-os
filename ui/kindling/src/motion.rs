//! Kindling's motion: durations, curves, springs and the named transitions.
//!
//! Rules every Brasa surface follows (the tests below enforce the measurable ones):
//! - Only opacity, position, scale and blur animate; layout never does.
//! - Everything can be interrupted and reverses from where it is; nothing blocks input.
//! - Timing is in milliseconds, not frames: an animation takes the same time at
//!   60 Hz and 240 Hz, and a higher refresh rate simply draws more, smoother frames.
//! - Exits run at about 70% of the entrance time.
//! - In game mode the shell doesn't animate; only the overlay fades in.
//! - Reduce motion replaces movement with a short crossfade.
//!
//! The compositor (windows, workspaces, glass) and Kindling widgets (hover, press,
//! menus, panels, focus) both read these tokens. Widgets use iced's `Animation`
//! with [`Curve::easing`]; gesture-driven motion uses [`SpringState`].

use std::time::Duration;

use iced::animation::Easing;

/// Durations.
pub mod duration {
    use std::time::Duration;

    /// Button press.
    pub const MICRO: Duration = Duration::from_millis(90);
    /// Hover, focus ring appearing, short exits.
    pub const FAST: Duration = Duration::from_millis(140);
    /// Menus, popovers, window open.
    pub const BASE: Duration = Duration::from_millis(220);
    /// Notifications, workspace switch, minimise.
    pub const SLOW: Duration = Duration::from_millis(340);
    /// Launcher going full screen, entering couch mode. The longest any animation runs.
    pub const PAGE: Duration = Duration::from_millis(480);
    /// What every animation becomes with reduce motion on.
    pub const REDUCED: Duration = Duration::from_millis(140);
}

/// Slow motion, for looking at it (and catching it in screenshots): every
/// motion takes this many times longer. `BRASA_MOTION_SCALE=10`, or
/// `brasa.motion=10` on the kernel command line (the test VM).
pub fn slow() -> f32 {
    static SLOW: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *SLOW.get_or_init(|| {
        let from_env = std::env::var("BRASA_MOTION_SCALE").ok();
        let from_cmdline = std::fs::read_to_string("/proc/cmdline")
            .ok()
            .and_then(|c| c.split_whitespace().find_map(|w| w.strip_prefix("brasa.motion=").map(str::to_string)));
        from_env.or(from_cmdline).and_then(|v| v.parse::<f32>().ok()).filter(|v| *v >= 1.0).unwrap_or(1.0)
    })
}

/// Time since `started` as motion sees it (slowed down if asked).
pub fn since(started: std::time::Instant) -> Duration {
    started.elapsed().div_f32(slow())
}

/// The exit duration for an entrance: about 70% of it.
pub fn exit(enter: Duration) -> Duration {
    enter * 7 / 10
}

/// A damped spring, described the way SwiftUI does: `response` is the period of
/// the undamped oscillation in seconds, `damping` the damping ratio (1 = no overshoot).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub response: f32,
    pub damping: f32,
}

impl Spring {
    /// Control centre, popovers: quick, barely any overshoot.
    pub const SNAPPY: Spring = Spring { response: 0.28, damping: 0.86 };
    /// Press release, launcher focus jumps: a visible overshoot.
    pub const BOUNCY: Spring = Spring { response: 0.40, damping: 0.68 };
    /// Glass materialising, window moves: no overshoot.
    pub const SMOOTH: Spring = Spring { response: 0.42, damping: 1.0 };

    fn omega(self) -> f32 {
        2.0 * std::f32::consts::PI / self.response
    }

    /// Position at `t` seconds, going from 0 to 1 starting at rest.
    pub fn value(self, t: f32) -> f32 {
        let w0 = self.omega();
        let z = self.damping;
        if z >= 1.0 {
            1.0 - (-w0 * t).exp() * (1.0 + w0 * t)
        } else {
            let wd = w0 * (1.0 - z * z).sqrt();
            1.0 - (-z * w0 * t).exp() * ((wd * t).cos() + (z * w0 / wd) * (wd * t).sin())
        }
    }

    /// Time until the motion stays within 1% of its target: the visible length.
    pub fn settle(self) -> Duration {
        let w0 = self.omega();
        let z = self.damping.min(1.0);
        let mut t = 0.0_f32;
        // Envelope of the oscillation (critically damped: (1 + w0 t) e^(-w0 t)).
        while t < 5.0 {
            let envelope = if self.damping >= 1.0 {
                (1.0 + w0 * t) * (-w0 * t).exp()
            } else {
                (-z * w0 * t).exp() / (1.0 - z * z).sqrt()
            };
            if envelope < 0.01 {
                break;
            }
            t += 0.001;
        }
        Duration::from_secs_f32(t)
    }

    /// Position at a fraction (0..1) of the settle time, for use as an easing curve.
    pub fn at_progress(self, p: f32) -> f32 {
        if p >= 1.0 {
            return 1.0;
        }
        self.value(p.max(0.0) * self.settle().as_secs_f32())
    }
}

fn snappy(p: f32) -> f32 {
    Spring::SNAPPY.at_progress(p)
}
fn bouncy(p: f32) -> f32 {
    Spring::BOUNCY.at_progress(p)
}
fn smooth(p: f32) -> f32 {
    Spring::SMOOTH.at_progress(p)
}

/// How a value moves over its duration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// Arriving: decelerates into place.
    Out,
    /// Leaving: accelerates away.
    In,
    /// Moving between two on-screen places.
    InOut,
    /// Reduce motion crossfades.
    Linear,
    Spring(Spring),
}

impl Curve {
    /// The iced easing for this curve. Spring presets map to their own curves;
    /// any other spring falls back to a cubic ease-out.
    pub fn easing(self) -> Easing {
        match self {
            Curve::Out => Easing::EaseOutCubic,
            Curve::In => Easing::EaseInCubic,
            Curve::InOut => Easing::EaseInOutCubic,
            Curve::Linear => Easing::Linear,
            Curve::Spring(s) if s == Spring::SNAPPY => Easing::Custom(snappy),
            Curve::Spring(s) if s == Spring::BOUNCY => Easing::Custom(bouncy),
            Curve::Spring(s) if s == Spring::SMOOTH => Easing::Custom(smooth),
            Curve::Spring(_) => Easing::EaseOutCubic,
        }
    }
}

/// A named transition: how something enters and leaves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub enter: Duration,
    pub curve: Curve,
    /// Scale it grows from (1.0 = none).
    pub from_scale: f32,
    /// Offset it slides in from, in desk px.
    pub from_offset: (f32, f32),
}

impl Transition {
    /// Exit duration (about 70% of the entrance).
    pub fn exit(&self) -> Duration {
        exit(self.enter)
    }

    /// The same transition with reduce motion on: a short crossfade in place.
    pub fn reduced(&self) -> Transition {
        Transition {
            enter: duration::REDUCED,
            curve: Curve::Linear,
            from_scale: 1.0,
            from_offset: (0.0, 0.0),
        }
    }

    /// This transition, or its reduced form.
    pub fn with_reduce_motion(&self, reduce: bool) -> Transition {
        if reduce { self.reduced() } else { *self }
    }
}

/// The transitions Brasa uses.
pub mod transition {
    use super::{duration, Curve, Spring, Transition};

    /// Menu bar menus: fade and a 6 px drop.
    pub const MENU: Transition = Transition { enter: duration::BASE, curve: Curve::Out, from_scale: 1.0, from_offset: (0.0, -6.0) };
    /// Control centre and popovers: grow from their button.
    pub const POPOVER: Transition = Transition { enter: duration::BASE, curve: Curve::Spring(Spring::SNAPPY), from_scale: 0.94, from_offset: (0.0, 0.0) };
    /// A window opening (compositor).
    pub const WINDOW_OPEN: Transition = Transition { enter: duration::BASE, curve: Curve::Out, from_scale: 0.92, from_offset: (0.0, 0.0) };
    /// A notification sliding in from the right edge.
    pub const NOTIFICATION: Transition = Transition { enter: duration::SLOW, curve: Curve::Spring(Spring::SNAPPY), from_scale: 1.0, from_offset: (240.0, 0.0) };
    /// Switching workspaces (compositor; follows the trackpad when swiped).
    pub const WORKSPACE: Transition = Transition { enter: duration::SLOW, curve: Curve::InOut, from_scale: 1.0, from_offset: (0.0, 0.0) };
    /// Glass appearing: blur grows from zero (compositor).
    pub const GLASS: Transition = Transition { enter: duration::SLOW, curve: Curve::Spring(Spring::SMOOTH), from_scale: 1.0, from_offset: (0.0, 0.0) };
    /// Launcher going full screen, entering couch mode.
    pub const PAGE: Transition = Transition { enter: duration::PAGE, curve: Curve::Out, from_scale: 0.96, from_offset: (0.0, 0.0) };
    /// The in-game overlay: a fade only, so nothing moves over the game.
    pub const OVERLAY: Transition = Transition { enter: duration::FAST, curve: Curve::Out, from_scale: 1.0, from_offset: (0.0, 0.0) };

    pub const ALL: [Transition; 8] = [MENU, POPOVER, WINDOW_OPEN, NOTIFICATION, WORKSPACE, GLASS, PAGE, OVERLAY];
}

/// Press feedback: scale down over `duration::MICRO`, spring back with `Spring::BOUNCY`.
pub const PRESS_SCALE: f32 = 0.97;

/// A spring that keeps its velocity when its target changes, for motion that
/// follows a gesture (trackpad swipes between workspaces, flicks).
#[derive(Clone, Copy, Debug)]
pub struct SpringState {
    pub spring: Spring,
    pub position: f32,
    pub velocity: f32,
    pub target: f32,
}

impl SpringState {
    pub fn new(spring: Spring, position: f32) -> Self {
        Self { spring, position, velocity: 0.0, target: position }
    }

    /// Advances by `dt` seconds (any frame rate; sub-stepped for stability).
    pub fn step(&mut self, dt: f32) {
        let w0 = self.spring.omega();
        let stiffness = w0 * w0;
        let friction = 2.0 * self.spring.damping * w0;
        let steps = (dt / 0.001).ceil().max(1.0) as u32;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let accel = -stiffness * (self.position - self.target) - friction * self.velocity;
            self.velocity += accel * h;
            self.position += self.velocity * h;
        }
    }

    /// True once it is within `epsilon` of the target and nearly still.
    pub fn is_settled(&self, epsilon: f32) -> bool {
        (self.position - self.target).abs() < epsilon && self.velocity.abs() < epsilon * 10.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exits_are_faster_than_entrances() {
        for t in transition::ALL {
            assert!(t.exit() < t.enter, "{t:?}");
        }
    }

    #[test]
    fn nothing_runs_longer_than_a_page() {
        for t in transition::ALL {
            assert!(t.enter <= duration::PAGE, "{t:?}");
            if let Curve::Spring(s) = t.curve {
                assert!(s.settle() <= duration::PAGE, "{s:?} settles in {:?}", s.settle());
            }
        }
        for s in [Spring::SNAPPY, Spring::BOUNCY, Spring::SMOOTH] {
            assert!(s.settle() <= duration::PAGE, "{s:?} settles in {:?}", s.settle());
        }
    }

    #[test]
    fn reduce_motion_is_a_short_crossfade() {
        for t in transition::ALL {
            let r = t.reduced();
            assert!(r.enter <= Duration::from_millis(140));
            assert_eq!(r.curve, Curve::Linear);
            assert_eq!(r.from_scale, 1.0);
            assert_eq!(r.from_offset, (0.0, 0.0));
        }
    }

    #[test]
    fn spring_curves_start_and_end_in_place() {
        for s in [Spring::SNAPPY, Spring::BOUNCY, Spring::SMOOTH] {
            assert!(s.at_progress(0.0).abs() < 1e-4);
            assert_eq!(s.at_progress(1.0), 1.0);
            assert!((s.at_progress(0.999) - 1.0).abs() < 0.02, "{s:?} jumps at the end");
        }
        // Smooth never overshoots; bouncy does.
        let peak = |s: Spring| (0..=1000).map(|i| s.at_progress(i as f32 / 1000.0)).fold(0.0_f32, f32::max);
        assert!(peak(Spring::SMOOTH) <= 1.0001);
        assert!(peak(Spring::BOUNCY) > 1.02);
    }

    #[test]
    fn gesture_spring_keeps_velocity_and_settles_at_any_frame_rate() {
        for hz in [60.0_f32, 144.0, 240.0] {
            let mut s = SpringState::new(Spring::SNAPPY, 0.0);
            s.velocity = 4.0; // a flick
            s.target = 1.0;
            let mut t = 0.0;
            while !s.is_settled(0.001) && t < 2.0 {
                s.step(1.0 / hz);
                t += 1.0 / hz;
            }
            assert!(s.is_settled(0.001), "{hz} Hz never settled");
            assert!(t < 1.0, "{hz} Hz took {t}s");
        }
    }
}
