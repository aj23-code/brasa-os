//! The dock's window previews: a strip of live pictures of an app's windows
//! above its icon, one card per window with its title and a close button.
//!
//! It opens when the pointer rests on the icon of an app with windows, or at
//! once when that icon is clicked and the app has several (then picking one
//! is the point); it closes a moment after the pointer leaves both the icon
//! and the strip, or when a window is picked. The pictures come from the
//! compositor (Brasa's window-preview protocol) a few times a second while it
//! is open; without them each card shows the app's icon.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use iced::widget::{button, column, container, image, mouse_area, row, Space};
use iced::{border, Alignment, Background, Border, Color, Element, Length};
use kindling::metrics::{radius, text as type_scale};
use kindling::{icon, space, Icon, Mode};

use crate::toplevels::Toplevel;
use crate::Message;

/// A card: the picture and the title row over it.
pub const CARD_WIDTH: f32 = 208.0;
const THUMB_WIDTH: f32 = CARD_WIDTH - 2.0 * space::SM;
const THUMB_HEIGHT: f32 = 120.0;
const TITLE_HEIGHT: f32 = 22.0;
/// At most this many cards (more windows are in the icon's menu).
pub const MAX_CARDS: usize = 8;
/// How long the pointer rests on an icon before its strip opens.
pub const HOVER_DELAY: Duration = Duration::from_millis(450);
/// How long after the pointer leaves the icon and strip it closes.
pub const LEAVE_DELAY: Duration = Duration::from_millis(300);
/// How often, while open, the strip asks for new pictures.
pub const REFRESH: Duration = Duration::from_millis(150);
/// Pictures are asked for at this size (buffer pixels), for sharp cards on
/// scaled screens.
pub const PICTURE_SIZE: (u32, u32) = (2 * THUMB_WIDTH as u32, 2 * THUMB_HEIGHT as u32);

pub struct Strip {
    /// The dock app (index into the dock's apps).
    pub app: usize,
    pub opened: kindling::transform::Entrance,
    /// The pointer is over the strip.
    pub pointer: bool,
    /// When the pointer left both the strip and the icon.
    pub left: Option<Instant>,
}

impl Strip {
    pub fn open(app: usize) -> Strip {
        let opened = kindling::transform::Entrance::start(kindling::motion::duration::BASE, kindling::motion::Curve::Spring(kindling::motion::Spring::SNAPPY));
        Strip { app, opened, pointer: false, left: None }
    }
}

/// A window's picture as the dock holds it: the number it came with, so a
/// new one is turned into an image only once.
pub struct Picture {
    pub generation: u64,
    pub handle: image::Handle,
}

/// The strip's size for `cards` cards, and the gap under it (logical px).
pub fn size(cards: usize) -> (f32, f32) {
    let n = cards.clamp(1, MAX_CARDS) as f32;
    let width = n * CARD_WIDTH + (n - 1.0) * space::XS + 2.0 * space::SM;
    let height = 2.0 * space::SM + 2.0 * space::SM + TITLE_HEIGHT + space::XS + THUMB_HEIGHT + space::SM;
    (width, height)
}

/// The strip: cards for `windows`, centred over `center` (px from the left
/// of a surface `width` wide), growing in as it opens.
pub fn view<'a>(mode: Mode, strip: &Strip, windows: &[&'a Toplevel], pictures: &HashMap<u64, Picture>, app_icon: Element<'a, Message>, width: f32, center: f32) -> Element<'a, Message> {
    let p = strip.opened.progress();
    let mut cards = row![].spacing(space::XS);
    let mut icon_slot = Some(app_icon);
    for (k, w) in windows.iter().take(MAX_CARDS).enumerate() {
        let picture: Element<'a, Message> = match pictures.get(&w.id) {
            Some(pic) => image(pic.handle.clone()).width(THUMB_WIDTH).height(THUMB_HEIGHT).content_fit(iced::ContentFit::Contain).into(),
            // No picture (yet): the app's icon (only the first card has it to
            // hand; the others stay plain until their picture comes).
            None => match icon_slot.take() {
                Some(icon) => container(icon).center_x(THUMB_WIDTH).center_y(THUMB_HEIGHT).into(),
                None => Space::new().width(THUMB_WIDTH).height(THUMB_HEIGHT).into(),
            },
        };
        let delay = Duration::from_millis(25 * k as u64);
        let pk = strip.opened.progress_after(delay);
        let card = kindling::transform::transform(card(mode, w, picture)).offset(0.0, 10.0 * (1.0 - pk)).scale(0.94 + 0.06 * pk);
        cards = cards.push(card);
    }
    let (strip_w, _) = size(windows.len());
    let left = (center - strip_w / 2.0).clamp(0.0, (width - strip_w).max(0.0));
    let glass = container(cards).padding(space::SM).style(kindling::glass_style(mode, kindling::Material::Regular, radius::LG));
    let glass = mouse_area(glass).on_enter(Message::StripPointer(true)).on_exit(Message::StripPointer(false));
    let grown = kindling::transform::transform(glass).scale(0.92 + 0.08 * p).offset(0.0, 12.0 * (1.0 - p));
    container(column![grown, Space::new().height(space::SM)])
        .padding(iced::Padding { left, ..iced::Padding::ZERO })
        .width(Length::Fill)
        .into()
}

/// One window's card: its title and close button, its picture; the focused
/// window's card is outlined. Clicking it brings that window up.
fn card<'a>(mode: Mode, w: &'a Toplevel, picture: Element<'a, Message>) -> Element<'a, Message> {
    let palette = mode.palette();
    let close = button(container(icon(Icon::Close, kindling::icons::Weight::Bold, 10.0, palette.text.primary)).center(Length::Fill))
        .width(20)
        .height(20)
        .padding(0)
        .on_press(Message::CloseWindow(w.id))
        .style(move |_theme, status| {
            let p = mode.palette();
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hot { p.control_hover } else { Color::TRANSPARENT })),
                text_color: p.text.primary,
                border: border::rounded(radius::PILL),
                ..button::Style::default()
            }
        });
    let title = kindling::styled(w.title.as_str(), type_scale::FOOTNOTE).wrapping(iced::widget::text::Wrapping::None);
    let top = row![container(title).width(Length::Fill).clip(true), close].spacing(space::XS).align_y(Alignment::Center).height(TITLE_HEIGHT);
    let thumb = container(picture).width(THUMB_WIDTH).height(THUMB_HEIGHT).clip(true).style(move |_theme| container::Style {
        border: border::rounded(radius::MD - 4.0),
        ..container::Style::default()
    });
    let focused = w.activated && !w.minimized;
    button(column![top, thumb].spacing(space::XS))
        .width(CARD_WIDTH)
        .padding(space::SM)
        .on_press(Message::PickWindow(w.id))
        .style(move |_theme, status| {
            let p = mode.palette();
            let hot = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(if hot { p.control_hover } else { Color::TRANSPARENT })),
                text_color: p.text.primary,
                border: Border {
                    color: if focused { p.accent.fill } else { Color::TRANSPARENT },
                    width: if focused { 2.0 } else { 0.0 },
                    radius: radius::MD.into(),
                },
                ..button::Style::default()
            }
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_strip_grows_with_its_cards_up_to_the_most() {
        let (one, h) = size(1);
        let (two, _) = size(2);
        assert_eq!(two - one, CARD_WIDTH + space::XS);
        assert_eq!(size(0).0, one);
        assert_eq!(size(50).0, size(MAX_CARDS).0);
        assert!(h > THUMB_HEIGHT + TITLE_HEIGHT);
    }
}
