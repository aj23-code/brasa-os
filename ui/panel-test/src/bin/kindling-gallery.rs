//! Kindling component gallery: every basic component in the dark and light
//! themes side by side, in a normal window, for checking the look.
//!
//! Env: KINDLING_FONT, KINDLING_DISPLAY_FONT (fonts), KINDLING_SIZE (desk, handheld, couch).

use iced::widget::{column, container, row, scrollable};
use iced::{Background, Element, Font, Length, Task};
use kindling::components::{self as k};
use kindling::metrics::{text as type_scale, UI_FAMILY};
use kindling::{space, ButtonKind, Icon, Look, Mode, SizeMode};

#[derive(Debug, Clone)]
enum Message {
    Noop,
    Toggle(usize, bool),
    Check(usize, bool),
    Pick(usize, usize),
    Slide(usize, f32),
    Volume(usize, f32),
    Segment(usize, usize),
    Input(usize, String),
    Select(usize, usize),
    Choose(usize, &'static str),
}

#[derive(Default)]
struct Gallery {
    size: SizeMode,
    toggles: [bool; 2],
    checks: [bool; 2],
    picks: [Option<usize>; 2],
    slides: [f32; 2],
    volumes: [f32; 2],
    segments: [usize; 2],
    inputs: [String; 2],
    selected: [usize; 2],
    chosen: [&'static str; 2],
}

fn main() -> iced::Result {
    let size = match std::env::var("KINDLING_SIZE").as_deref() {
        Ok("handheld") => SizeMode::Handheld,
        Ok("couch") => SizeMode::Couch,
        _ => SizeMode::Desk,
    };
    let mut app = iced::application(
        move || Gallery {
            size,
            toggles: [true, false],
            checks: [true, false],
            picks: [Some(0), Some(1)],
            slides: [0.6, 0.6],
            volumes: [0.62, 0.62],
            selected: [2, 2],
            chosen: ["5 minutes", "5 minutes"],
            ..Gallery::default()
        },
        update,
        view,
    )
    .title("Kindling gallery")
    .window(iced::window::Settings {
        size: iced::Size::new(1040.0, 640.0),
        // Its app id: how docks and the window list know it.
        platform_specific: iced::window::settings::PlatformSpecific {
            application_id: "kindling-gallery".into(),
            ..Default::default()
        },
        ..Default::default()
    })
    .scale_factor(move |_| size.scale())
    .default_font(Font::with_name(UI_FAMILY));
    for var in ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"] {
        if let Ok(path) = std::env::var(var) {
            match std::fs::read(&path) {
                Ok(bytes) => app = app.font(bytes),
                Err(e) => eprintln!("kindling: could not read font {path}: {e}"),
            }
        }
    }
    app.run()
}

fn update(g: &mut Gallery, message: Message) -> Task<Message> {
    match message {
        Message::Noop => {}
        Message::Toggle(i, v) => g.toggles[i] = v,
        Message::Check(i, v) => g.checks[i] = v,
        Message::Pick(i, v) => g.picks[i] = Some(v),
        Message::Slide(i, v) => g.slides[i] = v,
        Message::Volume(i, v) => g.volumes[i] = v,
        Message::Segment(i, v) => g.segments[i] = v,
        Message::Input(i, v) => g.inputs[i] = v,
        Message::Select(i, v) => g.selected[i] = v,
        Message::Choose(i, v) => g.chosen[i] = v,
    }
    Task::none()
}

fn view(g: &Gallery) -> Element<'_, Message> {
    let sheet = row![side(g, 0, Mode::Dark), side(g, 1, Mode::Light)].spacing(space::MD);
    scrollable(container(sheet).padding(space::MD)).into()
}

fn label<'a>(look: Look, words: &'a str) -> Element<'a, Message> {
    kindling::styled(words, type_scale::CAPTION).color(look.theme.palette().text.muted).into()
}

fn side(g: &Gallery, i: usize, theme: Mode) -> Element<'_, Message> {
    let look = Look::new(theme, g.size);
    let p = theme.palette();
    let title = if i == 0 { "Dark" } else { "Light" };

    let buttons = row![
        k::button(look, ButtonKind::Primary, "Play", Message::Noop),
        k::button(look, ButtonKind::Secondary, "Cancel", Message::Noop),
        k::button(look, ButtonKind::Ghost, "Edit", Message::Noop),
        k::button(look, ButtonKind::Destructive, "Delete", Message::Noop),
        k::icon_button(look, ButtonKind::Secondary, Icon::Settings, Message::Noop),
    ]
    .spacing(space::SM);

    let choices = row![
        k::toggle(look, g.toggles[i], move |v| Message::Toggle(i, v)),
        k::check(look, g.checks[i], Some("Sync saves"), move |v| Message::Check(i, v)),
        k::radio_button(look, "Local", 0, g.picks[i], move |v| Message::Pick(i, v)),
        k::radio_button(look, "Stream", 1, g.picks[i], move |v| Message::Pick(i, v)),
    ]
    .spacing(space::LG)
    .align_y(iced::Alignment::Center);

    let sliders = row![
        k::slider_bar(look, g.slides[i], move |v| Message::Slide(i, v)).width(Length::FillPortion(1)),
        container(k::control_slider(look, Icon::SpeakerHigh, g.volumes[i], move |v| Message::Volume(i, v))).width(Length::FillPortion(1)),
    ]
    .spacing(space::LG)
    .align_y(iced::Alignment::Center);

    let inputs = row![
        k::segmented(look, &["Dark", "Light", "Auto"], g.segments[i], move |v| Message::Segment(i, v)),
        k::field(look, "Search apps and games", &g.inputs[i], move |v| Message::Input(i, v)),
    ]
    .spacing(space::SM)
    .align_y(iced::Alignment::Center);

    let dropdown = k::dropdown(look, ["1 minute", "5 minutes", "15 minutes", "Never"], Some(g.chosen[i]), move |v| Message::Choose(i, v)).width(200);

    let rows = column![
        k::list_row(look, Some(Icon::Folder), "Documents", g.selected[i] == 0, Message::Select(i, 0)),
        k::list_row(look, Some(Icon::Folder), "Downloads", g.selected[i] == 1, Message::Select(i, 1)),
        k::list_row(look, Some(Icon::Pictures), "Pictures", g.selected[i] == 2, Message::Select(i, 2)),
    ];

    let menu = k::menu(
        look,
        vec![
            k::menu_item(look, "Show dock", Some("Ctrl D"), true, false, Message::Noop).into(),
            k::menu_item(look, "Settings", Some("Ctrl ,"), false, false, Message::Noop).into(),
            k::menu_separator(look),
            k::menu_item(look, "Sleep", None, false, true, Message::Noop).into(),
        ],
    )
    .width(240);

    let content = column![
        kindling::styled(title, type_scale::TITLE_3),
        label(look, "Buttons"),
        buttons,
        label(look, "Toggle, checkbox, radio"),
        choices,
        label(look, "Sliders"),
        sliders,
        label(look, "Segmented, text field"),
        inputs,
        label(look, "Dropdown"),
        dropdown,
        label(look, "List rows"),
        rows,
        label(look, "Menu"),
        menu,
    ]
    .spacing(space::SM);

    let bg = p.surface[0];
    let fg = p.text.primary;
    container(content)
        .padding(space::LG)
        .width(Length::FillPortion(1))
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(fg),
            border: iced::border::rounded(kindling::radius::LG),
            ..container::Style::default()
        })
        .into()
}

