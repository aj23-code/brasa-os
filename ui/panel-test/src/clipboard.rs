//! Clipboard history (Super+V): what was copied lately, newest first, in a
//! glass card in the middle of the screen. Clicking an entry puts it back
//! on the clipboard (paste it with Ctrl+V), and the card closes; typing
//! filters; Enter takes the first entry shown; Escape or a click outside
//! closes. "Clear history" forgets everything.
//!
//! The history itself is cliphist, fed by `wl-paste --watch cliphist store`
//! (a user service in the session), through the compositor's wlr-data-control.
//! Like the app menu, this is its own short-lived process: Super+V again
//! closes it.

use std::process::{Command, Stdio};

use iced::widget::{button, column, container, mouse_area, row, scrollable, text, Space};
use iced::{border, Alignment, Background, Color, Element, Length, Task, Theme};
use iced_layershell::application;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::text as type_scale;
use kindling::motion::{duration, Curve, Spring};
use kindling::transform::{transform, Entrance};
use kindling::{components as k, radius, space, ButtonKind, Look, Material, Mode, SizeMode};

const SEARCH_FIELD: &str = "clipboard-search";
const WIDTH: f32 = 520.0;
/// The most entries listed (cliphist keeps more).
const LISTED: usize = 100;

/// One remembered copy: cliphist's line (its id, a tab, a preview).
#[derive(Debug, Clone)]
struct Entry {
    line: String,
    shown: String,
}

impl Entry {
    fn parse(line: &str) -> Option<Entry> {
        let (_, preview) = line.split_once('\t')?;
        Some(Entry { line: line.to_string(), shown: readable(preview) })
    }
}

/// cliphist's preview, made plain: pictures as "Picture, 800×600", and text
/// on one line.
fn readable(preview: &str) -> String {
    let p = preview.trim();
    if let Some(inner) = p.strip_prefix("[[ binary data").and_then(|r| r.strip_suffix("]]")) {
        let size = inner.split_whitespace().find(|w| w.contains('x') && w.split('x').all(|n| n.parse::<u32>().is_ok()));
        return match size {
            Some(s) => format!("Picture, {}", s.replace('x', "×")),
            None => "Picture".into(),
        };
    }
    p.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct History {
    look: kindling::appearance::Follow,
    mode: Mode,
    size_mode: SizeMode,
    entries: Vec<Entry>,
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
    Clear,
    Inside,
    Outside,
    Look,
    Focus,
    Frame,
}

fn pid_file() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("brasa-clipboard.pid")
}

fn open_already() -> Option<String> {
    let pid = std::fs::read_to_string(pid_file()).ok()?.trim().to_string();
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    (comm.trim() == "kindling-panel-" && pid != std::process::id().to_string()).then_some(pid)
}

fn load() -> Vec<Entry> {
    let Ok(out) = Command::new("cliphist").arg("list").output() else { return Vec::new() };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(Entry::parse).take(LISTED).collect()
}

pub fn run(settings: Settings, size_mode: SizeMode) -> Result<(), iced_layershell::Error> {
    if let Some(pid) = open_already() {
        let _ = Command::new("kill").arg(&pid).status();
        return Ok(());
    }
    let _ = std::fs::write(pid_file(), std::process::id().to_string());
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
            let h = History {
                mode: look.current().mode,
                look,
                size_mode,
                entries: load(),
                query: String::new(),
                focus_tries: 5,
                opened: Entrance::start(duration::BASE, Curve::Spring(Spring::SNAPPY)),
            };
            (h, focus_search())
        },
        || "kindling-clipboard".to_string(),
        update,
        view,
    )
    .style(|h: &History, _: &Theme| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: h.mode.palette().text.primary })
    .scale_factor(move |_| scale)
    .subscription(|h: &History| {
        use iced::keyboard::{key::Named, Event, Key};
        let escape = iced::event::listen_raw(|event, _, _| match event {
            iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Outside),
            _ => None,
        });
        let mut subs = vec![escape, iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Look)];
        if h.opened.running(std::time::Duration::ZERO) {
            subs.push(iced::time::every(std::time::Duration::from_millis(16)).map(|_| Message::Frame));
        }
        if h.focus_tries > 0 {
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

fn close() -> ! {
    let _ = std::fs::remove_file(pid_file());
    std::process::exit(0)
}

impl History {
    fn shown(&self) -> Vec<usize> {
        let q = self.query.trim().to_lowercase();
        (0..self.entries.len()).filter(|&i| q.is_empty() || self.entries[i].shown.to_lowercase().contains(&q)).collect()
    }
}

/// Put an entry back on the clipboard: cliphist gives its contents, wl-copy
/// offers them (and stays behind holding them).
fn take(entry: &Entry) {
    let Ok(decoded) = Command::new("cliphist").arg("decode").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return };
    let mut decoded = decoded;
    if let Some(mut stdin) = decoded.stdin.take() {
        use std::io::Write;
        let _ = writeln!(stdin, "{}", entry.line);
    }
    let Some(stdout) = decoded.stdout.take() else { return };
    let _ = Command::new("wl-copy").stdin(stdout).status();
    let _ = decoded.wait();
}

fn update(h: &mut History, message: Message) -> Task<Message> {
    match message {
        Message::Query(q) => h.query = q,
        Message::Take(i) => {
            if let Some(e) = h.entries.get(i) {
                take(e);
            }
            close();
        }
        Message::TakeFirst => {
            if let Some(&i) = h.shown().first() {
                take(&h.entries[i]);
                close();
            }
        }
        Message::Clear => {
            let _ = Command::new("cliphist").arg("wipe").status();
            h.entries.clear();
        }
        Message::Outside => close(),
        Message::Look => {
            if let Some(look) = h.look.changed() {
                h.mode = look.mode;
            }
        }
        Message::Focus => {
            h.focus_tries = h.focus_tries.saturating_sub(1);
            return focus_search();
        }
        _ => {}
    }
    Task::none()
}

fn entry_row(mode: Mode, i: usize, e: &Entry) -> Element<'_, Message> {
    let p = mode.palette();
    let words = text(e.shown.as_str())
        .size(type_scale::BODY.size)
        .wrapping(text::Wrapping::None)
        .width(Length::Fill);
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

fn view(h: &History) -> Element<'_, Message> {
    let mode = h.mode;
    let look = Look::new(mode, h.size_mode);
    let p = mode.palette();
    let shown = h.shown();
    let search = k::field(look, "Search what you copied", &h.query, Message::Query)
        .on_submit(Message::TakeFirst)
        .id(iced::widget::Id::new(SEARCH_FIELD));
    let list: Element<'_, Message> = if h.entries.is_empty() {
        container(kindling::styled("Nothing copied yet", type_scale::BODY).color(p.text.secondary)).center_x(Length::Fill).padding(space::XL).into()
    } else if shown.is_empty() {
        container(kindling::styled("Nothing matches", type_scale::BODY).color(p.text.secondary)).center_x(Length::Fill).padding(space::XL).into()
    } else {
        scrollable(shown.iter().fold(column![].spacing(2), |c, &i| c.push(entry_row(mode, i, &h.entries[i])))).height(Length::Shrink).into()
    };
    let foot = row![
        kindling::styled("Ctrl+V pastes what you pick", type_scale::FOOTNOTE).color(p.text.secondary),
        Space::new().width(Length::Fill),
        k::button(look, ButtonKind::Ghost, "Clear history", Message::Clear),
    ]
    .align_y(Alignment::Center);
    let card = container(column![search, list, foot].spacing(space::MD))
        .width(WIDTH)
        .max_height(560.0)
        .padding(space::LG)
        .style(kindling::glass_style(mode, Material::Thick, radius::XL));
    let t = h.opened.progress();
    let card = transform(mouse_area(card).on_press(Message::Inside)).scale(0.96 + 0.04 * t).offset(0.0, -6.0 * (1.0 - t));
    mouse_area(container(card).center(Length::Fill)).on_press(Message::Outside).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_read_plainly() {
        assert_eq!(readable("[[ binary data 34 KiB png 800x600 ]]"), "Picture, 800×600");
        assert_eq!(readable("  hello\n   world "), "hello world");
        let e = Entry::parse("12\tsome text").unwrap();
        assert_eq!(e.shown, "some text");
        assert!(Entry::parse("no tab").is_none());
    }
}
