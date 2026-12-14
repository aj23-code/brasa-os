//! Bluetooth, through BlueZ (`brasa_services::bluetooth`): on or off, what
//! other devices see this computer as, paired devices (connect, disconnect,
//! forget) and devices nearby to pair with. The page looks for nearby devices
//! while it is open.
//!
//! The bar stays the pairing agent: when a device shows a code to confirm,
//! the bar's Bluetooth menu opens by itself and asks.

use iced::widget::{column, row, Space};
use iced::{Alignment, Element, Length, Task};
use kindling::components::{self as k};
use kindling::{space, ButtonKind, Icon, Look};
use services::bluetooth::{self, Device};

use crate::ui;

#[derive(Clone, Debug)]
pub enum Message {
    State(bluetooth::State),
    Power(bool),
    Name(String),
    Rename,
    Toggle(Device),
    Pair(Device),
    Remove(Device),
    Done(Result<(), String>),
}

#[derive(Default)]
pub struct Page {
    state: bluetooth::State,
    name: String,
    /// Pairing with this device now.
    pairing: Option<String>,
    problem: Option<String>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// What kind of device, in words, from BlueZ's icon name.
fn kind(icon: &str) -> &'static str {
    match icon {
        i if i.starts_with("audio-headset") || i.starts_with("audio-headphones") => "Headphones",
        i if i.starts_with("audio") => "Speaker",
        "input-keyboard" => "Keyboard",
        "input-mouse" => "Mouse",
        "input-gaming" => "Controller",
        "input-tablet" => "Tablet",
        "phone" => "Phone",
        "computer" => "Computer",
        _ => "Device",
    }
}

impl Page {
    pub fn available(&self) -> bool {
        self.state.available
    }

    /// Look for nearby devices while the page shows.
    pub fn shown(&self, showing: bool) -> Task<Message> {
        if !self.state.available || !self.state.powered || self.state.discovering == showing {
            return Task::none();
        }
        Task::perform(bluetooth::set_discovering(self.state.adapter.clone(), showing), |r| Message::Done(r.map_err(err)))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::State(state) => {
                if self.name.is_empty() || self.name == self.state.name {
                    self.name = state.name.clone();
                }
                if self.pairing.as_ref().is_some_and(|p| state.devices.iter().any(|d| &d.path == p)) {
                    self.pairing = None;
                }
                self.state = state;
            }
            Message::Power(on) => return Task::perform(bluetooth::set_powered(self.state.adapter.clone(), on), |r| Message::Done(r.map_err(err))),
            Message::Name(n) => self.name = n,
            Message::Rename => {
                let name = self.name.trim().to_string();
                if !name.is_empty() {
                    return Task::perform(bluetooth::set_name(self.state.adapter.clone(), name), |r| Message::Done(r.map_err(err)));
                }
            }
            Message::Toggle(d) => return Task::perform(bluetooth::toggle(d), |r| Message::Done(r.map_err(err))),
            Message::Pair(d) => {
                self.pairing = Some(d.path.clone());
                self.problem = None;
                return Task::perform(bluetooth::pair(d), |r| Message::Done(r.map_err(|e| format!("Pairing didn't work: {e}"))));
            }
            Message::Remove(d) => return Task::perform(bluetooth::remove(self.state.adapter.clone(), d), |r| Message::Done(r.map_err(err))),
            Message::Done(Ok(())) => {}
            Message::Done(Err(e)) => {
                self.pairing = None;
                self.problem = Some(e);
            }
        }
        Task::none()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let s = &self.state;
        let mut page = column![row![ui::title("Bluetooth"), Space::new().width(Length::Fill), k::toggle(look, s.powered, Message::Power)].align_y(Alignment::Center)].spacing(space::LG);
        if let Some(p) = &self.problem {
            page = page.push(ui::problem(look, p.clone()));
        }
        if !s.powered {
            return page.push(ui::card(look, ui::note(look, "Bluetooth is off."))).into();
        }
        let renamed = self.name.trim() != s.name && !self.name.trim().is_empty();
        let mut rename = k::button(look, ButtonKind::Secondary, "Rename", Message::Rename);
        if !renamed {
            rename = rename.on_press_maybe(None);
        }
        page = page.push(ui::card(
            look,
            column![
                ui::heading("This computer"),
                row![iced::widget::container(k::field(look, "Name", &self.name, Message::Name).on_submit(Message::Rename)).width(Length::Fill), rename].spacing(space::SM).align_y(Alignment::Center),
                ui::note(look, "What other devices call this computer."),
            ]
            .spacing(space::SM),
        ));

        let mut mine = column![ui::heading("My devices")].spacing(space::XS);
        if s.devices.is_empty() {
            mine = mine.push(ui::note(look, "No devices paired yet."));
        }
        for d in &s.devices {
            let mut detail = kind(&d.kind).to_string();
            if d.connected {
                detail.push_str(" · Connected");
            }
            if let Some(b) = d.battery {
                detail.push_str(&format!(" · Battery {b}%"));
            }
            let buttons = row![
                k::button(look, ButtonKind::Ghost, "Forget", Message::Remove(d.clone())),
                k::button(look, ButtonKind::Secondary, if d.connected { "Disconnect" } else { "Connect" }, Message::Toggle(d.clone())),
            ]
            .spacing(space::SM);
            mine = mine.push(ui::list_item(look, Some(if d.connected { Icon::BluetoothConnected } else { Icon::Bluetooth }), d.name.clone(), Some(detail), Some(buttons.into()), false, None));
        }
        page = page.push(ui::card(look, mine));

        let mut nearby = column![ui::heading("Nearby")].spacing(space::XS);
        if s.nearby.is_empty() {
            nearby = nearby.push(ui::note(look, if s.discovering { "Looking for devices… Put the device in pairing mode." } else { "No devices found." }));
        }
        for d in &s.nearby {
            let pairing = self.pairing.as_deref() == Some(&d.path);
            let mut pair = k::button(look, ButtonKind::Primary, if pairing { "Pairing…" } else { "Pair" }, Message::Pair(d.clone()));
            if self.pairing.is_some() {
                pair = pair.on_press_maybe(None);
            }
            nearby = nearby.push(ui::list_item(look, Some(Icon::Bluetooth), d.name.clone(), Some(kind(&d.kind).to_string()), Some(pair.into()), false, None));
        }
        nearby = nearby.push(ui::note(look, "If the device shows a code, the Bluetooth menu at the top of the screen asks you to check it."));
        page.push(ui::card(look, nearby)).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_kinds_in_words() {
        assert_eq!(kind("audio-headset"), "Headphones");
        assert_eq!(kind("audio-card"), "Speaker");
        assert_eq!(kind("input-gaming"), "Controller");
        assert_eq!(kind(""), "Device");
    }

    #[test]
    fn the_name_field_follows_the_adapter_until_edited() {
        let mut page = Page::default();
        let _ = page.update(Message::State(bluetooth::State { available: true, powered: true, name: "brasa-desktop".into(), ..bluetooth::State::default() }));
        assert_eq!(page.name, "brasa-desktop");
        let _ = page.update(Message::Name("Living room".into()));
        let _ = page.update(Message::State(bluetooth::State { available: true, powered: true, name: "brasa-desktop".into(), ..bluetooth::State::default() }));
        assert_eq!(page.name, "Living room");
    }
}
