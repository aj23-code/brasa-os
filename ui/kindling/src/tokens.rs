//! Kindling's colour and glass tokens, for the dark and light themes.
//!
//! Components read these tokens, never raw hex values. Every text pairing here is
//! checked against WCAG contrast by the tests at the bottom of this file
//! (4.5:1 for text, 3:1 for indicators), including text on glass over the worst
//! possible backdrop, so a token change that breaks readability fails `cargo test`.

use iced::Color;

/// Which theme to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

impl Mode {
    /// The token set for this mode.
    pub fn palette(self) -> &'static Palette {
        match self {
            Mode::Dark => &DARK,
            Mode::Light => &LIGHT,
        }
    }
}

/// How much glass a surface uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    /// Status pill, dock, chips. Primary text and icons only.
    Thin,
    /// Panels, menus, quick settings. Primary and `text.on_glass` secondary text.
    Regular,
    /// Dialogs and the in-game overlay. Any text.
    Thick,
    /// The dock shelf: mostly see-through, for icons and indicators only, never
    /// text (labels and menus above it use Regular). Relies on compositor blur.
    Clear,
}

/// The full token set for one theme.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Surface levels: base, card, panel, popover.
    pub surface: [Color; 4],
    pub text: Text,
    /// Default hairline border.
    pub border: Color,
    /// Emphasised border and dividers.
    pub border_strong: Color,
    pub accent: Accent,
    /// Focus ring, drawn 2px wide after a 2px gap in the surface colour.
    pub focus: Color,
    pub status: Status,
    /// Resting, hovered and pressed tint for controls on a surface or glass.
    /// Pressed sits between rest and hover: the control looks pushed in.
    pub control: Color,
    pub control_hover: Color,
    pub control_pressed: Color,
    /// Glass materials: thin, regular, thick, clear.
    pub glass: [Glass; 4],
    /// Drop shadow colour for raised surfaces.
    pub shadow: Color,
}

impl Palette {
    pub fn glass(&self, material: Material) -> &Glass {
        match material {
            Material::Thin => &self.glass[0],
            Material::Regular => &self.glass[1],
            Material::Thick => &self.glass[2],
            Material::Clear => &self.glass[3],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Text {
    pub primary: Color,
    pub secondary: Color,
    /// Captions and hints. Still 4.5:1 on every surface.
    pub muted: Color,
    /// Disabled labels (no contrast requirement).
    pub disabled: Color,
    pub link: Color,
    /// Secondary text on regular or thick glass.
    pub on_glass: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct Accent {
    /// Brand ember: logo, selection bars, progress, toggles, indicators. Not a text background.
    pub brand: Color,
    /// Amber glow for highlights. Never text on light surfaces.
    pub glow: Color,
    /// Accent button fill: rest, hover, pressed. White text passes on all three.
    pub fill: Color,
    pub fill_hover: Color,
    pub fill_pressed: Color,
    /// Text on an accent fill.
    pub on_fill: Color,
}

#[derive(Clone, Copy, Debug)]
pub struct Status {
    pub success: Color,
    pub warning: Color,
    /// Danger text and outlines.
    pub danger: Color,
    /// Solid danger fill (hovered or pressed destructive buttons), white text on it.
    pub danger_fill: Color,
    pub danger_fill_pressed: Color,
}

/// One glass material. `tint` alpha is a floor: text stays readable over any
/// backdrop even with no blur (for example on Plasma). Brasa's compositor adds
/// the blur; "reduce transparency" swaps the tint for an opaque surface.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    pub tint: Color,
    /// Thin outline around the surface.
    pub rim: Color,
    /// 1px highlight along the top edge.
    pub highlight: Color,
    /// Background blur radius in logical px (compositor-side).
    pub blur: f32,
    /// Saturation boost of the blurred backdrop (compositor-side).
    pub saturation: f32,
}

const fn rgb(hex: u32) -> Color {
    Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const fn rgba(hex: u32, a: f32) -> Color {
    Color::from_rgba8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8, a)
}

const ACCENT: Accent = Accent {
    brand: rgb(0xE8590C),
    glow: rgb(0xF59F00),
    fill: rgb(0xC2470A),
    fill_hover: rgb(0xCC4B0A),
    fill_pressed: rgb(0xA83D08),
    on_fill: rgb(0xFFFFFF),
};

pub const DARK: Palette = Palette {
    surface: [rgb(0x16120F), rgb(0x1D1814), rgb(0x251F1A), rgb(0x2E2620)],
    text: Text {
        primary: rgb(0xF3EBE3),
        secondary: rgb(0xB9A999),
        muted: rgb(0xA08F81),
        disabled: rgb(0x5E5248),
        link: rgb(0xFF9152),
        on_glass: rgb(0xD4C7BA),
    },
    border: rgba(0xFFE6D2, 0.12),
    border_strong: rgba(0xFFE6D2, 0.22),
    accent: ACCENT,
    focus: rgb(0xFFD8A8),
    status: Status {
        success: rgb(0x5CC98E),
        warning: rgb(0xF2C230),
        danger: rgb(0xFF6B6B),
        danger_fill: rgb(0xC42B30),
        danger_fill_pressed: rgb(0xA82328),
    },
    control: rgba(0xFFECDC, 0.08),
    control_hover: rgba(0xFFECDC, 0.16),
    control_pressed: rgba(0xFFECDC, 0.12),
    glass: [
        Glass { tint: rgba(0x2A1E18, 0.72), rim: rgba(0xFFE6D2, 0.14), highlight: rgba(0xFFECDC, 0.30), blur: 24.0, saturation: 1.5 },
        Glass { tint: rgba(0x2A1E18, 0.80), rim: rgba(0xFFE6D2, 0.14), highlight: rgba(0xFFECDC, 0.30), blur: 32.0, saturation: 1.5 },
        Glass { tint: rgba(0x2A1E18, 0.88), rim: rgba(0xFFE6D2, 0.14), highlight: rgba(0xFFECDC, 0.30), blur: 48.0, saturation: 1.5 },
        Glass { tint: rgba(0x2A1E18, 0.30), rim: rgba(0xFFE6D2, 0.22), highlight: rgba(0xFFECDC, 0.40), blur: 24.0, saturation: 1.8 },
    ],
    shadow: rgba(0x000000, 0.40),
};

pub const LIGHT: Palette = Palette {
    surface: [rgb(0xF6F1EC), rgb(0xFBF8F5), rgb(0xFFFFFF), rgb(0xFFFFFF)],
    text: Text {
        primary: rgb(0x2A1E18),
        secondary: rgb(0x66574B),
        muted: rgb(0x786859),
        disabled: rgb(0xB3A698),
        link: rgb(0xA83D08),
        on_glass: rgb(0x5A4C41),
    },
    border: rgba(0x2A1E18, 0.12),
    border_strong: rgba(0x2A1E18, 0.22),
    accent: ACCENT,
    focus: rgb(0xC2470A),
    status: Status {
        success: rgb(0x1E7A4A),
        warning: rgb(0x8A6100),
        danger: rgb(0xC42B30),
        danger_fill: rgb(0xC42B30),
        danger_fill_pressed: rgb(0xA82328),
    },
    control: rgba(0x2A1E18, 0.06),
    control_hover: rgba(0x2A1E18, 0.12),
    control_pressed: rgba(0x2A1E18, 0.09),
    glass: [
        Glass { tint: rgba(0xFFFCF9, 0.66), rim: rgba(0x2A1E18, 0.10), highlight: rgba(0xFFFFFF, 0.95), blur: 24.0, saturation: 1.5 },
        Glass { tint: rgba(0xFFFCF9, 0.76), rim: rgba(0x2A1E18, 0.10), highlight: rgba(0xFFFFFF, 0.95), blur: 32.0, saturation: 1.5 },
        Glass { tint: rgba(0xFFFCF9, 0.86), rim: rgba(0x2A1E18, 0.10), highlight: rgba(0xFFFFFF, 0.95), blur: 48.0, saturation: 1.5 },
        Glass { tint: rgba(0xFFFCF9, 0.36), rim: rgba(0xFFFFFF, 0.55), highlight: rgba(0xFFFFFF, 0.95), blur: 24.0, saturation: 1.8 },
    ],
    shadow: rgba(0x2A1E18, 0.14),
};

#[cfg(test)]
mod tests {
    use super::*;

    fn lin(c: f32) -> f32 {
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }

    fn lum(c: Color) -> f32 {
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// `top` (with its alpha) composited over an opaque `bottom`, in sRGB like the tint.
    fn over(top: Color, bottom: Color) -> Color {
        let a = top.a;
        Color::from_rgb(
            a * top.r + (1.0 - a) * bottom.r,
            a * top.g + (1.0 - a) * bottom.g,
            a * top.b + (1.0 - a) * bottom.b,
        )
    }

    /// Lowest contrast of `text` on `glass` over every grey backdrop from black to white.
    fn worst_on_glass(text: Color, glass: &Glass) -> f32 {
        (0..=255u8)
            .map(|g| contrast(text, over(glass.tint, Color::from_rgb8(g, g, g))))
            .fold(f32::MAX, f32::min)
    }

    fn check(name: &str, ratio: f32, min: f32) {
        assert!(ratio >= min, "{name}: {ratio:.2}:1 is under {min}:1");
    }

    fn check_palette(name: &str, p: &Palette) {
        for (i, s) in p.surface.iter().enumerate() {
            check(&format!("{name} primary on surface {i}"), contrast(p.text.primary, *s), 4.5);
            check(&format!("{name} secondary on surface {i}"), contrast(p.text.secondary, *s), 4.5);
            check(&format!("{name} muted on surface {i}"), contrast(p.text.muted, *s), 4.5);
            check(&format!("{name} link on surface {i}"), contrast(p.text.link, *s), 4.5);
            for (label, c) in [("success", p.status.success), ("warning", p.status.warning), ("danger", p.status.danger)] {
                check(&format!("{name} {label} on surface {i}"), contrast(c, *s), 4.5);
            }
            check(&format!("{name} focus ring vs surface {i}"), contrast(p.focus, *s), 3.0);
            check(&format!("{name} brand indicator vs surface {i}"), contrast(p.accent.brand, *s), 3.0);
        }
        for (label, fill) in [("rest", p.accent.fill), ("hover", p.accent.fill_hover), ("pressed", p.accent.fill_pressed)] {
            check(&format!("{name} text on accent {label}"), contrast(p.accent.on_fill, fill), 4.5);
        }
        for (label, fill) in [("danger fill", p.status.danger_fill), ("danger pressed", p.status.danger_fill_pressed)] {
            check(&format!("{name} white on {label}"), contrast(p.accent.on_fill, fill), 4.5);
        }
        for (label, m) in [("thin", Material::Thin), ("regular", Material::Regular), ("thick", Material::Thick)] {
            check(&format!("{name} primary on {label} glass"), worst_on_glass(p.text.primary, p.glass(m)), 4.5);
        }
        for (label, m) in [("regular", Material::Regular), ("thick", Material::Thick)] {
            check(&format!("{name} on-glass secondary on {label} glass"), worst_on_glass(p.text.on_glass, p.glass(m)), 4.5);
        }
    }

    #[test]
    fn dark_tokens_meet_contrast() {
        check_palette("dark", &DARK);
    }

    #[test]
    fn light_tokens_meet_contrast() {
        check_palette("light", &LIGHT);
    }
}
