//! Updates: Brasa itself (apps, drivers, the kernel; built in the background
//! for the next restart, with the version before kept in the boot menu) and
//! firmware (the motherboard, drives and accessories, through fwupd). Apps
//! from the Store update in the Store.

use iced::widget::{column, row, Space};
use iced::{Alignment, Element, Length, Task};
use kindling::components::{self as k};
use kindling::{space, ButtonKind, Look};
use services::updates::{self, Firmware, State};

use crate::ui;

#[derive(Clone, Debug)]
pub enum Message {
    /// Read the status again (every second while the page shows).
    Tick,
    Update,
    Started(Result<(), String>),
    Restart,
    CheckFirmware,
    Firmware(Result<Vec<Firmware>, String>),
    InstallFirmware,
    FirmwareDone(Result<(), String>),
}

#[derive(Clone, Debug, PartialEq)]
enum FirmwareState {
    Unchecked,
    Checking,
    Found(Vec<Firmware>),
    Installing,
    Installed,
    Problem(String),
}

pub struct Page {
    available: bool,
    status: updates::Status,
    problem: Option<String>,
    firmware: FirmwareState,
}

impl Default for Page {
    fn default() -> Self {
        Page { available: updates::available(), status: updates::status(), problem: None, firmware: FirmwareState::Unchecked }
    }
}

impl Page {
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => self.status = updates::status(),
            Message::Update => {
                self.problem = None;
                // Shown straight away; the service writes the same soon after.
                self.status.state = State::Checking;
                return Task::perform(updates::start(), Message::Started);
            }
            Message::Started(Err(e)) => {
                self.problem = Some(e);
                self.status = updates::status();
            }
            Message::Started(Ok(())) => {}
            Message::Restart => {
                return Task::perform(services::system::power(services::system::Power::Restart), |_| Message::Tick);
            }
            Message::CheckFirmware => {
                self.firmware = FirmwareState::Checking;
                return Task::perform(updates::firmware_check(), Message::Firmware);
            }
            Message::Firmware(Ok(list)) => self.firmware = FirmwareState::Found(list),
            Message::Firmware(Err(e)) => self.firmware = FirmwareState::Problem(e),
            Message::InstallFirmware => {
                self.firmware = FirmwareState::Installing;
                return Task::perform(updates::firmware_install(), Message::FirmwareDone);
            }
            Message::FirmwareDone(Ok(())) => self.firmware = FirmwareState::Installed,
            Message::FirmwareDone(Err(e)) => self.firmware = FirmwareState::Problem(e),
        }
        Task::none()
    }

    fn system(&self, look: Look) -> Element<'_, Message> {
        let when = self.status.when.map(updates::ago);
        let (line, action): (String, Option<Element<'_, Message>>) = match &self.status.state {
            _ if !self.available => ("This computer wasn't installed with the Brasa installer, so it can't update itself.".into(), None),
            State::Never => ("Not checked yet.".into(), Some(k::button(look, ButtonKind::Primary, "Check for updates", Message::Update).into())),
            State::Checking => ("Checking for updates…".into(), None),
            State::Installing => ("Getting the update ready. You can keep using the computer.".into(), None),
            State::Current => (
                format!("Brasa is up to date (checked {}).", when.unwrap_or_default()),
                Some(k::button(look, ButtonKind::Secondary, "Check again", Message::Update).into()),
            ),
            State::Restart => ("An update is ready. Restart to start it.".into(), Some(k::button(look, ButtonKind::Primary, "Restart", Message::Restart).into())),
            State::Failed(why) => (why.clone(), Some(k::button(look, ButtonKind::Secondary, "Try again", Message::Update).into())),
        };
        let mut top = row![iced::widget::text(line).width(Length::Fill)].spacing(space::MD).align_y(Alignment::Center);
        if let Some(a) = action {
            top = top.push(a);
        }
        let mut card = column![ui::heading("Brasa"), top].spacing(space::SM);
        if let Some(p) = &self.problem {
            card = card.push(ui::note(look, p.as_str()));
        }
        card = card.push(ui::note(look, "Updates are built in the background and start at the next restart. The version before stays in the boot menu (hold Space while the computer starts) in case you need to go back."));
        ui::card(look, card).into()
    }

    fn firmware(&self, look: Look) -> Element<'_, Message> {
        let check = |label| -> Element<'_, Message> { k::button(look, ButtonKind::Secondary, label, Message::CheckFirmware).into() };
        let mut card = column![ui::heading("Firmware")].spacing(space::SM);
        let line = |words: String, action: Option<Element<'static, Message>>| {
            let mut r = row![iced::widget::text(words).width(Length::Fill)].spacing(space::MD).align_y(Alignment::Center);
            if let Some(a) = action {
                r = r.push(a);
            }
            r
        };
        match &self.firmware {
            FirmwareState::Unchecked => card = card.push(row![ui::note(look, "For the motherboard, drives and accessories, from their makers (LVFS)."), Space::new().width(Length::Fill), check("Check")].align_y(Alignment::Center)),
            FirmwareState::Checking => card = card.push(line("Checking…".into(), None)),
            FirmwareState::Installing => card = card.push(line("Updating firmware. Don't turn the computer off.".into(), None)),
            FirmwareState::Installed => card = card.push(line("Firmware updated. Some updates finish when the computer restarts.".into(), None)),
            FirmwareState::Problem(e) => card = card.push(row![iced::widget::text(e.clone()).width(Length::Fill), check("Check again")].spacing(space::MD).align_y(Alignment::Center)),
            FirmwareState::Found(list) if list.is_empty() => card = card.push(row![iced::widget::text("All firmware is up to date.").width(Length::Fill), check("Check again")].spacing(space::MD).align_y(Alignment::Center)),
            FirmwareState::Found(list) => {
                for f in list {
                    card = card.push(ui::setting(look, f.device.clone(), iced::widget::text(format!("Version {}", f.version))));
                }
                card = card.push(row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Primary, "Update firmware", Message::InstallFirmware)]);
            }
        }
        ui::card(look, card).into()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        column![
            ui::title("Updates"),
            self.system(look),
            self.firmware(look),
            ui::note(look, "Apps from the Store update in the Store."),
        ]
        .spacing(space::LG)
        .into()
    }
}
