//! Sound, through PipeWire (`brasa_services::sound`, WirePlumber's wpctl):
//! where sound goes and comes from, their volumes, and each app playing
//! sound with its own volume.
//!
//! Sliders change the volume when let go (dragging only moves the slider), so
//! a drag doesn't start a stream of wpctl calls.

use std::collections::HashMap;

use iced::widget::{column, row, Space};
use iced::{Alignment, Element, Length, Task};
use kindling::components::{self as k};
use kindling::{space, ButtonKind, Icon, Look};
use services::sound::{self, Output};

use crate::ui;

/// Which volume a slider moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Knob {
    Output,
    Input,
    App(u32),
}

#[derive(Clone, Debug)]
pub enum Message {
    State(sound::State),
    Choose(Output),
    Slide(Knob, f32),
    Release(Knob),
    Mute(Knob, bool),
    Done,
}

/// A device in a dropdown, shown by its name.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice(Output);

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.name)
    }
}

#[derive(Default)]
pub struct Page {
    state: sound::State,
    /// Slider positions while dragging, before they are applied.
    dragging: HashMap<Knob, f32>,
}

impl Page {
    fn volume(&self, knob: Knob) -> f32 {
        if let Some(v) = self.dragging.get(&knob) {
            return *v;
        }
        match knob {
            Knob::Output => self.state.volume,
            Knob::Input => self.state.input_volume,
            Knob::App(id) => self.state.streams.iter().find(|s| s.id == id).map(|s| s.volume).unwrap_or(1.0),
        }
        .min(1.0)
    }

    fn muted(&self, knob: Knob) -> bool {
        match knob {
            Knob::Output => self.state.muted,
            Knob::Input => self.state.input_muted,
            Knob::App(id) => self.state.streams.iter().any(|s| s.id == id && s.muted),
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::State(state) => self.state = state,
            Message::Choose(o) => return Task::perform(sound::set_default(o.id), |_| Message::Done),
            Message::Slide(knob, v) => {
                self.dragging.insert(knob, v);
            }
            Message::Release(knob) => {
                let Some(v) = self.dragging.remove(&knob) else { return Task::none() };
                // Keep showing where it was let go until the new state arrives.
                match knob {
                    Knob::Output => self.state.volume = v,
                    Knob::Input => self.state.input_volume = v,
                    Knob::App(id) => {
                        if let Some(s) = self.state.streams.iter_mut().find(|s| s.id == id) {
                            s.volume = v;
                        }
                    }
                }
                return match knob {
                    Knob::Output => Task::perform(sound::set_volume(v), |_| Message::Done),
                    Knob::Input => Task::perform(sound::set_input_volume(v), |_| Message::Done),
                    Knob::App(id) => Task::perform(sound::set_stream_volume(id, v), |_| Message::Done),
                };
            }
            Message::Mute(knob, muted) => {
                return match knob {
                    Knob::Output => Task::perform(sound::set_muted(muted), |_| Message::Done),
                    Knob::Input => Task::perform(sound::set_input_muted(muted), |_| Message::Done),
                    Knob::App(id) => Task::perform(sound::set_stream_muted(id, muted), |_| Message::Done),
                };
            }
            Message::Done => {}
        }
        Task::none()
    }

    /// A volume slider with its mute button and the level in per cent.
    fn volume_row<'a>(&'a self, look: Look, knob: Knob, speaker: bool) -> Element<'a, Message> {
        let muted = self.muted(knob);
        let v = self.volume(knob);
        let glyph = match (speaker, muted) {
            (true, true) => Icon::SpeakerMuted,
            (true, false) if v < 0.34 => Icon::SpeakerLow,
            (true, false) => Icon::SpeakerHigh,
            (false, _) => Icon::Microphone,
        };
        let kind = if muted { ButtonKind::Primary } else { ButtonKind::Ghost };
        let level = if muted { "Muted".to_string() } else { format!("{:.0}%", v * 100.0) };
        row![
            k::icon_button(look, kind, glyph, Message::Mute(knob, !muted)),
            k::slider_bar(look, v, move |x| Message::Slide(knob, x)).on_release(Message::Release(knob)).width(Length::Fill),
            iced::widget::container(ui::note(look, level)).width(56),
        ]
        .spacing(space::MD)
        .align_y(Alignment::Center)
        .into()
    }

    fn device_card<'a>(&'a self, look: Look, heading: &'a str, devices: &'a [Output], knob: Knob, speaker: bool, none: &'a str) -> Element<'a, Message> {
        let mut card = column![ui::heading(heading)].spacing(space::SM);
        if devices.is_empty() {
            return card.push(ui::note(look, none)).into();
        }
        let choices: Vec<Choice> = devices.iter().cloned().map(Choice).collect();
        let chosen = choices.iter().find(|c| c.0.default).cloned();
        card = card.push(ui::setting(look, "Device", k::dropdown(look, choices, chosen, |c: Choice| Message::Choose(c.0)).width(300)));
        card.push(self.volume_row(look, knob, speaker)).into()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let s = &self.state;
        let mut page = column![
            ui::title("Sound"),
            ui::card(look, self.device_card(look, "Output", &s.outputs, Knob::Output, true, "No speakers or headphones found.")),
            ui::card(look, self.device_card(look, "Input", &s.inputs, Knob::Input, false, "No microphones found.")),
        ]
        .spacing(space::LG);
        let mut apps = column![ui::heading("Apps")].spacing(space::SM);
        if s.streams.is_empty() {
            apps = apps.push(ui::note(look, "No apps are playing sound."));
        }
        for stream in &s.streams {
            apps = apps.push(column![kindling::styled(stream.name.as_str(), kindling::metrics::text::BODY), self.volume_row(look, Knob::App(stream.id), true)].spacing(space::XS));
        }
        page = page.push(ui::card(look, apps));
        page.push(Space::new()).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_waits_for_release() {
        let mut page = Page::default();
        page.state.volume = 0.5;
        let _ = page.update(Message::Slide(Knob::Output, 0.8));
        assert_eq!(page.volume(Knob::Output), 0.8);
        assert_eq!(page.state.volume, 0.5);
        let _ = page.update(Message::Release(Knob::Output));
        assert_eq!(page.state.volume, 0.8);
        assert!(page.dragging.is_empty());
    }
}
