//! Brasa Settings: a window with a sidebar of pages, in Kindling's look.
//!
//! Usage: brasa-settings [displays | appearance | screen-lock]   (the page to open on)
//!
//! Pages appear in the sidebar once they work, in everyday-first order:
//! network, Bluetooth, sound; displays, appearance; screen lock, power; users,
//! keyboard and mouse, default apps; updates, about. Built so far: Displays,
//! Appearance and Screen lock.
//!
//! The window follows the look chosen on the Appearance page as it changes.
//!
//! Env: KINDLING_MODE (dark, light; when Appearance hasn't chosen),
//! KINDLING_SIZE (desk, handheld, couch),
//! KINDLING_FONT, KINDLING_DISPLAY_FONT (fonts).

mod appearance;
mod displays;
mod lock;
mod outputs;
mod ui;

use std::time::Duration;

use iced::widget::{column, container, row, scrollable, Space};
use iced::{Background, Element, Font, Length, Subscription, Task, Theme};
use kindling::components::{self as k};
use kindling::metrics::UI_FAMILY;
use kindling::{space, Icon, Look, Mode, SizeMode};

/// The pages, in sidebar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageId {
    Displays,
    Appearance,
    ScreenLock,
}

impl PageId {
    const ALL: [PageId; 3] = [PageId::Displays, PageId::Appearance, PageId::ScreenLock];

    fn name(self) -> &'static str {
        match self {
            PageId::Displays => "Displays",
            PageId::Appearance => "Appearance",
            PageId::ScreenLock => "Screen lock",
        }
    }

    fn icon(self) -> Icon {
        match self {
            PageId::Displays => Icon::Monitor,
            PageId::Appearance => Icon::Palette,
            PageId::ScreenLock => Icon::Lock,
        }
    }

    fn from_arg(arg: &str) -> Option<PageId> {
        match arg {
            "displays" => Some(PageId::Displays),
            "appearance" => Some(PageId::Appearance),
            "screen-lock" | "lock" => Some(PageId::ScreenLock),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
enum Message {
    Go(PageId),
    Displays(displays::Message),
    Appearance(appearance::Message),
    Lock(lock::Message),
    /// Check whether the look changed.
    Look,
}

struct Settings {
    look: Look,
    follow: kindling::appearance::Follow,
    page: PageId,
    displays: displays::Page,
    appearance: appearance::Page,
    lock: lock::Page,
}

fn main() -> iced::Result {
    let page = match std::env::args().nth(1) {
        None => PageId::Displays,
        Some(arg) => PageId::from_arg(&arg).unwrap_or_else(|| {
            eprintln!("usage: brasa-settings [displays | appearance | screen-lock]");
            std::process::exit(2);
        }),
    };
    let size = match std::env::var("KINDLING_SIZE").as_deref() {
        Ok("handheld") => SizeMode::Handheld,
        Ok("couch") => SizeMode::Couch,
        _ => SizeMode::Desk,
    };
    let mut app = iced::application(
        move || {
            // The look chosen on the Appearance page (else the session's).
            let follow = kindling::appearance::Follow::new();
            let look = Look::new(follow.current().mode, size);
            Settings { look, follow, page, displays: displays::Page::default(), appearance: appearance::Page::load(), lock: lock::Page::load() }
        },
        update,
        view,
    )
    .title("Settings")
    .subscription(subscription)
    .theme(|s: &Settings| if s.look.theme == Mode::Light { Theme::Light } else { Theme::Dark })
    .window(iced::window::Settings {
        size: iced::Size::new(880.0, 620.0),
        min_size: Some(iced::Size::new(640.0, 420.0)),
        // Its app id: how the dock and window list know it.
        platform_specific: iced::window::settings::PlatformSpecific { application_id: "brasa-settings".into(), ..Default::default() },
        ..Default::default()
    })
    .scale_factor(move |_: &Settings| size.scale())
    .default_font(Font::with_name(UI_FAMILY));
    for var in ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"] {
        if let Ok(path) = std::env::var(var) {
            match std::fs::read(&path) {
                Ok(bytes) => app = app.font(bytes),
                Err(e) => eprintln!("brasa-settings: could not read font {path}: {e}"),
            }
        }
    }
    app.run()
}

fn update(s: &mut Settings, message: Message) -> Task<Message> {
    match message {
        Message::Go(page) => s.page = page,
        Message::Displays(m) => s.displays.update(m),
        Message::Appearance(m) => {
            let task = s.appearance.update(m).map(Message::Appearance);
            // Switch this window straight away rather than on the next check.
            return Task::batch([task, Task::done(Message::Look)]);
        }
        Message::Lock(m) => s.lock.update(m),
        Message::Look => {
            if let Some(look) = s.follow.changed() {
                s.look.theme = look.mode;
                s.appearance.reload();
            }
        }
    }
    Task::none()
}

fn subscription(s: &Settings) -> Subscription<Message> {
    // The screens are followed all the time, so a change made while another
    // page is open still counts down and can go back.
    let screens = Subscription::run(outputs::watch).map(|e| Message::Displays(displays::Message::Screens(e)));
    let look = iced::time::every(Duration::from_secs(1)).map(|_| Message::Look);
    if s.displays.counting() {
        Subscription::batch([screens, look, iced::time::every(Duration::from_secs(1)).map(|_| Message::Displays(displays::Message::Tick))])
    } else {
        Subscription::batch([screens, look])
    }
}

fn view(s: &Settings) -> Element<'_, Message> {
    let look = s.look;
    let p = look.theme.palette();
    let pages = PageId::ALL.iter().fold(column![].spacing(2), |c, &id| c.push(k::list_row(look, Some(id.icon()), id.name(), s.page == id, Message::Go(id))));
    let sidebar = container(pages).width(220).height(Length::Fill).padding(space::SM).style(move |_| container::Style {
        background: Some(Background::Color(p.surface[1])),
        ..container::Style::default()
    });
    let page: Element<'_, Message> = match s.page {
        PageId::Displays => s.displays.view(look).map(Message::Displays),
        PageId::Appearance => s.appearance.view(look).map(Message::Appearance),
        PageId::ScreenLock => s.lock.view(look).map(Message::Lock),
    };
    let content = scrollable(container(container(page).max_width(720)).center_x(Length::Fill).padding([space::XL, space::XXL]))
        .width(Length::Fill)
        .height(Length::Fill);
    let fg = p.text.primary;
    let bg = p.surface[0];
    container(row![sidebar, content, Space::new().width(0)])
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(Background::Color(bg)),
            text_color: Some(fg),
            ..container::Style::default()
        })
        .into()
}
