//! Date & time: the time zone, through timedated (services::time). The
//! installer sets it; this page changes it (travelling, moving). The clock
//! itself is set from the network (systemd-timesyncd), so there is nothing
//! to set by hand.

use iced::widget::column;
use iced::{Element, Task};
use kindling::components::{self as k};
use kindling::{space, ButtonKind, Look};
use services::time;

use crate::ui;

#[derive(Clone, Debug)]
pub enum Message {
    Loaded(Option<String>, Vec<String>),
    Search(String),
    Use(String),
    Done(Result<String, String>),
}

#[derive(Default)]
pub struct Page {
    zone: Option<String>,
    zones: Vec<String>,
    search: String,
    busy: bool,
    problem: Option<String>,
}

impl Page {
    pub fn load(&self) -> Task<Message> {
        Task::perform(async { (time::zone().await, time::zones().await) }, |(z, all)| Message::Loaded(z, all))
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Loaded(zone, zones) => {
                self.zone = zone;
                self.zones = zones;
            }
            Message::Search(s) => self.search = s,
            Message::Use(zone) => {
                if self.busy {
                    return Task::none();
                }
                self.busy = true;
                self.problem = None;
                let z = zone.clone();
                return Task::perform(time::set_zone(zone), move |r| Message::Done(r.map(|_| z.clone())));
            }
            Message::Done(result) => {
                self.busy = false;
                match result {
                    Ok(zone) => {
                        self.zone = Some(zone);
                        self.search.clear();
                    }
                    Err(e) => self.problem = Some(e),
                }
            }
        }
        Task::none()
    }

    /// Zones whose name has every word typed (city, country or region).
    fn matches(&self) -> Vec<&String> {
        let words: Vec<String> = self.search.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() || self.search.trim().len() < 2 {
            return Vec::new();
        }
        self.zones
            .iter()
            .filter(|z| {
                let name = time::readable(z).to_lowercase();
                words.iter().all(|w| name.contains(w.as_str()))
            })
            .take(8)
            .collect()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let now = chrono_free_now();
        let current = match &self.zone {
            Some(z) => time::readable(z),
            None => "UTC (none chosen)".into(),
        };
        let mut zone = column![
            ui::heading("Time zone"),
            ui::setting(look, "Now", iced::widget::text(format!("{current}  ·  {now}"))),
            k::field(look, "Change: type a city or region", &self.search, Message::Search),
        ]
        .spacing(space::SM);
        for z in self.matches() {
            let mut button = k::button(look, ButtonKind::Secondary, "Use", Message::Use(z.clone()));
            if self.busy || self.zone.as_deref() == Some(z.as_str()) {
                button = button.on_press_maybe(None);
            }
            zone = zone.push(ui::list_item(look, None, time::readable(z), None, Some(button.into()), false, None));
        }
        let mut page = column![
            ui::title("Date & time"),
            ui::card(look, zone),
            ui::note(look, "The clock sets itself from the internet. Changing the time zone may ask for an administrator's password."),
        ]
        .spacing(space::LG);
        if let Some(problem) = &self.problem {
            page = page.push(ui::note(look, problem.as_str()));
        }
        page.into()
    }
}

/// The local time now, as the bar shows it (24-hour), from the C library so
/// a zone just changed shows straight away.
fn chrono_free_now() -> String {
    // SAFETY: time/localtime_r on a stack value; tzset re-reads /etc/localtime.
    unsafe {
        extern "C" {
            fn tzset();
        }
        tzset();
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}
