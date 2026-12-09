//! The pointer image: the system cursor theme (XCURSOR_THEME, XCURSOR_SIZE), with
//! named shapes for apps that ask for one (text beam, resize arrows, hand).

use std::{collections::HashMap, time::Duration};

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    input::pointer::CursorIcon,
    utils::{Logical, Point, Transform},
};
use xcursor::{parser::{parse_xcursor, Image}, CursorTheme};

pub struct Cursors {
    theme: CursorTheme,
    size: u32,
    icons: HashMap<CursorIcon, Vec<Image>>,
    buffers: HashMap<(CursorIcon, u32, u32), MemoryRenderBuffer>,
}

impl Cursors {
    pub fn load() -> Self {
        let name = std::env::var("XCURSOR_THEME").unwrap_or_else(|_| "default".into());
        let size = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse().ok()).unwrap_or(24);
        Cursors { theme: CursorTheme::load(&name), size, icons: HashMap::new(), buffers: HashMap::new() }
    }

    fn images(&mut self, icon: CursorIcon) -> &[Image] {
        if !self.icons.contains_key(&icon) {
            let mut images = load(&self.theme, icon.name());
            for alt in icon.alt_names() {
                if images.is_empty() {
                    images = load(&self.theme, alt);
                }
            }
            if images.is_empty() && icon != CursorIcon::Default {
                images = self.images(CursorIcon::Default).to_vec();
            }
            if images.is_empty() {
                images = vec![fallback()];
            }
            self.icons.insert(icon, images);
        }
        &self.icons[&icon]
    }

    /// The image for a shape at an output scale and moment (for animated cursors),
    /// with its hotspot in logical px.
    pub fn get(&mut self, icon: CursorIcon, scale: u32, time: Duration) -> (MemoryRenderBuffer, Point<i32, Logical>) {
        let want = self.size * scale.max(1);
        let images = self.images(icon).to_vec();
        let image = frame(time.as_millis() as u32, want, &images);
        let key = (icon, image.size, image.delay.max(1) * 1000 + images.iter().position(|i| i == &image).unwrap_or(0) as u32);
        let s = (image.size / self.size.max(1)).max(1) as i32;
        let hotspot = Point::from((image.xhot as i32 / s, image.yhot as i32 / s));
        let buffer = self
            .buffers
            .entry(key)
            .or_insert_with(|| {
                MemoryRenderBuffer::from_slice(&image.pixels_rgba, Fourcc::Abgr8888, (image.width as i32, image.height as i32), s, Transform::Normal, None)
            })
            .clone();
        (buffer, hotspot)
    }
}

fn load(theme: &CursorTheme, name: &str) -> Vec<Image> {
    let Some(path) = theme.load_icon(name) else { return Vec::new() };
    let Ok(data) = std::fs::read(path) else { return Vec::new() };
    let mut images = parse_xcursor(&data).unwrap_or_default();
    // xcursor's pixels_rgba is straight alpha; the renderer wants premultiplied.
    for image in &mut images {
        for px in image.pixels_rgba.as_chunks_mut::<4>().0 {
            let a = px[3] as u32;
            px[0] = (px[0] as u32 * a / 255) as u8;
            px[1] = (px[1] as u32 * a / 255) as u8;
            px[2] = (px[2] as u32 * a / 255) as u8;
        }
    }
    images
}

fn nearest(size: u32, images: &[Image]) -> impl Iterator<Item = &Image> {
    let best = images.iter().min_by_key(|i| (size as i32 - i.size as i32).abs()).map(|i| (i.width, i.height));
    images.iter().filter(move |i| Some((i.width, i.height)) == best)
}

fn frame(mut millis: u32, size: u32, images: &[Image]) -> Image {
    let total: u32 = nearest(size, images).map(|i| i.delay).sum();
    if total == 0 {
        return nearest(size, images).next().cloned().unwrap_or_else(fallback);
    }
    millis %= total;
    for image in nearest(size, images) {
        if millis < image.delay {
            return image.clone();
        }
        millis -= image.delay;
    }
    fallback()
}

/// A plain arrow in Kindling's ink colours, for systems with no cursor theme.
fn fallback() -> Image {
    const N: u32 = 24;
    let mut pixels = vec![0u8; (N * N * 4) as usize];
    for y in 0..N {
        for x in 0..N {
            // A simple arrow: inside the triangle x <= y/1.6, y < 18.
            let inside = (x as f32) <= y as f32 * 0.62 && y < 18;
            let edge = inside && ((x as f32) > y as f32 * 0.62 - 1.6 || x == 0 || y == 17);
            if inside {
                let i = ((y * N + x) * 4) as usize;
                let c = if edge { [0x16, 0x12, 0x0F, 0xFF] } else { [0xF3, 0xEB, 0xE3, 0xFF] };
                pixels[i..i + 4].copy_from_slice(&c);
            }
        }
    }
    Image { size: N, width: N, height: N, xhot: 0, yhot: 0, delay: 0, pixels_rgba: pixels, pixels_argb: vec![] }
}
