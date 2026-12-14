//! Screen lock: how long the computer waits, with no one using it, before it
//! locks and before the screens turn off (the `[idle]` times in the settings
//! file). A change is saved straight away; the compositor picks it up within
//! half a second.

use iced::widget::column;
use iced::Element;
use kindling::components::{self as k};
use kindling::metrics::text as type_scale;
use kindling::{space, styled, Look};

use crate::ui;

/// A wait in seconds, 0 meaning never.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Wait(pub u64);

impl std::fmt::Display for Wait {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = self.0;
        match s {
            0 => f.write_str("Never"),
            s if s % 3600 == 0 => write!(f, "{} hour{}", s / 3600, if s == 3600 { "" } else { "s" }),
            s if s % 60 == 0 => write!(f, "{} minute{}", s / 60, if s == 60 { "" } else { "s" }),
            s => write!(f, "{s} seconds"),
        }
    }
}

pub const LOCK: [u64; 9] = [60, 120, 300, 600, 900, 1800, 3600, 7200, 0];
const SCREEN_OFF: [u64; 9] = [60, 120, 300, 600, 900, 1800, 3600, 7200, 0];
const SCREEN_OFF_LOCKED: [u64; 7] = [10, 30, 60, 120, 300, 600, 0];

/// The choices, with the current value added if it isn't one of them (set by
/// hand in the file), in order with Never last.
pub fn choices(standard: &[u64], current: u64) -> Vec<Wait> {
    let mut list: Vec<Wait> = standard.iter().copied().map(Wait).collect();
    if !list.contains(&Wait(current)) {
        list.push(Wait(current));
    }
    list.sort_by_key(|w| if w.0 == 0 { u64::MAX } else { w.0 });
    list
}

#[derive(Clone, Debug)]
pub enum Message {
    LockAfter(Wait),
    ScreenOffAfter(Wait),
    ScreenOffWhenLocked(Wait),
}

pub struct Page {
    idle: config::Idle,
    problem: Option<String>,
}

impl Page {
    pub fn load() -> Page {
        let (settings, problem) = config::load_from(&config::path());
        Page { idle: settings.idle, problem: problem.map(|p| format!("The settings file couldn't be read, so these are the defaults: {p}")) }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::LockAfter(w) => self.idle.lock_after = w.0,
            Message::ScreenOffAfter(w) => self.idle.screen_off_after = w.0,
            Message::ScreenOffWhenLocked(w) => self.idle.screen_off_when_locked = w.0,
        }
        self.problem = save(&self.idle).err();
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let p = look.theme.palette();
        let i = &self.idle;
        let times = column![
            ui::setting(look, "Lock after", k::dropdown(look, choices(&LOCK, i.lock_after), Some(Wait(i.lock_after)), Message::LockAfter).width(200)),
            ui::setting(look, "Turn screens off after", k::dropdown(look, choices(&SCREEN_OFF, i.screen_off_after), Some(Wait(i.screen_off_after)), Message::ScreenOffAfter).width(200)),
            ui::setting(look, "When locked, turn screens off after", k::dropdown(look, choices(&SCREEN_OFF_LOCKED, i.screen_off_when_locked), Some(Wait(i.screen_off_when_locked)), Message::ScreenOffWhenLocked).width(200)),
        ]
        .spacing(space::MD);
        let mut page = column![
            ui::title("Screen lock"),
            ui::card(look, times),
            styled("Times count from the last use of the keyboard, mouse or touchpad. A video playing in a window on screen keeps the screens on.", type_scale::FOOTNOTE).color(p.text.secondary),
        ]
        .spacing(space::LG);
        if let Some(problem) = &self.problem {
            page = page.push(styled(problem.as_str(), type_scale::BODY).color(p.status.danger));
        }
        page.into()
    }
}

/// Write the idle times, keeping everything else in the file.
fn save(idle: &config::Idle) -> Result<(), String> {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        return Err(format!("Not saved, because the settings file couldn't be read: {problem}"));
    }
    // Only these three: the Power page keeps the sleep time in [idle] too.
    settings.idle.lock_after = idle.lock_after;
    settings.idle.screen_off_after = idle.screen_off_after;
    settings.idle.screen_off_when_locked = idle.screen_off_when_locked;
    config::save_to(&path, &settings).map_err(|e| format!("Not saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_read_plainly() {
        assert_eq!(Wait(0).to_string(), "Never");
        assert_eq!(Wait(30).to_string(), "30 seconds");
        assert_eq!(Wait(60).to_string(), "1 minute");
        assert_eq!(Wait(300).to_string(), "5 minutes");
        assert_eq!(Wait(3600).to_string(), "1 hour");
        assert_eq!(Wait(7200).to_string(), "2 hours");
    }

    #[test]
    fn a_hand_set_time_is_kept_in_the_list() {
        let list = choices(&LOCK, 45);
        assert_eq!(list.first(), Some(&Wait(45)));
        assert_eq!(list.last(), Some(&Wait(0)));
        assert_eq!(choices(&LOCK, 300).len(), LOCK.len());
    }
}
