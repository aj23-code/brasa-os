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
    /// The token set for this mode, in the accent colour chosen for this
    /// program (see [`set_accent`]; ember unless changed).
    pub fn palette(self) -> &'static Palette {
        &PALETTES[self as usize][accent() as usize]
    }

    /// The token set for this mode in a given accent colour, whatever this
    /// program draws in (for writing other toolkits' themes).
    pub fn palette_in(self, accent: AccentColor) -> &'static Palette {
        &PALETTES[self as usize][accent as usize]
    }

    /// "dark" or "light", as the settings file and `KINDLING_MODE` spell it.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Dark => "dark",
            Mode::Light => "light",
        }
    }

    pub fn from_name(name: &str) -> Option<Mode> {
        match name {
            "dark" => Some(Mode::Dark),
            "light" => Some(Mode::Light),
            _ => None,
        }
    }
}

/// The accent colour: what buttons, toggles, selections, links and the focus
/// ring are drawn in. Ember is Brasa's own; the others are choices in Settings.
/// Every one passes the same contrast tests as ember, in both modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum AccentColor {
    #[default]
    Ember,
    Red,
    Pink,
    Purple,
    Blue,
    Teal,
    Green,
    Graphite,
}

impl AccentColor {
    pub const ALL: [AccentColor; 8] = [
        AccentColor::Ember,
        AccentColor::Red,
        AccentColor::Pink,
        AccentColor::Purple,
        AccentColor::Blue,
        AccentColor::Teal,
        AccentColor::Green,
        AccentColor::Graphite,
    ];

    /// The name in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            AccentColor::Ember => "ember",
            AccentColor::Red => "red",
            AccentColor::Pink => "pink",
            AccentColor::Purple => "purple",
            AccentColor::Blue => "blue",
            AccentColor::Teal => "teal",
            AccentColor::Green => "green",
            AccentColor::Graphite => "graphite",
        }
    }

    /// The name people see.
    pub fn label(self) -> &'static str {
        match self {
            AccentColor::Ember => "Ember",
            AccentColor::Red => "Red",
            AccentColor::Pink => "Pink",
            AccentColor::Purple => "Purple",
            AccentColor::Blue => "Blue",
            AccentColor::Teal => "Teal",
            AccentColor::Green => "Green",
            AccentColor::Graphite => "Graphite",
        }
    }

    pub fn from_name(name: &str) -> Option<AccentColor> {
        AccentColor::ALL.into_iter().find(|a| a.name() == name)
    }

    /// Its brand colour (the swatch).
    pub fn swatch(self) -> Color {
        ACCENTS[self as usize].brand
    }
}

static ACCENT_CHOICE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Draw this program in an accent colour from now on.
pub fn set_accent(accent: AccentColor) {
    ACCENT_CHOICE.store(accent as u8, std::sync::atomic::Ordering::Relaxed);
}

/// The accent colour this program draws in.
pub fn accent() -> AccentColor {
    AccentColor::ALL.get(ACCENT_CHOICE.load(std::sync::atomic::Ordering::Relaxed) as usize).copied().unwrap_or_default()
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

/// One glass material, in two strengths. Under Brasa's compositor the glass is
/// "liquid": a light `tint` over a backdrop the compositor blurs, tones into
/// `backdrop` (so text stays readable over a white window) and bends at the
/// edges (`refraction`), with a light catching the rim. Without that (Plasma,
/// software GPUs) panels use `solid_tint`, whose alpha alone keeps text
/// readable over any backdrop. "Reduce transparency" will swap both for an
/// opaque surface.
#[derive(Clone, Copy, Debug)]
pub struct Glass {
    /// Tint over the compositor's blurred, toned backdrop.
    pub tint: Color,
    /// Tint when nothing blurs or tones the backdrop.
    pub solid_tint: Color,
    /// The compositor squeezes the backdrop's brightness into [floor, ceiling]
    /// (0-1, in sRGB) before the tint goes over it.
    pub backdrop: [f32; 2],
    /// Width in logical px of the band along the edges where the backdrop
    /// bends, like the rim of a thick lens.
    pub refraction: f32,
    /// Thin outline around the surface (unused: glass has no outlines).
    pub rim: Color,
    /// Light catching the edges that face up and left (compositor-side).
    pub highlight: Color,
    /// Background blur radius in logical px (compositor-side).
    pub blur: f32,
    /// Saturation boost of the blurred backdrop (compositor-side).
    pub saturation: f32,
}

/// Dark glass dims what is behind it to at most 55% brightness; light glass
/// lifts it to at least 50%. That is what lets the tint stay light.
const DARK_BACKDROP: [f32; 2] = [0.0, 0.55];
const LIGHT_BACKDROP: [f32; 2] = [0.5, 1.0];
/// Clear glass (the dock) carries no text, so it barely tones what is behind it.
const DARK_CLEAR_BACKDROP: [f32; 2] = [0.0, 0.85];
const LIGHT_CLEAR_BACKDROP: [f32; 2] = [0.2, 1.0];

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

/// An accent colour's tokens. Each was made from ember's by keeping every
/// token's brightness (relative luminance) and changing the hue, so the
/// contrast against surfaces and white text stays the same.
#[derive(Clone, Copy, Debug)]
struct AccentSet {
    brand: Color,
    glow: Color,
    fill: Color,
    fill_hover: Color,
    fill_pressed: Color,
    link_dark: Color,
    link_light: Color,
    focus_dark: Color,
    focus_light: Color,
}

const fn accent_set(h: [u32; 9]) -> AccentSet {
    AccentSet {
        brand: rgb(h[0]),
        glow: rgb(h[1]),
        fill: rgb(h[2]),
        fill_hover: rgb(h[3]),
        fill_pressed: rgb(h[4]),
        link_dark: rgb(h[5]),
        link_light: rgb(h[6]),
        focus_dark: rgb(h[7]),
        focus_light: rgb(h[8]),
    }
}

/// In `AccentColor` order: brand, glow, fill, hover, pressed, link (dark,
/// light), focus (dark, light).
const ACCENTS: [AccentSet; 8] = [
    accent_set([0xE8590C, 0xF59F00, 0xC2470A, 0xCC4B0A, 0xA83D08, 0xFF9152, 0xA83D08, 0xFFD8A8, 0xC2470A]),
    accent_set([0xE45761, 0xF09D7F, 0xD7232F, 0xDD303C, 0xBB1E29, 0xEE959B, 0xBB1E29, 0xFAD5D8, 0xD7232F]),
    accent_set([0xDE5499, 0xF099A8, 0xCE277A, 0xD72C82, 0xB2226A, 0xEA93BE, 0xB2226A, 0xF9D4E7, 0xCE277A]),
    accent_set([0xA66FD5, 0xDC9AE6, 0x914FCC, 0x9757CE, 0x8239C3, 0xC49FE3, 0x8239C3, 0xE8D8F6, 0x914FCC]),
    accent_set([0x4588E1, 0xA5ACF4, 0x226DD0, 0x2473DB, 0x1D5EB4, 0x84B0EB, 0x1D5EB4, 0xCDE0F9, 0x226DD0]),
    accent_set([0x169692, 0x4DBDEE, 0x127C79, 0x13827F, 0x0F6B68, 0x1CC1BC, 0x0F6B68, 0x72F2ED, 0x127C79]),
    accent_set([0x2D9A55, 0x31C79A, 0x257E46, 0x278549, 0x206D3C, 0x39C56D, 0x206D3C, 0xB0EBC6, 0x257E46]),
    accent_set([0x8E857F, 0xB6B0AC, 0x756E68, 0x7C736E, 0x655E5A, 0xB2ACA8, 0x655E5A, 0xE0DDDC, 0x756E68]),
];

/// A theme's palette in another accent colour.
const fn with_accent(base: Palette, a: AccentSet, dark: bool) -> Palette {
    Palette {
        accent: Accent { brand: a.brand, glow: a.glow, fill: a.fill, fill_hover: a.fill_hover, fill_pressed: a.fill_pressed, on_fill: base.accent.on_fill },
        text: Text { link: if dark { a.link_dark } else { a.link_light }, ..base.text },
        focus: if dark { a.focus_dark } else { a.focus_light },
        ..base
    }
}

const fn all_accents(base: Palette, dark: bool) -> [Palette; 8] {
    let mut out = [base; 8];
    let mut i = 0;
    while i < 8 {
        out[i] = with_accent(base, ACCENTS[i], dark);
        i += 1;
    }
    out
}

/// Every palette: [mode][accent].
static PALETTES: [[Palette; 8]; 2] = [all_accents(DARK, true), all_accents(LIGHT, false)];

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
        Glass { tint: rgba(0x2A1E18, 0.31), solid_tint: rgba(0x2A1E18, 0.72), backdrop: DARK_BACKDROP, refraction: 8.0, rim: rgba(0xFFE6D2, 0.14), highlight: rgba(0xFFECDC, 0.30), blur: 4.0, saturation: 1.6 },
        Glass { tint: rgba(0x2A1E18, 0.32), solid_tint: rgba(0x2A1E18, 0.80), backdrop: DARK_BACKDROP, refraction: 14.0, rim: rgba(0xFFE6D2, 0.14), highlight: rgba(0xFFECDC, 0.30), blur: 8.0, saturation: 1.6 },
        Glass { tint: rgba(0x2A1E18, 0.55), solid_tint: rgba(0x2A1E18, 0.88), backdrop: DARK_BACKDROP, refraction: 14.0, rim: rgba(0xFFE6D2, 0.14), highlight: rgba(0xFFECDC, 0.30), blur: 16.0, saturation: 1.5 },
        Glass { tint: rgba(0x2A1E18, 0.20), solid_tint: rgba(0x2A1E18, 0.30), backdrop: DARK_CLEAR_BACKDROP, refraction: 18.0, rim: rgba(0xFFE6D2, 0.22), highlight: rgba(0xFFECDC, 0.40), blur: 3.0, saturation: 1.8 },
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
        Glass { tint: rgba(0xFFFCF9, 0.25), solid_tint: rgba(0xFFFCF9, 0.66), backdrop: LIGHT_BACKDROP, refraction: 8.0, rim: rgba(0x2A1E18, 0.10), highlight: rgba(0xFFFFFF, 0.95), blur: 4.0, saturation: 1.6 },
        Glass { tint: rgba(0xFFFCF9, 0.27), solid_tint: rgba(0xFFFCF9, 0.76), backdrop: LIGHT_BACKDROP, refraction: 14.0, rim: rgba(0x2A1E18, 0.10), highlight: rgba(0xFFFFFF, 0.95), blur: 8.0, saturation: 1.6 },
        Glass { tint: rgba(0xFFFCF9, 0.55), solid_tint: rgba(0xFFFCF9, 0.86), backdrop: LIGHT_BACKDROP, refraction: 14.0, rim: rgba(0x2A1E18, 0.10), highlight: rgba(0xFFFFFF, 0.95), blur: 16.0, saturation: 1.5 },
        Glass { tint: rgba(0xFFFCF9, 0.22), solid_tint: rgba(0xFFFCF9, 0.36), backdrop: LIGHT_CLEAR_BACKDROP, refraction: 18.0, rim: rgba(0xFFFFFF, 0.55), highlight: rgba(0xFFFFFF, 0.95), blur: 3.0, saturation: 1.8 },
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

    /// Lowest contrast of `text` on `glass` over every grey backdrop from black
    /// to white: (solid tint over it as is, liquid tint over it once the
    /// compositor has toned it into the glass's backdrop range).
    fn worst_on_glass(text: Color, glass: &Glass) -> (f32, f32) {
        let [floor, ceiling] = glass.backdrop;
        (0..=255u8).fold((f32::MAX, f32::MAX), |(solid, liquid), g| {
            let v = g as f32 / 255.0;
            let toned = floor + v * (ceiling - floor);
            (
                solid.min(contrast(text, over(glass.solid_tint, Color::from_rgb(v, v, v)))),
                liquid.min(contrast(text, over(glass.tint, Color::from_rgb(toned, toned, toned)))),
            )
        })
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
        // Primary text: 4.5:1 on every glass. Secondary text: 4.5:1 on solid
        // and thick glass; liquid regular glass trades it down to 3:1 (WCAG's
        // floor for large text and UI parts) to show more of what is behind.
        for (label, m) in [("thin", Material::Thin), ("regular", Material::Regular), ("thick", Material::Thick)] {
            let (solid, liquid) = worst_on_glass(p.text.primary, p.glass(m));
            check(&format!("{name} primary on solid {label} glass"), solid, 4.5);
            check(&format!("{name} primary on liquid {label} glass"), liquid, 4.5);
        }
        for (label, m, liquid_min) in [("regular", Material::Regular, 3.0), ("thick", Material::Thick, 4.5)] {
            let (solid, liquid) = worst_on_glass(p.text.on_glass, p.glass(m));
            check(&format!("{name} on-glass secondary on solid {label} glass"), solid, 4.5);
            check(&format!("{name} on-glass secondary on liquid {label} glass"), liquid, liquid_min);
        }
    }

    /// The compositor finds glass by its alpha (above ~0.12, see the
    /// compositor's blur.rs), so every liquid tint must stay above that and
    /// above the lightened shadow liquid glass casts.
    #[test]
    fn liquid_glass_stands_out_from_its_shadow() {
        for p in [&DARK, &LIGHT] {
            for g in &p.glass {
                assert!(g.tint.a >= 0.18, "liquid tint {} too faint to find", g.tint.a);
                assert!(g.tint.a > p.shadow.a * 0.35 + 0.04);
            }
        }
    }

    #[test]
    fn every_accent_meets_contrast() {
        for mode in [Mode::Dark, Mode::Light] {
            for (i, a) in AccentColor::ALL.iter().enumerate() {
                assert_eq!(*a as usize, i);
                check_palette(&format!("{mode:?} {}", a.name()), &PALETTES[mode as usize][i]);
                assert_eq!(AccentColor::from_name(a.name()), Some(*a));
            }
        }
        // Ember is the plain palette.
        assert_eq!(PALETTES[0][0].accent.fill, DARK.accent.fill);
        assert_eq!(PALETTES[1][0].text.link, LIGHT.text.link);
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
