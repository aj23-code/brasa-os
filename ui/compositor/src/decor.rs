//! Kindling title bars for windows that let the compositor draw them.
//!
//! The bar is painted on the CPU (tiny-skia for shapes, cosmic-text for the title
//! in Inter) into a small texture, only when something on it changes: title,
//! width, focus, hover. Look, from Kindling: the window's surface colour (panel
//! level when focused, card level when not), no outline, rounded top corners,
//! the title centred in Inter 14 medium, round buttons on the right that tint on
//! hover, and a close button that turns solid red on hover like Kindling's
//! destructive buttons.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::{Logical, Point, Transform},
};
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform as SkTransform};

use crate::theme::{Rgba, Theme, BUTTON_GAP, BUTTON_SIZE, TITLEBAR_HEIGHT, TITLE_SIZE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Minimize,
    Maximize,
    Close,
}

/// The buttons, left to right.
pub const BUTTONS: [Button; 3] = [Button::Minimize, Button::Maximize, Button::Close];

/// Where each button sits in a bar of a given width (logical px, bar-relative).
pub fn button_rect(width: i32, button: Button) -> (i32, i32, i32) {
    let y = (TITLEBAR_HEIGHT - BUTTON_SIZE) / 2;
    let close_x = width - BUTTON_GAP - BUTTON_SIZE;
    let x = match button {
        Button::Close => close_x,
        Button::Maximize => close_x - BUTTON_GAP - BUTTON_SIZE,
        Button::Minimize => close_x - 2 * (BUTTON_GAP + BUTTON_SIZE),
    };
    (x, y, BUTTON_SIZE)
}

pub fn button_at(width: i32, pos: Point<f64, Logical>) -> Option<Button> {
    BUTTONS.into_iter().find(|&b| {
        let (x, y, s) = button_rect(width, b);
        // Round targets, with a little slack so the edge still counts.
        let cx = x as f64 + s as f64 / 2.0;
        let cy = y as f64 + s as f64 / 2.0;
        let r = s as f64 / 2.0 + 2.0;
        (pos.x - cx).powi(2) + (pos.y - cy).powi(2) <= r * r
    })
}

/// What a bar was last painted with; repainted when any of it changes.
#[derive(Clone, Debug, PartialEq)]
pub struct BarKey {
    pub title: String,
    pub width: i32,
    pub scale: i32,
    pub active: bool,
    pub maximized: bool,
    pub hover: Option<Button>,
    pub pressed: Option<Button>,
}

pub struct TitleBar {
    pub key: BarKey,
    pub buffer: MemoryRenderBuffer,
}

/// Fonts and glyph cache for painting titles.
pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    family: String,
    /// False when no font at all could be found: bars are drawn without titles
    /// rather than not at all.
    has_fonts: bool,
}

impl Painter {
    pub fn new() -> Self {
        let mut db = cosmic_text::fontdb::Database::new();
        // Inter comes with the package (KINDLING_FONT, like the Kindling apps);
        // system fonts are the fallback for scripts Inter lacks.
        let mut family = "Inter".to_string();
        match std::env::var_os("KINDLING_FONT") {
            Some(path) => {
                if db.load_font_file(&path).is_err() {
                    tracing::warn!(?path, "could not load KINDLING_FONT");
                }
            }
            None => tracing::info!("KINDLING_FONT not set; title text uses system fonts"),
        }
        db.load_system_fonts();
        if !db.faces().any(|f| f.families.iter().any(|(n, _)| n == "Inter")) {
            family = "sans-serif".into();
        }
        let has_fonts = db.faces().next().is_some();
        if !has_fonts {
            tracing::warn!("no fonts found; title bars are drawn without titles");
        }
        let fonts = FontSystem::new_with_locale_and_db("en-US".into(), db);
        Painter { fonts, glyphs: SwashCache::new(), family, has_fonts }
    }

    pub fn paint(&mut self, theme: &Theme, key: &BarKey) -> MemoryRenderBuffer {
        let s = key.scale.max(1);
        let w = (key.width.max(1) * s) as u32;
        let h = (TITLEBAR_HEIGHT * s) as u32;
        let mut pixmap = Pixmap::new(w, h).expect("title bar size");
        let sf = s as f32;

        // Background with rounded top corners (square when maximised).
        let radius = if key.maximized { 0.0 } else { theme.corner_radius * sf };
        let fill = if key.active { theme.titlebar } else { theme.titlebar_inactive };
        if let Some(path) = top_rounded_rect(w as f32, h as f32, radius) {
            pixmap.fill_path(&path, &paint(fill), FillRule::Winding, SkTransform::identity(), None);
        }

        // Buttons.
        for button in BUTTONS {
            let (x, y, size) = button_rect(key.width, button);
            let (cx, cy, r) = ((x as f32 + size as f32 / 2.0) * sf, (y as f32 + size as f32 / 2.0) * sf, size as f32 / 2.0 * sf);
            let hovered = key.hover == Some(button);
            let pressed = key.pressed == Some(button) && hovered;
            let disc = match (button, hovered, pressed) {
                (Button::Close, true, _) => Some(theme.close_hover),
                (_, true, true) => Some(theme.button_pressed),
                (_, true, false) => Some(theme.button_hover),
                _ => None,
            };
            if let Some(c) = disc {
                if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
                    pixmap.fill_path(&circle, &paint(c), FillRule::Winding, SkTransform::identity(), None);
                }
            }
            let mut glyph = if button == Button::Close && hovered { theme.close_icon_hover } else { theme.button_icon };
            if !key.active && !hovered {
                glyph[3] *= 0.6;
            }
            draw_glyph(&mut pixmap, button, key.maximized, cx, cy, sf, glyph);
        }

        // Title, centred on the whole bar but kept clear of the buttons.
        let (buttons_x, _, _) = button_rect(key.width, Button::Minimize);
        let reserve = (key.width - buttons_x) as f32 + 8.0;
        let max_w = (key.width as f32 - 2.0 * reserve).max(0.0) * sf;
        if self.has_fonts && max_w > 20.0 && !key.title.is_empty() {
            let color = if key.active { theme.title_text } else { theme.title_text_inactive };
            self.draw_title(&mut pixmap, &key.title, max_w, sf, color);
        }

        MemoryRenderBuffer::from_slice(pixmap.data(), Fourcc::Abgr8888, (w as i32, h as i32), s, Transform::Normal, None)
    }

    /// A line of text centred in a `width` x `height` box (logical px), at
    /// `scale`, on nothing: Alt+Tab's card titles.
    pub fn paint_label(&mut self, theme: &Theme, text: &str, width: i32, height: i32, scale: i32) -> MemoryRenderBuffer {
        let s = scale.max(1);
        let (w, h) = ((width.max(1) * s) as u32, (height.max(1) * s) as u32);
        let mut pixmap = Pixmap::new(w, h).expect("label size");
        if self.has_fonts && !text.is_empty() {
            self.draw_title(&mut pixmap, text, w as f32, s as f32, theme.title_text);
        }
        MemoryRenderBuffer::from_slice(pixmap.data(), Fourcc::Abgr8888, (w as i32, h as i32), s, Transform::Normal, None)
    }

    fn draw_title(&mut self, pixmap: &mut Pixmap, title: &str, max_w: f32, sf: f32, color: Rgba) {
        let metrics = Metrics::new(TITLE_SIZE * sf, 20.0 * sf);
        let attrs = Attrs::new().family(Family::Name(&self.family)).weight(Weight::MEDIUM);
        let mut text: String = title.chars().filter(|c| !c.is_control()).collect();
        let mut buffer = Buffer::new(&mut self.fonts, metrics);
        buffer.set_size(&mut self.fonts, None, None);
        let mut width;
        loop {
            buffer.set_text(&mut self.fonts, &text, &attrs, Shaping::Advanced, None);
            buffer.shape_until_scroll(&mut self.fonts, false);
            width = buffer.layout_runs().map(|r| r.line_w).fold(0.0, f32::max);
            if width <= max_w || text.chars().count() <= 1 {
                break;
            }
            // Too long: drop characters from the end and add an ellipsis.
            let mut chars: Vec<char> = text.trim_end_matches('…').chars().collect();
            let drop = ((width - max_w) / (TITLE_SIZE * sf * 0.5)).ceil().max(1.0) as usize;
            chars.truncate(chars.len().saturating_sub(drop));
            text = chars.into_iter().collect::<String>().trim_end().to_string() + "…";
        }
        let ox = ((pixmap.width() as f32 - width) / 2.0).round() as i32;
        let oy = ((pixmap.height() as f32 - 20.0 * sf) / 2.0).round() as i32;
        let text_color = cosmic_text::Color::rgba(
            (color[0] * 255.0) as u8,
            (color[1] * 255.0) as u8,
            (color[2] * 255.0) as u8,
            (color[3] * 255.0) as u8,
        );
        let (pw, ph) = (pixmap.width() as i32, pixmap.height() as i32);
        let data = pixmap.data_mut();
        buffer.draw(&mut self.fonts, &mut self.glyphs, text_color, |x, y, gw, gh, c| {
            for dy in 0..gh as i32 {
                for dx in 0..gw as i32 {
                    let (px, py) = (ox + x + dx, oy + y + dy);
                    if px < 0 || py < 0 || px >= pw || py >= ph {
                        continue;
                    }
                    blend(data, ((py * pw + px) * 4) as usize, c);
                }
            }
        });
    }
}

/// Source-over blend of a straight-alpha colour onto premultiplied RGBA bytes.
fn blend(data: &mut [u8], i: usize, c: cosmic_text::Color) {
    let a = c.a() as f32 / 255.0;
    if a <= 0.0 {
        return;
    }
    let inv = 1.0 - a;
    data[i] = (c.r() as f32 * a + data[i] as f32 * inv).round() as u8;
    data[i + 1] = (c.g() as f32 * a + data[i + 1] as f32 * inv).round() as u8;
    data[i + 2] = (c.b() as f32 * a + data[i + 2] as f32 * inv).round() as u8;
    data[i + 3] = (255.0 * a + data[i + 3] as f32 * inv).round() as u8;
}

fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8, (c[3] * 255.0) as u8);
    p.anti_alias = true;
    p
}

fn top_rounded_rect(w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h);
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, h);
    pb.line_to(0.0, r);
    pb.quad_to(0.0, 0.0, r, 0.0);
    pb.line_to(w - r, 0.0);
    pb.quad_to(w, 0.0, w, r);
    pb.line_to(w, h);
    pb.close();
    pb.finish()
}

/// The button symbols, drawn like Phosphor's regular weight: thin round-capped
/// strokes in a 10 px box.
fn draw_glyph(pixmap: &mut Pixmap, button: Button, maximized: bool, cx: f32, cy: f32, sf: f32, color: Rgba) {
    let half = 5.0 * sf;
    let mut pb = PathBuilder::new();
    match button {
        Button::Close => {
            let d = half * 0.85;
            pb.move_to(cx - d, cy - d);
            pb.line_to(cx + d, cy + d);
            pb.move_to(cx + d, cy - d);
            pb.line_to(cx - d, cy + d);
        }
        Button::Minimize => {
            pb.move_to(cx - half, cy);
            pb.line_to(cx + half, cy);
        }
        Button::Maximize if maximized => {
            // Restore: two offset squares.
            let s = half * 1.4;
            let o = half * 0.45;
            rounded_square(&mut pb, cx - half + o * 0.0, cy - half + o * 1.4, s);
            pb.move_to(cx - half + o * 1.4, cy - half + o * 0.6);
            pb.line_to(cx - half + o * 1.4, cy - half);
            pb.line_to(cx + half, cy - half);
            pb.line_to(cx + half, cy + half - o * 1.4);
            pb.line_to(cx + half - o * 0.6, cy + half - o * 1.4);
        }
        Button::Maximize => {
            rounded_square(&mut pb, cx - half, cy - half, half * 2.0);
        }
    }
    let Some(path) = pb.finish() else { return };
    let stroke = Stroke { width: 1.5 * sf, line_cap: LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Default::default() };
    pixmap.stroke_path(&path, &paint(color), &stroke, SkTransform::identity(), None);
}

fn rounded_square(pb: &mut PathBuilder, x: f32, y: f32, s: f32) {
    let r = s * 0.18;
    pb.move_to(x + r, y);
    pb.line_to(x + s - r, y);
    pb.quad_to(x + s, y, x + s, y + r);
    pb.line_to(x + s, y + s - r);
    pb.quad_to(x + s, y + s, x + s - r, y + s);
    pb.line_to(x + r, y + s);
    pb.quad_to(x, y + s, x, y + s - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_sit_inside_the_bar_and_do_not_overlap() {
        let width = 600;
        let (nx, _, ns) = button_rect(width, Button::Minimize);
        let (mx, my, ms) = button_rect(width, Button::Maximize);
        let (cx, cy, cs) = button_rect(width, Button::Close);
        assert!(nx + ns <= mx, "minimise overlaps maximise");
        assert!(mx + ms <= cx, "maximise overlaps close");
        assert!(cx + cs <= width);
        assert!(my >= 0 && my + ms <= TITLEBAR_HEIGHT);
        assert!(cy >= 0 && cy + cs <= TITLEBAR_HEIGHT);
    }

    #[test]
    fn hit_testing_finds_each_button() {
        let width = 500;
        for b in BUTTONS {
            let (x, y, s) = button_rect(width, b);
            let centre = Point::from((x as f64 + s as f64 / 2.0, y as f64 + s as f64 / 2.0));
            assert_eq!(button_at(width, centre), Some(b));
        }
        assert_eq!(button_at(width, Point::from((10.0, 10.0))), None);
    }

    #[test]
    fn bars_paint_in_both_themes() {
        let mut painter = Painter::new();
        for mode in [kindling::Mode::Dark, kindling::Mode::Light] {
            let theme = Theme::new(mode);
            let key = BarKey {
                title: "A rather long window title that will not fit in a narrow bar".into(),
                width: 240,
                scale: 2,
                active: true,
                maximized: false,
                hover: Some(Button::Close),
                pressed: None,
            };
            let _ = painter.paint(&theme, &key);
        }
    }
}
