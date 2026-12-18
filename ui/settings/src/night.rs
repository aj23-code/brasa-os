//! Night light, on the Displays page: on or off, how warm, and from when to
//! when (the settings file's `[night_light]`; the compositor applies it
//! within half a second, easing in and out over half an hour).

use iced::widget::{column, container, row};
use iced::{Alignment, Element, Length};
use kindling::components::{self as k};
use kindling::{space, Look};

use crate::ui;

/// Times to choose from: every half hour.
fn times() -> Vec<String> {
    (0..48).map(|i| format!("{:02}:{:02}", i / 2, (i % 2) * 30)).collect()
}

#[derive(Clone, Debug)]
pub enum Message {
    Enabled(bool),
    Warmth(f32),
    From(String),
    To(String),
}

pub struct Page {
    night: config::NightLight,
    problem: Option<String>,
}

impl Page {
    pub fn load() -> Page {
        let (settings, problem) = config::load_from(&config::path());
        Page { night: settings.night_light, problem: problem.map(|p| format!("The settings file couldn't be read: {p}")) }
    }

    pub fn update(&mut self, message: Message) {
        match message {
            Message::Enabled(on) => self.night.enabled = on,
            // The slider runs cool to warm; kelvin the other way.
            Message::Warmth(w) => self.night.warmth = (6000.0 - w * 3000.0).round() as u32 / 100 * 100,
            Message::From(t) => self.night.from = t,
            Message::To(t) => self.night.to = t,
        }
        self.problem = save(&self.night).err();
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let n = &self.night;
        let mut card = column![
            ui::heading("Night light"),
            ui::setting(look, "Warmer colours in the evening", k::toggle(look, n.enabled, Message::Enabled)),
        ]
        .spacing(space::SM);
        if n.enabled {
            let warmth = ((6000.0 - n.warmth as f32) / 3000.0).clamp(0.0, 1.0);
            card = card.push(
                row![
                    container(kindling::styled("Warmth", kindling::metrics::text::BODY)).width(180),
                    k::slider_bar(look, warmth, Message::Warmth).width(Length::Fill),
                    container(ui::note(look, format!("{} K", n.warmth))).width(96),
                ]
                .spacing(space::MD)
                .align_y(Alignment::Center),
            );
            card = card.push(ui::setting(look, "From", k::dropdown(look, times(), Some(n.from.clone()), Message::From).width(120)));
            card = card.push(ui::setting(look, "To", k::dropdown(look, times(), Some(n.to.clone()), Message::To).width(120)));
            card = card.push(ui::note(look, "The screens warm up over half an hour from the start, and cool back down over the half hour before the end."));
        }
        let mut page = column![ui::card(look, card)].spacing(space::SM);
        if let Some(problem) = &self.problem {
            page = page.push(ui::note(look, problem.as_str()));
        }
        page.into()
    }
}

/// Write the night light, keeping everything else in the file.
fn save(night: &config::NightLight) -> Result<(), String> {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        return Err(format!("Not saved, because the settings file couldn't be read: {problem}"));
    }
    settings.night_light = night.clone();
    config::save_to(&path, &settings).map_err(|e| format!("Not saved: {e}"))
}
