//! Picking a window (or screen) to share, for xdg-desktop-portal-wlr: when an
//! app asks to share a window, the portal runs Brasa's picker script with one
//! line per choice on stdin ("Window: <title> (<id>)", "Monitor: <name>
//! <make and model>"), and shares the one whose line comes back on stdout.
//! This shows those choices in a glass card in the middle of the screen, the
//! clipboard history's look (`clipboard.rs`): clicking one picks it; typing
//! filters; Enter takes the first shown; Escape or a click outside shares
//! nothing.

use std::io::{BufRead, Write};

use iced::widget::{button, column, container, mouse_area, scrollable, text};
use iced::{border, Background, Color, Element, Length, Task, Theme};
use iced_layershell::application;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::text as type_scale;
use kindling::motion::{duration, Curve, Spring};
use kindling::transform::{transform, Entrance};
use kindling::{components as k, radius, space, Look, Material, Mode, SizeMode};

const SEARCH_FIELD: &str = "share-search";
const WIDTH: f32 = 520.0;

/// One thing to share: the portal's line, and how it reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    line: String,
    shown: String,
    screen: bool,
}

impl Choice {
    pub fn parse(line: &str) -> Option<Choice> {
        let line = line.trim_end_matches(['\n', '\r']);
        if let Some(rest) = line.strip_prefix("Window: ") {
            // "<title> (<id>)": the id is the portal's, not for people.
            let title = rest.rsplit_once(" (").map(|(t, _)| t).unwrap_or(rest).trim();
            let shown = if title.is_empty() { "Untitled window".to_string() } else { title.to_string() };
            return Some(Choice { line: line.to_string(), shown, screen: false });
        }
        if let Some(rest) = line.strip_prefix("Monitor: ") {
            let (name, model) = rest.split_once(' ').unwrap_or((rest, ""));
            let model = model.trim();
            let shown = if model.is_empty() { format!("Screen {name}") } else { format!("Screen: {model} ({name})") };
            return Some(Choice { line: line.to_string(), shown, screen: true });
        }
        None
    }
}

struct Picker {
    look: kindling::appearance::Follow,
    mode: Mode,
    size_mode: SizeMode,
    choices: Vec<Choice>,
    query: String,
    focus_tries: u8,
    opened: Entrance,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Query(String),
    Take(usize),
    TakeFirst,
    Inside,
    Outside,
    Look,
    Focus,
    Frame,
}

pub fn run(settings: Settings, size_mode: SizeMode) -> Result<(), iced_layershell::Error> {
    let choices: Vec<Choice> = std::io::stdin().lock().lines().map_while(Result::ok).filter_map(|l| Choice::parse(&l)).collect();
    if choices.is_empty() {
        return Ok(());
    }
    let scale = size_mode.scale();
    let settings = Settings {
        layer_settings: LayerShellSettings {
            anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
            layer: Layer::Overlay,
            size: Some((0, 0)),
            exclusive_zone: -1,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
        ..settings
    };
    application(
        move || {
            let look = kindling::appearance::Follow::new();
            let p = Picker {
                mode: look.current().mode,
                look,
                size_mode,
                choices: choices.clone(),
                query: String::new(),
                focus_tries: 5,
                opened: Entrance::start(duration::BASE, Curve::Spring(Spring::SNAPPY)),
            };
            (p, focus_search())
        },
        || "kindling-share-picker".to_string(),
        update,
        view,
    )
    .style(|p: &Picker, _: &Theme| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: p.mode.palette().text.primary })
    .scale_factor(move |_| scale)
    .subscription(|p: &Picker| {
        use iced::keyboard::{key::Named, Event, Key};
        let escape = iced::event::listen_raw(|event, _, _| match event {
            iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Outside),
            _ => None,
        });
        let mut subs = vec![escape, iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Look)];
        if p.opened.running(std::time::Duration::ZERO) {
            subs.push(iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::Frame));
        }
        if p.focus_tries > 0 {
            subs.push(iced::time::every(std::time::Duration::from_millis(100)).map(|_| Message::Focus));
        }
        iced::Subscription::batch(subs)
    })
    .settings(settings)
    .run()
}

fn focus_search() -> Task<Message> {
    iced::widget::operation::focus(iced::widget::Id::new(SEARCH_FIELD))
}

/// Give the portal the picked line (or nothing) and end.
fn finish(choice: Option<&Choice>) -> ! {
    if let Some(c) = choice {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", c.line);
        let _ = out.flush();
    }
    std::process::exit(0)
}

impl Picker {
    fn shown(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        (0..self.choices.len()).filter(|&i| q.is_empty() || self.choices[i].shown.to_lowercase().contains(&q)).collect()
    }
}

fn update(p: &mut Picker, message: Message) -> Task<Message> {
    match message {
        Message::Query(q) => p.query = q,
        Message::Take(i) => finish(p.choices.get(i)),
        Message::TakeFirst => {
            if let Some(&i) = p.shown().first() {
                finish(p.choices.get(i));
            }
        }
        Message::Outside => finish(None),
        Message::Look => {
            if let Some(look) = p.look.changed() {
                p.mode = look.mode;
            }
        }
        Message::Focus => {
            p.focus_tries = p.focus_tries.saturating_sub(1);
            return focus_search();
        }
        _ => {}
    }
    Task::none()
}

fn choice_row(mode: Mode, i: usize, c: &Choice) -> Element<'_, Message> {
    let p = mode.palette();
    let words = text(c.shown.as_str()).size(type_scale::BODY.size).wrapping(text::Wrapping::None).width(Length::Fill);
    button(container(words).clip(true))
        .width(Length::Fill)
        .padding([space::SM, space::MD])
        .on_press(Message::Take(i))
        .style(move |_, status| {
            let background = match status {
                button::Status::Hovered => Some(Background::Color(p.control_hover)),
                button::Status::Pressed => Some(Background::Color(p.control_pressed)),
                _ => None,
            };
            button::Style { background, text_color: p.text.primary, border: border::rounded(radius::MD), ..button::Style::default() }
        })
        .into()
}

fn view(p: &Picker) -> Element<'_, Message> {
    let mode = p.mode;
    let look = Look::new(mode, p.size_mode);
    let palette = mode.palette();
    let shown = p.shown();
    let title = if p.choices.iter().all(|c| !c.screen) { "Share a window" } else { "Share a window or screen" };
    let heading = kindling::styled(title, type_scale::HEADLINE);
    let search = k::field(look, "Search", &p.query, Message::Query)
        .on_submit(Message::TakeFirst)
        .id(iced::widget::Id::new(SEARCH_FIELD));
    let list: Element<'_, Message> = if shown.is_empty() {
        container(kindling::styled("Nothing matches", type_scale::BODY).color(palette.text.secondary)).center_x(Length::Fill).padding(space::XL).into()
    } else {
        scrollable(shown.iter().fold(column![].spacing(2), |c, &i| c.push(choice_row(mode, i, &p.choices[i])))).height(Length::Shrink).into()
    };
    let foot = kindling::styled("Escape shares nothing", type_scale::FOOTNOTE).color(palette.text.secondary);
    let card = container(column![heading, search, list, foot].spacing(space::MD))
        .width(WIDTH)
        .max_height(560.0)
        .padding(space::LG)
        .style(kindling::glass_style(mode, Material::Thick, radius::XL));
    let t = p.opened.progress();
    let card = transform(mouse_area(card).on_press(Message::Inside)).scale(0.96 + 0.04 * t).offset(0.0, -6.0 * (1.0 - t));
    mouse_area(container(card).center(Length::Fill)).on_press(Message::Outside).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_lines_read_plainly() {
        let w = Choice::parse("Window: Discord (a1B2c3)").unwrap();
        assert_eq!(w.shown, "Discord");
        assert_eq!(w.line, "Window: Discord (a1B2c3)");
        assert!(!w.screen);
        // A title with its own parentheses keeps them.
        assert_eq!(Choice::parse("Window: Notes (draft) (xyz)").unwrap().shown, "Notes (draft)");
        assert_eq!(Choice::parse("Window:  (xyz)").unwrap().shown, "Untitled window");
        let m = Choice::parse("Monitor: DP-1 HP X32 6CM2331XC9").unwrap();
        assert_eq!(m.shown, "Screen: HP X32 6CM2331XC9 (DP-1)");
        assert!(m.screen);
        assert!(Choice::parse("something else").is_none());
    }
}
