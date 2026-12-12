//! Notification popups: the `notifications` part runs Brasa's notification
//! server (brasa-services) and shows each new notification as a glass card at
//! the top right, under the menu bar. Also the text helpers the bar's
//! Notifications menu shares.

use std::time::Instant;

use chrono::{DateTime, Local, TimeZone};
use iced::widget::{column, container, image, mouse_area};
use iced::{Element, Length};
use kindling::shell::{self, Notice, NOTIFICATION_ICON, NOTIFICATION_WIDTH};
use kindling::{space, Icon, Look};
use services::notifications::Notification;

use crate::apps::{self, AppIcon};
use crate::Message;

/// Popups on screen at once (older ones stay in the Notifications menu).
pub const MAX: usize = 4;
/// Room around the cards for their shadows.
const SIDE: f32 = space::LG;
const TOP: f32 = space::SM;
const BOTTOM: f32 = 20.0;
/// Characters per line of body text in a popup, roughly (for sizing the card).
const PER_LINE: usize = 44;
const BODY_LINES: usize = 3;

enum Picture {
    Pixels(image::Handle),
    Icon(AppIcon),
}

pub struct Popup {
    pub n: Notification,
    picture: Picture,
    body: String,
    /// When it leaves; `None` stays until dismissed.
    pub until: Option<Instant>,
    /// Under the pointer: it waits.
    pub hovered: bool,
}

impl Popup {
    pub fn new(n: Notification) -> Self {
        let picture = match &n.image {
            Some(img) => Picture::Pixels(image::Handle::from_rgba(img.width, img.height, img.rgba.to_vec())),
            None => Picture::Icon(match apps::notification_icon(&n.image_path, "", "") {
                AppIcon::Missing => apps::notification_icon(&n.icon, &n.desktop_entry, &n.app),
                found => found,
            }),
        };
        Popup {
            body: clip_lines(&n.body, PER_LINE, BODY_LINES),
            until: n.timeout.map(|t| Instant::now() + t),
            hovered: false,
            picture,
            n,
        }
    }

    /// Card height in desk px: what `notice` lays out for this text.
    fn height(&self, look: Look) -> f32 {
        let mut text = 18.0 + 2.0 + 20.0;
        let lines = wrapped_lines(&self.body, PER_LINE);
        if lines > 0 {
            text += 2.0 + 18.0 * lines as f32;
        }
        if self.n.buttons().next().is_some() {
            text += 2.0 + space::XS + look.control();
        }
        2.0 * space::MD + text.max(NOTIFICATION_ICON)
    }

    fn view(&self, look: Look) -> Element<'_, Message> {
        let n = &self.n;
        let picture: Element<'_, Message> = match &self.picture {
            Picture::Pixels(h) => image(h.clone()).width(NOTIFICATION_ICON).height(NOTIFICATION_ICON).into(),
            Picture::Icon(i) => i.view(look.theme, NOTIFICATION_ICON, Icon::Notifications),
        };
        let notice = Notice {
            icon: picture,
            app: if n.app.is_empty() { "Notification" } else { &n.app },
            when: "now".into(),
            summary: &n.summary,
            body: self.body.clone(),
            actions: n.buttons().map(|(key, label)| (label.as_str(), Message::PopupAction(n.id, key.clone()))).collect(),
            on_close: Message::PopupClose(n.id),
        };
        let card = shell::notification_popup(look, shell::notice(look, notice)).height(self.height(look));
        mouse_area(card)
            .on_press(Message::PopupOpen(n.id))
            .on_enter(Message::PopupHover(n.id, true))
            .on_exit(Message::PopupHover(n.id, false))
            .into()
    }
}

/// Surface size in desk px for these popups (1 px tall when there are none).
pub fn surface_size(popups: &[Popup], look: Look) -> (f32, f32) {
    let width = NOTIFICATION_WIDTH + 2.0 * SIDE;
    if popups.is_empty() {
        return (width, 1.0);
    }
    let cards: f32 = popups.iter().map(|p| p.height(look)).sum();
    (width, TOP + cards + space::SM * (popups.len() - 1) as f32 + BOTTOM)
}

pub fn view(popups: &[Popup], look: Look) -> Element<'_, Message> {
    let cards = column(popups.iter().map(|p| p.view(look))).spacing(space::SM);
    container(cards)
        .padding(iced::Padding { top: TOP, right: SIDE, bottom: BOTTOM, left: SIDE })
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

/// Lines `s` takes when wrapped at about `per_line` characters.
fn wrapped_lines(s: &str, per_line: usize) -> usize {
    if s.is_empty() {
        return 0;
    }
    s.lines().map(|l| l.chars().count().max(1).div_ceil(per_line)).sum()
}

/// `s` cut to `max_lines` wrapped lines, ending in "…" when cut.
pub fn clip_lines(s: &str, per_line: usize, max_lines: usize) -> String {
    let mut out = String::new();
    let mut left = max_lines;
    for (i, line) in s.lines().enumerate() {
        if left == 0 {
            out.push('…');
            break;
        }
        if i > 0 {
            out.push('\n');
        }
        let len = line.chars().count();
        let takes = len.max(1).div_ceil(per_line);
        if takes > left {
            let keep = left * per_line - 1;
            out.extend(line.chars().take(keep));
            out.push('…');
            return out.trim_end_matches('\n').to_string();
        }
        out.push_str(line);
        left -= takes;
    }
    out
}

/// When a notification arrived, short: "now", "5 min", "14:02", "3 Dec".
pub fn when(received: u64, now: DateTime<Local>) -> String {
    let Some(then) = Local.timestamp_opt(received as i64, 0).single() else { return String::new() };
    let ago = (now - then).num_seconds().max(0);
    if ago < 60 {
        "now".into()
    } else if ago < 3600 {
        format!("{} min", ago / 60)
    } else if then.date_naive() == now.date_naive() {
        then.format("%H:%M").to_string()
    } else {
        then.format("%-d %b").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_text_is_cut_to_whole_lines() {
        assert_eq!(clip_lines("short", 10, 2), "short");
        assert_eq!(clip_lines("abcdefghij0123456789xyz", 10, 2), "abcdefghij012345678…");
        assert_eq!(clip_lines("one\ntwo\nthree", 10, 2), "one\ntwo…");
        assert_eq!(wrapped_lines("", 10), 0);
        assert_eq!(wrapped_lines("abcdefghijk\nx", 10), 3);
    }

    #[test]
    fn times_read_short() {
        let now = Local.with_ymd_and_hms(2026, 12, 12, 15, 0, 0).unwrap();
        let secs = |t: DateTime<Local>| t.timestamp() as u64;
        assert_eq!(when(secs(now), now), "now");
        assert_eq!(when(secs(now - chrono::Duration::minutes(5)), now), "5 min");
        assert_eq!(when(secs(Local.with_ymd_and_hms(2026, 12, 12, 9, 7, 0).unwrap()), now), "09:07");
        assert_eq!(when(secs(Local.with_ymd_and_hms(2026, 12, 3, 9, 7, 0).unwrap()), now), "3 Dec");
    }
}
