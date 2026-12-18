//! brasa-greeter: Brasa's login screen. greetd runs it inside Brasa's
//! compositor (kiosk mode), where it is a full-screen panel holding the
//! keyboard; it logs the chosen person in through greetd and starts their
//! session: the desktop, or with more than one (Blaze's game mode, see
//! `brasa_login::sessions`) the one picked under the card, which starts as
//! the person's last. The power button at the bottom right opens Sleep,
//! Restart and Shut down.

use std::time::Duration;

use brasa_login::{greetd, sessions, users, Card, Power, PASSWORD_FIELD};
use chrono::{DateTime, Local};
use iced::widget::{image, row};
use iced::{Color, Element, Task, Theme};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::{ButtonKind, Look};


struct Greeter {
    look: Look,
    users: Vec<users::User>,
    chosen: usize,
    sessions: Vec<sessions::Session>,
    /// Which of `sessions` to start.
    session: usize,
    wallpaper: Option<image::Handle>,
    now: DateTime<Local>,
    password: String,
    busy: bool,
    note: Option<String>,
    /// The power menu is open.
    power_open: bool,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Tick,
    Choose(usize),
    Session(usize),
    Password(String),
    Submit,
    LoggedIn(Result<(), String>),
    Opened,
    TogglePower,
    Power(Power),
}

fn main() -> Result<(), iced_layershell::Error> {
    let mode = brasa_login::mode();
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
        fonts: brasa_login::fonts().into_iter().map(Into::into).collect(),
        default_font: brasa_login::ui_font(),
        default_text_size: kindling::metrics::text::BODY.size.into(),
        antialiasing: true,
        ..Settings::default()
    };
    iced_layershell::application(
        move || {
            let users = users::login_users();
            let sessions = sessions::available();
            let session = users.first().map_or(0, |u| sessions::last(&u.name, &sessions));
            let greeter = Greeter {
                look: Look::new(mode, kindling::SizeMode::Desk),
                users,
                chosen: 0,
                sessions,
                session,
                wallpaper: brasa_login::wallpaper(mode).map(image::Handle::from_path),
                now: Local::now(),
                password: String::new(),
                busy: false,
                note: None,
                power_open: false,
            };
            (greeter, iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD)))
        },
        || "brasa-greeter".to_string(),
        update,
        view,
    )
    .style(|_: &Greeter, _: &Theme| iced::theme::Style { background_color: Color::BLACK, text_color: Color::WHITE })
    .subscription(|_| {
        iced::Subscription::batch([
            iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick),
            iced::event::listen_raw(opened),
        ])
    })
    .settings(settings)
    .run()
}

fn opened(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    matches!(event, iced::Event::Window(iced::window::Event::Opened { .. } | iced::window::Event::Focused)).then_some(Message::Opened)
}

fn update(g: &mut Greeter, message: Message) -> Task<Message> {
    match message {
        Message::Tick => {
            g.now = Local::now();
            if g.password.is_empty() && !g.busy {
                return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD));
            }
        }
        Message::Opened => return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD)),
        Message::Choose(i) => {
            if !g.busy && i < g.users.len() {
                g.chosen = i;
                g.session = sessions::last(&g.users[i].name, &g.sessions);
                g.password.clear();
                g.note = None;
                return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD));
            }
        }
        Message::Session(i) => {
            if !g.busy && i < g.sessions.len() {
                g.session = i;
                return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD));
            }
        }
        Message::Password(p) => {
            if !g.busy {
                g.password = p;
                g.note = None;
            }
        }
        Message::Submit => {
            let Some(user) = g.users.get(g.chosen) else { return Task::none() };
            if g.busy {
                return Task::none();
            }
            g.busy = true;
            let (name, password) = (user.name.clone(), std::mem::take(&mut g.password));
            let Some(session) = g.sessions.get(g.session) else { return Task::none() };
            let cmd = session.command.clone();
            let picked = session.name.clone();
            let (tx, rx) = futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let result = greetd::log_in(&name, &password, cmd);
                if result.is_ok() {
                    sessions::remember(&name, &picked);
                }
                let result = result.map_err(|e| match e {
                    greetd::LoginError::WrongPassword => "Wrong password. Try again.".to_string(),
                    greetd::LoginError::Other(e) => format!("Couldn't log in: {e}"),
                });
                let _ = tx.send(result);
            });
            return Task::perform(async move { rx.await.unwrap_or_else(|_| Err("Couldn't log in".into())) }, Message::LoggedIn);
        }
        // greetd starts the session and ends this greeter.
        Message::LoggedIn(Ok(())) => std::process::exit(0),
        Message::Power(p) => {
            if g.busy {
                return Task::none();
            }
            g.power_open = false;
            g.note = p.run();
        }
        Message::TogglePower => g.power_open = !g.power_open,
        Message::LoggedIn(Err(e)) => {
            g.busy = false;
            g.note = Some(e);
            return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD));
        }
        _ => {}
    }
    Task::none()
}

fn view(g: &Greeter) -> Element<'_, Message> {
    let user = g.users.get(g.chosen);
    // More than one person: their names above the card, to pick from.
    let above = (g.users.len() > 1).then(|| {
        g.users
            .iter()
            .enumerate()
            .fold(row![].spacing(kindling::space::XS), |r, (i, u)| {
                let kind = if i == g.chosen { ButtonKind::Primary } else { ButtonKind::Secondary };
                r.push(kindling::components::button(g.look, kind, &u.full_name, Message::Choose(i)))
            })
            .into()
    });
    // More than one session: which to start, under the card.
    let below = (g.sessions.len() > 1).then(|| {
        g.sessions
            .iter()
            .enumerate()
            .fold(row![].spacing(kindling::space::XS), |r, (i, s)| {
                let kind = if i == g.session { ButtonKind::Primary } else { ButtonKind::Secondary };
                r.push(kindling::components::button(g.look, kind, &s.name, Message::Session(i)))
            })
            .into()
    });
    brasa_login::screen(
        g.look,
        g.wallpaper.as_ref(),
        g.now,
        Card {
            initial: user.map(|u| u.initial()).unwrap_or_default(),
            picture: user.and_then(|u| u.picture()),
            name: user.map(|u| u.full_name.as_str()).unwrap_or("No one can log in"),
            password: &g.password,
            busy: g.busy,
            note: g.note.as_deref(),
            on_input: Message::Password,
            on_submit: Message::Submit,
            above,
            below,
            corner: Some(brasa_login::power_corner(g.look, g.power_open, Message::TogglePower, Message::Power)),
        },
    )
}
