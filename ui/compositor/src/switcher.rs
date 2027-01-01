//! Alt+Tab, much as on Windows 11: hold Alt and tap Tab, and a panel of
//! window cards (a live picture of each, its title above) opens in the middle
//! of the screen, the next window picked; Tab (Shift+Tab, the arrow keys)
//! moves the pick, letting go of Alt goes to it, Escape leaves things as they
//! were, and a click on a card goes to that one. A quick Alt+Tab (let go
//! before the panel shows) just goes back to the last window. Minimised
//! windows are in the list too, after the others, and come back when picked.
//!
//! The panel is drawn by the compositor itself (`render::output_elements`),
//! so it shows at once and needs no app; the pictures are taken at card size
//! (`render::preview_parts`) a few times a second while it is open.

use std::time::{Duration, Instant};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{memory::MemoryRenderBuffer, Id},
            gles::{GlesRenderer, GlesTexture},
            Bind, Offscreen,
        },
    },
    desktop::Window,
    output::Output,
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use crate::{
    shell::{self, WindowData},
    state::Brasa,
    theme::TITLEBAR_HEIGHT,
};

/// How long Alt+Tab is held before the panel shows (a quick one just switches).
pub const SHOW_AFTER: Duration = Duration::from_millis(120);
/// How often the cards' pictures are taken again while the panel is open.
const REFRESH: Duration = Duration::from_millis(250);

/// A card: the picture area, and the title row above it (logical px).
pub const THUMB: (i32, i32) = (240, 150);
pub const TITLE_ROW: i32 = 28;
pub const CARD_PAD: i32 = 8;
pub const GAP: i32 = 12;
pub const PANEL_PAD: i32 = 20;
/// The most cards on one row; more go on further rows.
const PER_ROW: usize = 6;

pub struct Card {
    pub window: Window,
    /// The window's picture, at card size, and its size (physical px).
    pub picture: Option<(GlesTexture, Size<i32, Physical>, Id)>,
    pub taken: Option<Instant>,
    /// The title, painted, and the text it was painted from.
    pub title: Option<(String, MemoryRenderBuffer)>,
}

pub struct Switcher {
    pub cards: Vec<Card>,
    pub index: usize,
    pub started: Instant,
    /// The screen it shows on: the one the pointer was on.
    pub output: Option<Output>,
    pub shown: bool,
}

impl Switcher {
    /// The panel and each card, in the output's logical coordinates.
    pub fn layout(&self, output_size: Size<i32, Logical>) -> (Rectangle<i32, Logical>, Vec<Rectangle<i32, Logical>>) {
        layout(self.cards.len(), output_size)
    }
}

/// The panel and `n` cards, centred on a screen of `output_size`: up to six
/// a row (fewer on a narrow screen), a shorter last row centred.
pub fn layout(n: usize, output_size: Size<i32, Logical>) -> (Rectangle<i32, Logical>, Vec<Rectangle<i32, Logical>>) {
    let count = n.max(1);
    let card = card_size();
    let per_row = count.min(PER_ROW).min(((output_size.w - 2 * PANEL_PAD + GAP) / (card.w + GAP)).max(1) as usize);
    let rows = count.div_ceil(per_row);
    let w = per_row as i32 * card.w + (per_row as i32 - 1) * GAP + 2 * PANEL_PAD;
    let h = rows as i32 * card.h + (rows as i32 - 1) * GAP + 2 * PANEL_PAD;
    let panel = Rectangle::new(Point::from(((output_size.w - w) / 2, (output_size.h - h) / 2)), Size::from((w, h)));
    let cards = (0..n)
        .map(|i| {
            let (row, col) = (i / per_row, i % per_row);
            let in_row = if row == rows - 1 { count - row * per_row } else { per_row };
            let row_w = in_row as i32 * card.w + (in_row as i32 - 1) * GAP;
            let x = panel.loc.x + (w - row_w) / 2 + col as i32 * (card.w + GAP);
            let y = panel.loc.y + PANEL_PAD + row as i32 * (card.h + GAP);
            Rectangle::new(Point::from((x, y)), card)
        })
        .collect();
    (panel, cards)
}

pub fn card_size() -> Size<i32, Logical> {
    Size::from((THUMB.0 + 2 * CARD_PAD, THUMB.1 + TITLE_ROW + 2 * CARD_PAD))
}

/// Windows front to back, then the minimised ones, the latest first.
fn order(state: &Brasa) -> Vec<Window> {
    let mut v: Vec<Window> = state.space.elements().rev().filter(|w| !crate::shell::is_notification(w)).cloned().collect();
    v.extend(state.minimized.iter().rev().cloned());
    v
}

/// Alt+Tab (or Alt+Shift+Tab): start, or move the pick.
pub fn step(state: &mut Brasa, back: bool) {
    if state.switcher.is_none() {
        let windows = order(state);
        // One window, or none: Alt+Tab goes to the desktop and back.
        if windows.len() <= 1 {
            shell::toggle_desktop(state);
            return;
        }
        let output = state.active_output();
        let cards = windows.into_iter().map(|window| Card { window, picture: None, taken: None, title: None }).collect();
        let started = Instant::now();
        state.switcher = Some(Switcher { cards, index: 0, started, output, shown: false });
        // Show the panel if Alt is still held a moment from now, then draw
        // again now and then for fresh pictures, until this Alt+Tab ends.
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let _ = state.loop_handle.insert_source(Timer::from_duration(SHOW_AFTER), move |_, _, state| match state.switcher.as_mut() {
            Some(s) if s.started == started => {
                s.shown = true;
                state.queue_redraw_all();
                TimeoutAction::ToDuration(REFRESH)
            }
            _ => TimeoutAction::Drop,
        });
    }
    let Some(s) = state.switcher.as_mut() else { return };
    s.cards.retain(|c| c.window.toplevel().is_some_and(|t| t.alive()));
    let n = s.cards.len();
    if n == 0 {
        state.switcher = None;
        return;
    }
    s.index = if back { (s.index + n - 1) % n } else { (s.index + 1) % n };
    state.queue_redraw_all();
}

/// Go to the window picked, and close the panel.
pub fn commit(state: &mut Brasa) {
    let Some(s) = state.switcher.take() else { return };
    if let Some(card) = s.cards.get(s.index) {
        let window = card.window.clone();
        if window.toplevel().is_some_and(|t| t.alive()) {
            if WindowData::with(&window, |d| d.minimized) {
                shell::restore_minimized(state, &window);
            } else {
                shell::focus_window(state, &window, smithay::utils::SERIAL_COUNTER.next_serial());
            }
        }
    }
    state.queue_redraw_all();
}

/// Escape: close the panel, nothing changed.
pub fn cancel(state: &mut Brasa) {
    if state.switcher.take().is_some() {
        state.queue_redraw_all();
    }
}

/// A click while the panel shows: the card under it, if any (global point).
pub fn card_at(state: &Brasa, pos: Point<f64, Logical>) -> Option<usize> {
    let s = state.switcher.as_ref().filter(|s| s.shown)?;
    let output = s.output.as_ref()?;
    let geo = state.space.output_geometry(output)?;
    let (_, cards) = s.layout(geo.size);
    let local = (pos - geo.loc.to_f64()).to_i32_round();
    cards.iter().position(|r| r.contains(local))
}

/// Before drawing a screen: the cards' pictures and titles, when open on it.
pub fn prepare(state: &mut Brasa, output: &Output) {
    let shown_here = state.switcher.as_ref().is_some_and(|s| s.shown && s.output.as_ref().is_none_or(|o| o == output));
    if !shown_here {
        return;
    }
    let scale = output.current_scale().fractional_scale();
    let Brasa { backend, theme, painter, switcher, .. } = state;
    let Some(s) = switcher.as_mut() else { return };
    for card in &mut s.cards {
        let title = window_title(&card.window);
        if card.title.as_ref().is_none_or(|(t, _)| *t != title) {
            let buffer = painter.paint_label(theme, &title, THUMB.0, TITLE_ROW, scale.ceil() as i32);
            card.title = Some((title, buffer));
        }
        if card.taken.is_none_or(|t| t.elapsed() >= REFRESH) {
            let Some(renderer) = backend.renderer() else { continue };
            card.picture = picture(renderer, theme, &card.window, scale).map(|(t, size)| (t, size, Id::new()));
            card.taken = Some(Instant::now());
        }
    }
}

fn window_title(window: &Window) -> String {
    let Some(toplevel) = window.toplevel() else { return String::new() };
    smithay::wayland::compositor::with_states(toplevel.wl_surface(), |states| {
        states
            .data_map
            .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
            .and_then(|d| {
                let d = d.lock().unwrap();
                d.title.clone().filter(|t| !t.is_empty()).or_else(|| d.app_id.clone())
            })
            .unwrap_or_default()
    })
}

/// The whole window (title bar too) scaled to fit the card's picture area.
fn picture(renderer: &mut GlesRenderer, theme: &crate::theme::Theme, window: &Window, output_scale: f64) -> Option<(GlesTexture, Size<i32, Physical>)> {
    let geo = window.geometry();
    let top = if shell::has_titlebar(window) { TITLEBAR_HEIGHT } else { 0 };
    let frame = Size::<i32, Logical>::from((geo.size.w, geo.size.h + top));
    if frame.w <= 0 || frame.h <= 0 {
        return None;
    }
    let fit = (THUMB.0 as f64 / frame.w as f64).min(THUMB.1 as f64 / frame.h as f64).min(1.0);
    let scale = fit * output_scale;
    let size: Size<i32, Physical> = Size::from(((frame.w as f64 * scale).round().max(1.0) as i32, (frame.h as f64 * scale).round().max(1.0) as i32));
    let elements = crate::render::preview_parts(renderer, theme, window, scale, size);
    let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, Size::from((size.w, size.h))).ok()?;
    {
        let mut fb = renderer.bind(&mut texture).ok()?;
        // At the picture's scale: pieces are sized by the scale they are drawn at.
        let mut tracker = OutputDamageTracker::new(size, scale, Transform::Normal);
        tracker.render_output(renderer, &mut fb, 0, &elements, [0.0, 0.0, 0.0, 0.0]).ok()?;
    }
    Some((texture, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_sit_centred_inside_the_panel_in_rows() {
        let screen = Size::from((1920, 1080));
        let (panel, cards) = layout(3, screen);
        assert_eq!(panel.loc.x * 2 + panel.size.w, 1920);
        assert_eq!(panel.loc.y * 2 + panel.size.h, 1080);
        assert_eq!(cards.len(), 3);
        assert!(cards.iter().all(|c| panel.contains_rect(*c)));
        assert!(cards.windows(2).all(|p| p[0].loc.x + p[0].size.w + GAP == p[1].loc.x));
        // Eight: six on the first row, two centred on the second.
        let (panel, cards) = layout(8, screen);
        assert_eq!(cards[6].loc.y, cards[7].loc.y);
        assert!(cards[6].loc.y > cards[0].loc.y);
        let left = cards[6].loc.x - panel.loc.x;
        let right = panel.loc.x + panel.size.w - (cards[7].loc.x + cards[7].size.w);
        assert_eq!(left, right);
        // A narrow screen: fewer a row, still on it.
        let (panel, _) = layout(6, Size::from((800, 600)));
        assert!(panel.loc.x >= 0 && panel.size.w <= 800);
    }
}
