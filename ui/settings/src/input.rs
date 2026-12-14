//! Keyboard & mouse: keyboard layouts (Super+Space switches between them),
//! key repeat, and the mouse's and touchpad's speed, scrolling direction and
//! tap to click. Saved to `[input]` in the settings file; the compositor
//! applies them straight away.
//!
//! Layout names come from xkeyboard-config's list (`BRASA_XKB_LIST`, set by
//! the package), else a short built-in list.

use iced::widget::{column, row, Space};
use iced::{Alignment, Element, Length, Task};
use kindling::components::{self as k};
use kindling::{space, ButtonKind, Look};

use crate::ui;

/// A layout: its XKB code ("us", "de:nodeadkeys") and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub code: String,
    pub name: String,
}

const BUILT_IN: &[(&str, &str)] = &[
    ("us", "English (US)"),
    ("us:intl", "English (US, intl., with dead keys)"),
    ("gb", "English (UK)"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("br", "Portuguese (Brazil)"),
    ("nl", "Dutch"),
    ("se", "Swedish"),
    ("no", "Norwegian"),
    ("dk", "Danish"),
    ("fi", "Finnish"),
    ("pl", "Polish"),
    ("ru", "Russian"),
    ("ua", "Ukrainian"),
    ("jp", "Japanese"),
    ("kr", "Korean"),
    ("ch", "German (Switzerland)"),
];

/// Layouts and their variants from an xkeyboard-config `.lst` file.
pub fn parse_layouts(text: &str) -> Vec<Layout> {
    let mut section = "";
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("! ") {
            section = name.trim();
            continue;
        }
        let line = line.trim();
        let Some((code, rest)) = line.split_once(char::is_whitespace) else { continue };
        let rest = rest.trim();
        match section {
            "layout" => out.push(Layout { code: code.to_string(), name: rest.to_string() }),
            "variant" => {
                if let Some((layout, name)) = rest.split_once(": ") {
                    out.push(Layout { code: format!("{layout}:{code}"), name: name.to_string() });
                }
            }
            _ => {}
        }
    }
    out
}

fn all_layouts() -> Vec<Layout> {
    let from_file = std::env::var_os("BRASA_XKB_LIST").and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse_layouts(&t)).unwrap_or_default();
    if from_file.is_empty() {
        BUILT_IN.iter().map(|(c, n)| Layout { code: c.to_string(), name: n.to_string() }).collect()
    } else {
        from_file
    }
}

/// Does this computer have a touchpad?
fn has_touchpad() -> bool {
    std::fs::read_to_string("/proc/bus/input/devices").map(|t| t.lines().any(|l| l.starts_with("N:") && l.to_lowercase().contains("touchpad"))).unwrap_or(false)
}

#[derive(Clone, Debug)]
pub enum Message {
    Search(String),
    Add(String),
    Remove(String),
    Up(String),
    Slide(Knob, f32),
    Release,
    MouseAccel(bool),
    MouseNatural(bool),
    Tap(bool),
    TouchpadNatural(bool),
    Test(String),
}

/// Which slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    Delay,
    Rate,
    Mouse,
    Touchpad,
}

pub struct Page {
    input: config::Input,
    layouts: Vec<Layout>,
    search: String,
    touchpad: bool,
    test: String,
    problem: Option<String>,
}

// Slider positions 0-1 to values and back.
const DELAY: (f32, f32) = (150.0, 1000.0);
const RATE: (f32, f32) = (10.0, 60.0);

fn to_unit(v: f32, (lo, hi): (f32, f32)) -> f32 {
    ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
}

fn from_unit(u: f32, (lo, hi): (f32, f32)) -> f32 {
    lo + u.clamp(0.0, 1.0) * (hi - lo)
}

impl Page {
    pub fn load() -> Page {
        let (s, _) = config::load_from(&config::path());
        Page { input: s.input, layouts: all_layouts(), search: String::new(), touchpad: has_touchpad(), test: String::new(), problem: None }
    }

    fn name(&self, code: &str) -> String {
        self.layouts.iter().find(|l| l.code == code).map(|l| l.name.clone()).unwrap_or_else(|| code.to_string())
    }

    fn save(&mut self) {
        let path = config::path();
        let (mut settings, problem) = config::load_from(&path);
        if let Some(p) = problem {
            self.problem = Some(format!("Not saved, because the settings file couldn't be read: {p}"));
            return;
        }
        settings.input = self.input.clone();
        self.problem = config::save_to(&path, &settings).err().map(|e| format!("Not saved: {e}"));
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Search(s) => self.search = s,
            Message::Add(code) => {
                // The first layout added replaces the session's default ("us").
                if self.input.keyboard_layouts.is_empty() && code != "us" {
                    self.input.keyboard_layouts.push("us".into());
                }
                if !self.input.keyboard_layouts.contains(&code) {
                    self.input.keyboard_layouts.push(code);
                }
                self.search.clear();
                self.save();
            }
            Message::Remove(code) => {
                self.input.keyboard_layouts.retain(|c| c != &code);
                self.save();
            }
            Message::Up(code) => {
                if let Some(i) = self.input.keyboard_layouts.iter().position(|c| c == &code).filter(|&i| i > 0) {
                    self.input.keyboard_layouts.swap(i, i - 1);
                    self.save();
                }
            }
            Message::Slide(knob, u) => match knob {
                Knob::Delay => self.input.repeat_delay = from_unit(u, DELAY).round() as u32,
                Knob::Rate => self.input.repeat_rate = from_unit(u, RATE).round() as u32,
                Knob::Mouse => self.input.mouse_speed = (u as f64) * 2.0 - 1.0,
                Knob::Touchpad => self.input.touchpad_speed = (u as f64) * 2.0 - 1.0,
            },
            Message::Release => self.save(),
            Message::MouseAccel(v) => {
                self.input.mouse_acceleration = v;
                self.save();
            }
            Message::MouseNatural(v) => {
                self.input.mouse_natural_scroll = v;
                self.save();
            }
            Message::Tap(v) => {
                self.input.touchpad_tap = v;
                self.save();
            }
            Message::TouchpadNatural(v) => {
                self.input.touchpad_natural_scroll = v;
                self.save();
            }
            Message::Test(t) => self.test = t,
        }
        Task::none()
    }

    fn slider<'a>(&'a self, look: Look, name: &'a str, knob: Knob, unit: f32, value: String) -> Element<'a, Message> {
        row![
            iced::widget::container(kindling::styled(name, kindling::metrics::text::BODY)).width(180),
            k::slider_bar(look, unit, move |u| Message::Slide(knob, u)).on_release(Message::Release).width(Length::Fill),
            iced::widget::container(ui::note(look, value)).width(96),
        ]
        .spacing(space::MD)
        .align_y(Alignment::Center)
        .into()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let i = &self.input;
        let mut page = column![ui::title("Keyboard & mouse")].spacing(space::LG);
        if let Some(p) = &self.problem {
            page = page.push(ui::problem(look, p.clone()));
        }

        let mut keyboard = column![ui::heading("Keyboard layouts")].spacing(space::XS);
        if i.keyboard_layouts.is_empty() {
            keyboard = keyboard.push(ui::list_item(look, None, "English (US)".into(), Some("The system's layout".into()), None, false, None));
        }
        for (n, code) in i.keyboard_layouts.iter().enumerate() {
            let mut buttons = row![].spacing(space::SM);
            if n > 0 {
                buttons = buttons.push(k::button(look, ButtonKind::Ghost, "Move up", Message::Up(code.clone())));
            }
            buttons = buttons.push(k::button(look, ButtonKind::Ghost, "Remove", Message::Remove(code.clone())));
            let detail = if n == 0 { Some("Used first".to_string()) } else { None };
            keyboard = keyboard.push(ui::list_item(look, None, self.name(code), detail, Some(buttons.into()), false, None));
        }
        keyboard = keyboard.push(k::field(look, "Add a layout: type its name or country", &self.search, Message::Search));
        let wanted = self.search.trim().to_lowercase();
        if wanted.len() >= 2 {
            let matches = self.layouts.iter().filter(|l| l.name.to_lowercase().contains(&wanted) || l.code == wanted).take(8);
            for l in matches {
                keyboard = keyboard.push(ui::list_item(look, None, l.name.clone(), None, Some(k::button(look, ButtonKind::Secondary, "Add", Message::Add(l.code.clone())).into()), false, None));
            }
        }
        if i.keyboard_layouts.len() > 1 {
            keyboard = keyboard.push(ui::note(look, "Press Super+Space to switch layouts."));
        }
        page = page.push(ui::card(look, keyboard));

        page = page.push(ui::card(
            look,
            column![
                ui::heading("Key repeat"),
                self.slider(look, "Delay before repeating", Knob::Delay, to_unit(i.repeat_delay as f32, DELAY), format!("{} ms", i.repeat_delay)),
                self.slider(look, "Speed", Knob::Rate, to_unit(i.repeat_rate as f32, RATE), format!("{} a second", i.repeat_rate)),
                k::field(look, "Type here to try it", &self.test, Message::Test),
            ]
            .spacing(space::SM),
        ));

        page = page.push(ui::card(
            look,
            column![
                ui::heading("Mouse"),
                self.slider(look, "Speed", Knob::Mouse, ((i.mouse_speed + 1.0) / 2.0) as f32, speed_words(i.mouse_speed)),
                ui::setting(look, "Acceleration (faster moves go further)", k::toggle(look, i.mouse_acceleration, Message::MouseAccel)),
                ui::setting(look, "Natural scrolling (content follows your finger)", k::toggle(look, i.mouse_natural_scroll, Message::MouseNatural)),
            ]
            .spacing(space::SM),
        ));

        if self.touchpad {
            page = page.push(ui::card(
                look,
                column![
                    ui::heading("Touchpad"),
                    self.slider(look, "Speed", Knob::Touchpad, ((i.touchpad_speed + 1.0) / 2.0) as f32, speed_words(i.touchpad_speed)),
                    ui::setting(look, "Tap to click", k::toggle(look, i.touchpad_tap, Message::Tap)),
                    ui::setting(look, "Natural scrolling", k::toggle(look, i.touchpad_natural_scroll, Message::TouchpadNatural)),
                ]
                .spacing(space::SM),
            ));
        }
        page.push(Space::new()).into()
    }
}

fn speed_words(speed: f64) -> String {
    match speed {
        s if s.abs() < 0.05 => "Normal".into(),
        s if s < 0.0 => format!("Slower ({:.0}%)", s * 100.0),
        s => format!("Faster (+{:.0}%)", s * 100.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_layout_list() {
        let lst = "! model\n  pc105           Generic 105-key PC\n\n! layout\n  us              English (US)\n  de              German\n\n! variant\n  intl            us: English (US, intl., with dead keys)\n  nodeadkeys      de: German (no dead keys)\n\n! option\n  grp             Switching\n";
        let l = parse_layouts(lst);
        assert_eq!(l.len(), 4);
        assert_eq!(l[2], Layout { code: "us:intl".into(), name: "English (US, intl., with dead keys)".into() });
        assert_eq!(l[3].code, "de:nodeadkeys");
    }

    #[test]
    fn sliders_map_both_ways() {
        assert_eq!(from_unit(to_unit(400.0, DELAY), DELAY).round(), 400.0);
        assert_eq!(speed_words(0.0), "Normal");
        assert_eq!(speed_words(-0.5), "Slower (-50%)");
    }
}
