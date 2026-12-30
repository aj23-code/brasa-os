//! Brasa Settings: a window with a sidebar of pages, in Kindling's look.
//!
//! Usage: brasa-settings [network | bluetooth | sound | notifications | displays | appearance |
//!                        screen-lock | power | users | keyboard | printers | date-time | default-apps |
//!                        updates | about]
//!        (the page to open on; when Settings is already open it switches page)
//!
//! Pages appear in the sidebar once they work, in everyday-first order:
//! network, Bluetooth, sound, notifications; displays, appearance; screen lock, power; users,
//! keyboard and mouse, printers, date and time, default apps; updates, about (Bluetooth
//! shows only on computers that have it).
//!
//! The window follows the look chosen on the Appearance page as it changes.
//!
//! Env: KINDLING_MODE (dark, light; when Appearance hasn't chosen),
//! KINDLING_SIZE (desk, handheld, couch),
//! KINDLING_FONT, KINDLING_DISPLAY_FONT (fonts).

mod about;
mod appearance;
mod bluetooth;
mod datetime;
mod night;
mod updates;
mod default_apps;
mod displays;
mod input;
mod lock;
mod notifications;
mod network;
mod outputs;
mod power;
mod printers;
mod single;
mod sound;
mod ui;
mod users;

use std::time::Duration;

use iced::widget::{column, container, row, scrollable, Space};
use iced::{Background, Element, Font, Length, Subscription, Task, Theme};
use kindling::components::{self as k};
use kindling::metrics::UI_FAMILY;
use kindling::{space, Icon, Look, Mode, SizeMode};

/// The pages, in sidebar order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PageId {
    Network,
    Bluetooth,
    Sound,
    Notifications,
    Displays,
    Appearance,
    ScreenLock,
    Power,
    Users,
    Keyboard,
    Printers,
    DateTime,
    DefaultApps,
    Updates,
    About,
}

impl PageId {
    const ALL: [PageId; 15] = [
        PageId::Network,
        PageId::Bluetooth,
        PageId::Sound,
        PageId::Notifications,
        PageId::Displays,
        PageId::Appearance,
        PageId::ScreenLock,
        PageId::Power,
        PageId::Users,
        PageId::Keyboard,
        PageId::Printers,
        PageId::DateTime,
        PageId::DefaultApps,
        PageId::Updates,
        PageId::About,
    ];

    /// The sidebar's groups start before these pages.
    fn starts_group(self) -> bool {
        matches!(self, PageId::Displays | PageId::ScreenLock | PageId::Users | PageId::Updates)
    }

    fn name(self) -> &'static str {
        match self {
            PageId::Network => "Network",
            PageId::Bluetooth => "Bluetooth",
            PageId::Sound => "Sound",
            PageId::Notifications => "Notifications",
            PageId::Displays => "Displays",
            PageId::Appearance => "Appearance",
            PageId::ScreenLock => "Screen lock",
            PageId::Power => "Power",
            PageId::Users => "Users",
            PageId::Keyboard => "Keyboard & mouse",
            PageId::Printers => "Printers",
            PageId::DateTime => "Date & time",
            PageId::DefaultApps => "Default apps",
            PageId::Updates => "Updates",
            PageId::About => "About",
        }
    }

    fn icon(self) -> Icon {
        match self {
            PageId::Network => Icon::Globe,
            PageId::Bluetooth => Icon::Bluetooth,
            PageId::Sound => Icon::SpeakerHigh,
            PageId::Notifications => Icon::Notifications,
            PageId::Displays => Icon::Monitor,
            PageId::Appearance => Icon::Palette,
            PageId::ScreenLock => Icon::Lock,
            PageId::Power => Icon::Power,
            PageId::Users => Icon::Users,
            PageId::Keyboard => Icon::Keyboard,
            PageId::Printers => Icon::Printer,
            PageId::DateTime => Icon::Clock,
            PageId::DefaultApps => Icon::Apps,
            PageId::Updates => Icon::RotateRight,
            PageId::About => Icon::Info,
        }
    }

    fn from_arg(arg: &str) -> Option<PageId> {
        match arg {
            "network" | "wifi" => Some(PageId::Network),
            "bluetooth" => Some(PageId::Bluetooth),
            "sound" => Some(PageId::Sound),
            "notifications" => Some(PageId::Notifications),
            "displays" => Some(PageId::Displays),
            "appearance" => Some(PageId::Appearance),
            "screen-lock" | "lock" => Some(PageId::ScreenLock),
            "power" => Some(PageId::Power),
            "users" => Some(PageId::Users),
            "keyboard" | "mouse" => Some(PageId::Keyboard),
            "printers" | "printer" => Some(PageId::Printers),
            "date-time" | "time" => Some(PageId::DateTime),
            "default-apps" => Some(PageId::DefaultApps),
            "updates" => Some(PageId::Updates),
            "about" => Some(PageId::About),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
enum Message {
    Go(PageId),
    /// Another start asked for a page.
    Asked(String),
    /// Network, Bluetooth and sound state.
    Service(services::Update),
    Network(network::Message),
    Bluetooth(bluetooth::Message),
    Sound(sound::Message),
    Power(power::Message),
    Users(users::Message),
    Keyboard(input::Message),
    Printers(printers::Message),
    DefaultApps(default_apps::Message),
    DateTime(datetime::Message),
    Night(night::Message),
    Updates(updates::Message),
    Displays(displays::Message),
    Appearance(appearance::Message),
    Lock(lock::Message),
    Notifications(notifications::Message),
    /// Check whether the look changed.
    Look,
}

struct Settings {
    look: Look,
    follow: kindling::appearance::Follow,
    page: PageId,
    network: network::Page,
    bluetooth: bluetooth::Page,
    sound: sound::Page,
    power: power::Page,
    users: users::Page,
    keyboard: input::Page,
    printers: printers::Page,
    default_apps: default_apps::Page,
    datetime: datetime::Page,
    night: night::Page,
    updates: updates::Page,
    about: about::Page,
    displays: displays::Page,
    appearance: appearance::Page,
    lock: lock::Page,
    notifications: notifications::Page,
}

fn main() -> iced::Result {
    let arg = std::env::args().nth(1);
    let page = match &arg {
        None => PageId::Network,
        Some(arg) => PageId::from_arg(arg).unwrap_or_else(|| {
            eprintln!("usage: brasa-settings [network | bluetooth | sound | notifications | displays | appearance | screen-lock | power | users | keyboard | printers | date-time | default-apps | updates | about]");
            std::process::exit(2);
        }),
    };
    // Settings is open already: it switches to the page instead.
    if single::hand_over(arg.as_deref().unwrap_or("")) {
        return Ok(());
    }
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
            let s = Settings {
                look,
                follow,
                page: PageId::Displays,
                network: network::Page::default(),
                bluetooth: bluetooth::Page::default(),
                sound: sound::Page::default(),
                power: power::Page::load(),
                users: users::Page::default(),
                keyboard: input::Page::load(),
                printers: printers::Page::default(),
                default_apps: default_apps::Page::load(),
                datetime: datetime::Page::default(),
                night: night::Page::load(),
                updates: updates::Page::default(),
                about: about::Page::load(),
                displays: displays::Page::default(),
                appearance: appearance::Page::load(),
                lock: lock::Page::load(),
                notifications: notifications::Page::load(),
            };
            (s, Task::done(Message::Go(page)))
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
        Message::Go(page) => {
            let leaving = s.page;
            s.page = page;
            let mut tasks = Vec::new();
            // Look for nearby Bluetooth devices only while that page shows.
            if leaving == PageId::Bluetooth && page != PageId::Bluetooth {
                tasks.push(s.bluetooth.shown(false).map(Message::Bluetooth));
            }
            match page {
                PageId::Bluetooth => tasks.push(s.bluetooth.shown(true).map(Message::Bluetooth)),
                PageId::Network => tasks.push(s.network.shown().map(Message::Network)),
                PageId::Users => tasks.push(s.users.load().map(Message::Users)),
                PageId::Updates => tasks.push(Task::done(Message::Updates(updates::Message::Tick))),
                PageId::DateTime => tasks.push(s.datetime.load().map(Message::DateTime)),
                PageId::Printers => tasks.push(s.printers.load().map(Message::Printers)),
                // Apps installed since are listed.
                PageId::DefaultApps => s.default_apps = default_apps::Page::load(),
                // Apps that have notified since are listed.
                PageId::Notifications => s.notifications = notifications::Page::load(),
                _ => {}
            }
            return Task::batch(tasks);
        }
        Message::Asked(arg) => {
            if let Some(page) = PageId::from_arg(&arg) {
                return Task::done(Message::Go(page));
            }
        }
        Message::Service(update) => match update {
            services::Update::Network(state) => return s.network.update(network::Message::State(state)).map(Message::Network),
            services::Update::Bluetooth(state) => {
                let first = !s.bluetooth.available() && state.available;
                let task = s.bluetooth.update(bluetooth::Message::State(state)).map(Message::Bluetooth);
                // Opened on the Bluetooth page before its state came: look now.
                if first && s.page == PageId::Bluetooth {
                    return Task::batch([task, s.bluetooth.shown(true).map(Message::Bluetooth)]);
                }
                return task;
            }
            services::Update::Sound(state) => return s.sound.update(sound::Message::State(state)).map(Message::Sound),
            services::Update::Power(state) => return s.power.update(power::Message::State(state)).map(Message::Power),
            _ => {}
        },
        Message::Network(m) => return s.network.update(m).map(Message::Network),
        Message::Bluetooth(m) => return s.bluetooth.update(m).map(Message::Bluetooth),
        Message::Sound(m) => return s.sound.update(m).map(Message::Sound),
        Message::Power(m) => return s.power.update(m).map(Message::Power),
        Message::Users(m) => return s.users.update(m).map(Message::Users),
        Message::Keyboard(m) => return s.keyboard.update(m).map(Message::Keyboard),
        Message::Printers(m) => return s.printers.update(m).map(Message::Printers),
        Message::DefaultApps(m) => return s.default_apps.update(m).map(Message::DefaultApps),
        Message::DateTime(m) => return s.datetime.update(m).map(Message::DateTime),
        Message::Night(m) => s.night.update(m),
        Message::Updates(m) => return s.updates.update(m).map(Message::Updates),
        Message::Displays(m) => s.displays.update(m),
        Message::Appearance(m) => {
            let task = s.appearance.update(m).map(Message::Appearance);
            // Switch this window straight away rather than on the next check.
            return Task::batch([task, Task::done(Message::Look)]);
        }
        Message::Lock(m) => s.lock.update(m),
        Message::Notifications(m) => s.notifications.update(m),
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
    let services = Subscription::run(services::watch).map(Message::Service);
    let asked = Subscription::run(single::requests).map(Message::Asked);
    let mut subs = vec![screens, look, services, asked];
    // The update's progress, while the page shows.
    if s.page == PageId::Updates {
        subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Updates(updates::Message::Tick)));
    }
    // Printers and jobs change as things print.
    if s.page == PageId::Printers {
        subs.push(iced::time::every(Duration::from_secs(3)).map(|_| Message::Printers(printers::Message::Refresh)));
    }
    // Letting go of a dragged screen anywhere in the window drops it.
    if s.displays.dragging() {
        subs.push(iced::event::listen_with(|event, _, _| match event {
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Some(Message::Displays(displays::Message::Drop)),
            _ => None,
        }));
    }
    if s.displays.counting() {
        subs.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Displays(displays::Message::Tick)));
    }
    Subscription::batch(subs)
}

fn view(s: &Settings) -> Element<'_, Message> {
    let look = s.look;
    let p = look.theme.palette();
    // Bluetooth only on computers that have it (like the bar's icon).
    let pages = PageId::ALL
        .iter()
        .filter(|&&id| id != PageId::Bluetooth || s.bluetooth.available())
        .fold(column![].spacing(2), |c, &id| {
            let c = if id.starts_group() { c.push(Space::new().height(space::MD)) } else { c };
            c.push(k::list_row(look, Some(id.icon()), id.name(), s.page == id, Message::Go(id)))
        });
    let sidebar = container(pages).width(220).height(Length::Fill).padding(space::SM).style(move |_| container::Style {
        background: Some(Background::Color(p.surface[1])),
        ..container::Style::default()
    });
    let page: Element<'_, Message> = match s.page {
        PageId::Network => s.network.view(look).map(Message::Network),
        PageId::Bluetooth if s.bluetooth.available() => s.bluetooth.view(look).map(Message::Bluetooth),
        PageId::Bluetooth => column![ui::title("Bluetooth"), ui::card(look, ui::note(look, "This computer has no Bluetooth."))].spacing(space::LG).into(),
        PageId::Sound => s.sound.view(look).map(Message::Sound),
        PageId::Power => s.power.view(look).map(Message::Power),
        PageId::Users => s.users.view(look).map(Message::Users),
        PageId::Keyboard => s.keyboard.view(look).map(Message::Keyboard),
        PageId::Printers => s.printers.view(look).map(Message::Printers),
        PageId::DefaultApps => s.default_apps.view(look).map(Message::DefaultApps),
        PageId::Updates => s.updates.view(look).map(Message::Updates),
        PageId::DateTime => s.datetime.view(look).map(Message::DateTime),
        PageId::About => s.about.view(look),
        PageId::Displays => column![s.displays.view(look).map(Message::Displays), s.night.view(look).map(Message::Night)].spacing(space::LG).into(),
        PageId::Appearance => s.appearance.view(look).map(Message::Appearance),
        PageId::ScreenLock => s.lock.view(look).map(Message::Lock),
        PageId::Notifications => s.notifications.view(look).map(Message::Notifications),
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
