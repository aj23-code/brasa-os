//! Brasa's look for what the compositor draws itself, taken from Kindling's tokens
//! so windows, title bars and shadows match the bar, dock and apps.
//!
//! Rules carried over from Kindling: no decorative outlines (surfaces read by tint
//! and shadow alone), dark and light themes, colours only from tokens.

use kindling::metrics::radius;
use kindling::tokens::{Mode, Palette};

/// A colour as straight (not premultiplied) RGBA floats.
pub type Rgba = [f32; 4];

pub fn rgba(c: iced::Color) -> Rgba {
    [c.r, c.g, c.b, c.a]
}

/// Premultiplied RGBA, as the GL renderer expects for clear colours and solids.
pub fn premul(c: Rgba) -> Rgba {
    [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]
}

/// Everything the compositor draws, resolved for one theme.
#[derive(Clone, Debug)]
pub struct Theme {
    pub mode: Mode,
    /// Behind everything when no wallpaper is set: Kindling's base surface.
    pub background: Rgba,
    /// Title bar fill for the focused and unfocused window.
    pub titlebar: Rgba,
    pub titlebar_inactive: Rgba,
    pub title_text: Rgba,
    pub title_text_inactive: Rgba,
    /// Window button glyphs, their hover tint, and the close button's hover fill.
    pub button_icon: Rgba,
    pub button_hover: Rgba,
    pub button_pressed: Rgba,
    pub close_hover: Rgba,
    pub close_icon_hover: Rgba,
    /// Soft drop shadow under windows (stronger on the focused one).
    pub shadow: Rgba,
    /// Window corner radius, logical px.
    pub corner_radius: f32,
}

/// Title bar height in logical px (desk size). Matches Kindling's 36 px control
/// row plus breathing room, and is tall enough for a 28 px button target.
pub const TITLEBAR_HEIGHT: i32 = 38;
/// Window button: diameter and gap, logical px.
pub const BUTTON_SIZE: i32 = 26;
pub const BUTTON_GAP: i32 = 6;
/// Title text size (Kindling LABEL: 14 px medium).
pub const TITLE_SIZE: f32 = 14.0;
/// Shadow reach around a window, logical px.
pub const SHADOW_RADIUS: i32 = 28;
pub const SHADOW_OFFSET_Y: i32 = 8;

impl Theme {
    pub fn new(mode: Mode) -> Self {
        let p: &Palette = mode.palette();
        let shadow = rgba(p.shadow);
        Theme {
            mode,
            background: rgba(p.surface[0]),
            // The panel level for the active window and the card level for the
            // rest, so the focused window lifts slightly without an outline.
            titlebar: rgba(p.surface[2]),
            titlebar_inactive: rgba(p.surface[1]),
            title_text: rgba(p.text.primary),
            title_text_inactive: rgba(p.text.muted),
            button_icon: rgba(p.text.secondary),
            button_hover: rgba(p.control_hover),
            button_pressed: rgba(p.control_pressed),
            close_hover: rgba(p.status.danger_fill),
            close_icon_hover: rgba(p.accent.on_fill),
            shadow,
            corner_radius: radius::MD,
        }
    }

    /// The theme picked by `KINDLING_MODE` ("dark" by default, or "light"), the
    /// same switch the Kindling panels read.
    pub fn from_env() -> Self {
        let mode = match std::env::var("KINDLING_MODE").as_deref() {
            Ok("light") => Mode::Light,
            _ => Mode::Dark,
        };
        Theme::new(mode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_themes_resolve_without_outlines() {
        for mode in [Mode::Dark, Mode::Light] {
            let t = Theme::new(mode);
            assert_eq!(t.background[3], 1.0, "{mode:?}: background must be opaque");
            assert_eq!(t.titlebar[3], 1.0, "{mode:?}: title bar must be opaque");
            assert!(t.shadow[3] > 0.0 && t.shadow[3] < 1.0, "{mode:?}: shadow must be soft");
        }
    }

    #[test]
    fn focused_title_bar_differs_from_unfocused() {
        for mode in [Mode::Dark, Mode::Light] {
            let t = Theme::new(mode);
            assert_ne!(t.titlebar, t.titlebar_inactive);
            assert_ne!(t.title_text, t.title_text_inactive);
        }
    }

    #[test]
    fn button_fits_in_title_bar() {
        assert!(BUTTON_SIZE + 2 * BUTTON_GAP <= TITLEBAR_HEIGHT);
    }
}
