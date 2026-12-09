//! Kindling's type scale, spacing, corner radii and size modes.
//!
//! Every value here is in desk pixels. A [`SizeMode`] scales the whole interface
//! (through iced's scale factor) and sets a minimum size for anything pressable,
//! so one set of tokens serves a desk, a handheld and a TV.

use iced::font::{Family, Weight};
use iced::Font;

/// Font family names. The fonts themselves are bundled by the shell's package.
pub const UI_FAMILY: &str = "Inter";
pub const DISPLAY_FAMILY: &str = "Space Grotesk";

/// How Brasa is being used right now. Picked from the device (Spark switches to
/// Couch when docked); later the user can override it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SizeMode {
    /// Blaze and Forge with a mouse and keyboard.
    #[default]
    Desk,
    /// Spark in hand: touch and controller, 1280x800 logical at 1.5x.
    Handheld,
    /// A TV with a controller: couch mode and docked Spark.
    Couch,
}

impl SizeMode {
    /// Multiplier applied to every token (iced's scale factor).
    pub fn scale(self) -> f32 {
        match self {
            SizeMode::Desk => 1.0,
            SizeMode::Handheld => 1.15,
            SizeMode::Couch => 2.0,
        }
    }

    /// Height of buttons, fields and list rows, in on-screen px.
    pub fn control_height(self) -> f32 {
        match self {
            SizeMode::Desk => 32.0,
            SizeMode::Handheld => 44.0,
            SizeMode::Couch => 64.0,
        }
    }

    /// Smallest pressable target in on-screen px. Couch is focus-driven, so its
    /// floor is the control height.
    pub fn min_target(self) -> f32 {
        match self {
            SizeMode::Desk => 24.0,
            SizeMode::Handheld => 44.0,
            SizeMode::Couch => 64.0,
        }
    }

    /// Focus ring width and the gap before it, in on-screen px.
    pub fn focus_ring(self) -> (f32, f32) {
        match self {
            SizeMode::Couch => (3.0, 3.0),
            _ => (2.0, 2.0),
        }
    }

    /// How much a focused item grows (1.0 = not at all).
    pub fn focus_grow(self) -> f32 {
        match self {
            SizeMode::Couch => 1.04,
            _ => 1.0,
        }
    }

    /// Converts on-screen px to the desk px widgets are laid out in.
    pub fn logical(self, on_screen: f32) -> f32 {
        on_screen / self.scale()
    }
}

/// Which face a text style uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Inter: all interface text.
    Ui,
    /// Space Grotesk: large headings, the wordmark, launcher titles (20 px and up).
    Display,
}

/// One step of the type scale.
#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub size: f32,
    pub line_height: f32,
    pub face: Face,
    pub weight: Weight,
    /// Tracking in em. Not applied yet: iced 0.14 doesn't expose letter spacing.
    pub tracking: f32,
}

impl TextStyle {
    pub fn font(&self) -> Font {
        let family = match self.face {
            Face::Ui => UI_FAMILY,
            Face::Display => DISPLAY_FAMILY,
        };
        Font {
            family: Family::Name(family),
            weight: self.weight,
            ..Font::DEFAULT
        }
    }
}

const fn style(size: f32, line_height: f32, face: Face, weight: Weight, tracking: f32) -> TextStyle {
    TextStyle { size, line_height, face, weight, tracking }
}

/// The type scale, largest first.
pub mod text {
    use super::{style, Face, TextStyle};
    use iced::font::Weight;

    /// Launcher hero, boot wordmark.
    pub const DISPLAY: TextStyle = style(48.0, 54.0, Face::Display, Weight::Semibold, -0.02);
    pub const TITLE_1: TextStyle = style(32.0, 38.0, Face::Display, Weight::Semibold, -0.01);
    pub const TITLE_2: TextStyle = style(24.0, 30.0, Face::Display, Weight::Semibold, -0.01);
    pub const TITLE_3: TextStyle = style(20.0, 26.0, Face::Display, Weight::Semibold, 0.0);
    pub const HEADLINE: TextStyle = style(16.0, 22.0, Face::Ui, Weight::Semibold, 0.0);
    pub const BODY: TextStyle = style(14.0, 20.0, Face::Ui, Weight::Normal, 0.0);
    /// Buttons, tabs, menu items.
    pub const LABEL: TextStyle = style(14.0, 20.0, Face::Ui, Weight::Medium, 0.0);
    pub const FOOTNOTE: TextStyle = style(13.0, 18.0, Face::Ui, Weight::Normal, 0.0);
    /// Metadata only (fps, play time). The smallest text.
    pub const CAPTION: TextStyle = style(12.0, 16.0, Face::Ui, Weight::Normal, 0.0);

    pub const ALL: [TextStyle; 9] = [DISPLAY, TITLE_1, TITLE_2, TITLE_3, HEADLINE, BODY, LABEL, FOOTNOTE, CAPTION];
}

/// Spacing on a 4 px grid.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 8.0;
    pub const MD: f32 = 12.0;
    pub const LG: f32 = 16.0;
    pub const XL: f32 = 24.0;
    pub const XXL: f32 = 32.0;
    pub const XXXL: f32 = 48.0;

    pub const ALL: [f32; 7] = [XS, SM, MD, LG, XL, XXL, XXXL];
}

/// Corner radii.
pub mod radius {
    /// Checkboxes, small chips.
    pub const SM: f32 = 6.0;
    /// Buttons, fields.
    pub const MD: f32 = 10.0;
    /// Cards, tiles.
    pub const LG: f32 = 16.0;
    /// Panels, the dock.
    pub const XL: f32 = 22.0;
    /// Fully rounded.
    pub const PILL: f32 = 999.0;

    /// Radius for something nested inside a rounded container, so the curves
    /// stay concentric: outer radius minus the padding between them.
    pub fn concentric(outer: f32, padding: f32) -> f32 {
        (outer - padding).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODES: [SizeMode; 3] = [SizeMode::Desk, SizeMode::Handheld, SizeMode::Couch];

    #[test]
    fn type_scale_is_ordered_and_readable() {
        for pair in text::ALL.windows(2) {
            assert!(pair[0].size >= pair[1].size, "type scale out of order");
        }
        for t in text::ALL {
            assert!(t.line_height >= t.size * 1.1, "{}px line height too tight", t.size);
            if t.face == Face::Display {
                assert!(t.size >= 20.0, "Space Grotesk used under 20px");
            }
            for m in MODES {
                assert!(t.size * m.scale() >= 12.0, "{m:?}: text under 12px on screen");
            }
        }
    }

    #[test]
    fn body_text_suits_each_mode() {
        assert!(text::BODY.size * SizeMode::Handheld.scale() >= 16.0);
        assert!(text::BODY.size * SizeMode::Couch.scale() >= 24.0);
    }

    #[test]
    fn controls_meet_target_sizes() {
        for m in MODES {
            assert!(m.control_height() >= m.min_target(), "{m:?}: controls smaller than the minimum target");
        }
        assert!(SizeMode::Desk.min_target() >= 24.0, "WCAG 2.2 minimum target size");
        assert!(SizeMode::Handheld.min_target() >= 44.0, "touch target");
    }

    #[test]
    fn spacing_is_on_the_grid() {
        for s in space::ALL {
            assert_eq!(s % 4.0, 0.0, "{s} is off the 4px grid");
        }
    }

    #[test]
    fn concentric_radii() {
        assert_eq!(radius::concentric(radius::XL, space::SM), 14.0);
        assert_eq!(radius::concentric(radius::SM, space::LG), 0.0);
    }
}
