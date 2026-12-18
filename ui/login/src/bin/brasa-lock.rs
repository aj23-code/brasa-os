//! brasa-lock: Brasa's lock screen. Locks the session (ext-session-lock), shows
//! the wallpaper, time and the person's card on every screen, and unlocks once
//! PAM accepts the password. The power button at the bottom right opens
//! Sleep, Restart and Shut down. If it crashes, Brasa's compositor keeps the
//! session locked and starts it again.

use std::time::Duration;

use brasa_login::{users, Card, Power, PASSWORD_FIELD};
use chrono::{DateTime, Local};
use iced::widget::image;
use iced::{Color, Element, Task, Theme};
use iced_sessionlock::to_session_message;
use kindling::Look;

struct Lock {
    look: Look,
    user: users::User,
    wallpaper: Option<image::Handle>,
    now: DateTime<Local>,
    password: String,
    busy: bool,
    note: Option<String>,
    /// The power menu is open.
    power_open: bool,
}

#[to_session_message]
#[derive(Debug, Clone)]
enum Message {
    Tick,
    Password(String),
    Submit,
    Checked(bool),
    /// A screen's lock window opened: put the cursor in the password field.
    Opened,
    TogglePower,
    Power(Power),
}

fn main() -> Result<(), iced_sessionlock::Error> {
    let mode = brasa_login::mode();
    let settings = iced_sessionlock::Settings {
        fonts: brasa_login::fonts().into_iter().map(Into::into).collect(),
        default_font: brasa_login::ui_font(),
        default_text_size: kindling::metrics::text::BODY.size.into(),
        antialiasing: true,
        ..Default::default()
    };
    iced_sessionlock::application(
        move || {
            let lock = Lock {
                look: Look::new(mode, kindling::SizeMode::Desk),
                user: users::current(),
                wallpaper: brasa_login::wallpaper(mode).map(image::Handle::from_path),
                now: Local::now(),
                password: String::new(),
                busy: false,
                note: None,
                power_open: false,
            };
            (lock, iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD)))
        },
        update,
        view,
    )
    .style(|_: &Lock, _: &Theme| iced::theme::Style { background_color: Color::BLACK, text_color: Color::WHITE })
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

fn update(lock: &mut Lock, message: Message) -> Task<Message> {
    match message {
        Message::Tick => {
            lock.now = Local::now();
            // Until something is typed, keep the field focused (in case the
            // window opened before the focus request).
            if lock.password.is_empty() && !lock.busy {
                return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD));
            }
        }
        Message::Opened => return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD)),
        Message::Password(p) => {
            if !lock.busy {
                lock.password = p;
                lock.note = None;
            }
        }
        Message::Submit => {
            if lock.busy || lock.password.is_empty() {
                return Task::none();
            }
            lock.busy = true;
            let (user, password) = (lock.user.name.clone(), std::mem::take(&mut lock.password));
            let (tx, rx) = futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let ok = brasa_login::pam::authenticate("brasa-lock", &user, &password).is_ok();
                let _ = tx.send(ok);
            });
            return Task::perform(async move { rx.await.unwrap_or(false) }, Message::Checked);
        }
        Message::Checked(true) => return Task::done(Message::UnLock),
        Message::Checked(false) => {
            lock.busy = false;
            lock.note = Some("Wrong password. Try again.".into());
            return iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD));
        }
        Message::TogglePower => lock.power_open = !lock.power_open,
        Message::Power(p) => {
            lock.power_open = false;
            lock.note = p.run();
        }
        Message::UnLock => {}
    }
    Task::none()
}

fn view(lock: &Lock, _window: iced::window::Id) -> Element<'_, Message> {
    brasa_login::screen(
        lock.look,
        lock.wallpaper.as_ref(),
        lock.now,
        Card {
            initial: lock.user.initial(),
            picture: lock.user.picture(),
            name: &lock.user.full_name,
            password: &lock.password,
            busy: lock.busy,
            note: lock.note.as_deref(),
            on_input: Message::Password,
            on_submit: Message::Submit,
            above: None,
            below: None,
            corner: Some(brasa_login::power_corner(lock.look, lock.power_open, Message::TogglePower, Message::Power)),
        },
    )
}
