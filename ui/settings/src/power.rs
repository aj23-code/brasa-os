//! Power: the battery (on computers with one), the power mode
//! (power-profiles-daemon), how long before the computer sleeps when no one
//! uses it, and what the power button and a laptop's lid do. Saved to the
//! settings file; the compositor carries them out.

use iced::widget::column;
use iced::{Element, Task};
use kindling::components::{self as k};
use kindling::{space, Look};
use config::PowerAction;
use services::power;

use crate::lock::{choices, Wait};
use crate::ui;

const SLEEP: [u64; 9] = [300, 600, 900, 1200, 1800, 2700, 3600, 7200, 0];

/// A power action in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice(pub PowerAction);

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            PowerAction::Sleep => "Sleep",
            PowerAction::ShutDown => "Shut down",
            PowerAction::Lock => "Lock the screen",
            PowerAction::Nothing => "Do nothing",
        })
    }
}

const BUTTON: [Choice; 4] = [Choice(PowerAction::ShutDown), Choice(PowerAction::Sleep), Choice(PowerAction::Lock), Choice(PowerAction::Nothing)];
const LID: [Choice; 3] = [Choice(PowerAction::Sleep), Choice(PowerAction::Lock), Choice(PowerAction::Nothing)];

/// Power-profiles-daemon's names, in words.
fn profile_label(name: &str) -> &str {
    match name {
        "power-saver" => "Power saver",
        "balanced" => "Balanced",
        "performance" => "Performance",
        other => other,
    }
}

#[derive(Clone, Debug)]
pub enum Message {
    State(power::State),
    Profile(usize),
    SleepAfter(Wait),
    Button(Choice),
    Lid(Choice),
    Done(Result<(), String>),
}

pub struct Page {
    state: power::State,
    sleep_after: u64,
    power: config::Power,
    lid: bool,
    problem: Option<String>,
}

/// Does this computer have a lid (a laptop)?
fn has_lid() -> bool {
    std::fs::read_dir("/proc/acpi/button/lid").map(|mut d| d.next().is_some()).unwrap_or(false)
}

impl Page {
    pub fn load() -> Page {
        let (s, _) = config::load_from(&config::path());
        Page { state: power::State::default(), sleep_after: s.idle.sleep_after, power: s.power, lid: has_lid(), problem: None }
    }

    fn save(&mut self) {
        let path = config::path();
        let (mut settings, problem) = config::load_from(&path);
        if let Some(p) = problem {
            self.problem = Some(format!("Not saved, because the settings file couldn't be read: {p}"));
            return;
        }
        settings.idle.sleep_after = self.sleep_after;
        settings.power = self.power.clone();
        self.problem = config::save_to(&path, &settings).err().map(|e| format!("Not saved: {e}"));
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::State(state) => self.state = state,
            Message::Profile(i) => {
                if let Some(name) = self.state.profiles.get(i).cloned() {
                    self.state.profile = Some(name.clone());
                    return Task::perform(power::set_profile(name), |r| Message::Done(r.map_err(|e| e.to_string())));
                }
            }
            Message::SleepAfter(w) => {
                self.sleep_after = w.0;
                self.save();
            }
            Message::Button(c) => {
                self.power.power_button = c.0;
                self.save();
            }
            Message::Lid(c) => {
                self.power.lid = c.0;
                self.save();
            }
            Message::Done(Ok(())) => {}
            Message::Done(Err(e)) => self.problem = Some(e),
        }
        Task::none()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let mut page = column![ui::title("Power")].spacing(space::LG);
        if let Some(p) = &self.problem {
            page = page.push(ui::problem(look, p.clone()));
        }
        if let Some(b) = &self.state.battery {
            let state = if b.full {
                "Full".to_string()
            } else if b.charging {
                match b.minutes_left {
                    Some(m) => format!("Charging · full in {}", minutes(m)),
                    None => "Charging".into(),
                }
            } else {
                match b.minutes_left {
                    Some(m) => format!("{} left", minutes(m)),
                    None => "On battery".into(),
                }
            };
            page = page.push(ui::card(look, column![ui::heading("Battery"), ui::setting(look, format!("{}%", b.percent), ui::note(look, state))].spacing(space::SM)));
        }
        if !self.state.profiles.is_empty() {
            let labels: Vec<&str> = self.state.profiles.iter().map(|p| profile_label(p)).collect();
            let chosen = self.state.profile.as_ref().and_then(|p| self.state.profiles.iter().position(|x| x == p)).unwrap_or(0);
            page = page.push(ui::card(
                look,
                column![
                    ui::heading("Power mode"),
                    k::segmented(look, &labels, chosen, Message::Profile),
                    ui::note(look, "Power saver runs cooler and quieter and makes a battery last longer; Performance is for games and heavy work."),
                ]
                .spacing(space::SM),
            ));
        }
        let mut when = column![
            ui::heading("When not in use"),
            ui::setting(look, "Sleep after", k::dropdown(look, choices(&SLEEP, self.sleep_after), Some(Wait(self.sleep_after)), Message::SleepAfter).width(220)),
            ui::setting(look, "Power button", k::dropdown(look, BUTTON, Some(Choice(self.power.power_button)), Message::Button).width(220)),
        ]
        .spacing(space::SM);
        if self.lid {
            when = when.push(ui::setting(look, "Closing the lid", k::dropdown(look, LID, Some(Choice(self.power.lid)), Message::Lid).width(220)));
            when = when.push(ui::note(look, "With another screen on, closing the lid leaves the computer running."));
        }
        page.push(ui::card(look, when)).into()
    }
}

fn minutes(m: u32) -> String {
    match (m / 60, m % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(minutes(45), "45 min");
        assert_eq!(minutes(120), "2 h");
        assert_eq!(minutes(135), "2 h 15 min");
        assert_eq!(profile_label("power-saver"), "Power saver");
        assert_eq!(Choice(PowerAction::ShutDown).to_string(), "Shut down");
    }
}
