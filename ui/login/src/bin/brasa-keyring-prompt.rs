//! brasa-keyring-prompt: asks for the keyring's password (saved passwords,
//! oo7). `brasa-keyring-agent` starts it for one request from oo7:
//!
//!   brasa-keyring-prompt --role unlock|create --service BUS_NAME
//!                        --request OBJECT_PATH --keyring LABEL
//!
//! It shows a card in the middle of the screen holding the keyboard, like the
//! admin prompt, and answers oo7 on the request object: `Accepted` with the
//! password written into a socket whose other end goes with the call (oo7
//! replies 0 when done, 1 when the password was wrong and the card stays),
//! `Rejected` on Cancel, then `Dismissed`. oo7's `Dismiss` signal (the app gave
//! up) closes the card.
//!
//! A keyring that no longer opens (its password was changed by an
//! administrator, or forgotten) can be started over from the card: after the
//! person's login password is checked, the old keyring files are put aside
//! (never deleted) and a new, empty login keyring takes the login password
//! (`brasa_services::keyring::start_over`).

use std::io::Write;
use std::os::fd::OwnedFd;

use iced::widget::{column, container, row, text, Space};
use iced::{Alignment, Background, Color, Element, Length, Task, Theme};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::text as type_scale;
use kindling::{space, ButtonKind, Look, Material};

const FIELD: &str = "keyring-password";
const WIDTH: u32 = 440;
const REQUEST: &str = "org.kde.secretprompter.request";

#[derive(Clone, Debug, PartialEq)]
enum Role {
    Unlock,
    Create,
}

#[derive(Clone, Debug)]
struct Request {
    role: Role,
    service: String,
    path: String,
    keyring: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// The keyring's password (or a new one, when making a keyring).
    Ask,
    /// Starting over: the login password.
    StartOver,
}

struct Prompt {
    look: Look,
    request: Request,
    user: String,
    stage: Stage,
    password: String,
    again: String,
    busy: bool,
    note: Option<String>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Opened,
    Tick,
    Password(String),
    Again(String),
    Submit,
    /// oo7's answer to Accepted: true when it opened (or was made).
    Answered(Result<bool, String>),
    Forgot,
    Back,
    StartedOver(Result<(), String>),
    Cancel,
}

fn parse() -> Result<Request, String> {
    let mut args = std::env::args().skip(1);
    let (mut role, mut service, mut path, mut keyring) = (None, None, None, None);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--role" => role = Some(match value.as_str() {
                "unlock" => Role::Unlock,
                "create" => Role::Create,
                other => return Err(format!("unknown role {other}")),
            }),
            "--service" => service = Some(value),
            "--request" => path = Some(value),
            "--keyring" => keyring = Some(value),
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(Request {
        role: role.ok_or("no --role")?,
        service: service.ok_or("no --service")?,
        path: path.ok_or("no --request")?,
        keyring: keyring.unwrap_or_else(|| "Login".into()),
    })
}

fn main() -> Result<(), iced_layershell::Error> {
    let request = match parse() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("brasa-keyring-prompt: {e}");
            std::process::exit(2);
        }
    };
    watch_dismiss(request.clone());
    let user = std::env::var("USER").unwrap_or_default();

    let mode = brasa_login::mode();
    let height = if request.role == Role::Create { 360 } else { 330 };
    let settings = Settings {
        layer_settings: LayerShellSettings {
            anchor: Anchor::empty(),
            layer: Layer::Overlay,
            size: Some((WIDTH, height)),
            exclusive_zone: 0,
            keyboard_interactivity: KeyboardInteractivity::Exclusive,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
        fonts: brasa_login::fonts().into_iter().map(Into::into).collect(),
        default_font: brasa_login::ui_font(),
        default_text_size: type_scale::BODY.size.into(),
        antialiasing: true,
        ..Settings::default()
    };
    iced_layershell::application(
        move || {
            let prompt = Prompt { look: Look::new(mode, kindling::SizeMode::Desk), request: request.clone(), user: user.clone(), stage: Stage::Ask, password: String::new(), again: String::new(), busy: false, note: None };
            (prompt, focus())
        },
        || "brasa-keyring-prompt".to_string(),
        update,
        view,
    )
    .style(|_: &Prompt, _: &Theme| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: Color::WHITE })
    .subscription(|_| iced::Subscription::batch([iced::event::listen_raw(event), iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Tick)]))
    .settings(settings)
    .run()
}

/// oo7 sends `Dismiss` on the request when the app stops waiting: close.
fn watch_dismiss(request: Request) {
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return };
        rt.block_on(async move {
            use futures::StreamExt;
            let Ok(conn) = zbus::Connection::session().await else { return };
            let Ok(rule) = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(request.service.as_str()).and_then(|b| b.path(request.path.as_str())).and_then(|b| b.interface(REQUEST)).and_then(|b| b.member("Dismiss")).map(|b| b.build()) else { return };
            let Ok(mut stream) = zbus::MessageStream::for_match_rule(rule, &conn, None).await else { return };
            if stream.next().await.is_some() {
                std::process::exit(1);
            }
        });
    });
}

async fn call(request: &Request, method: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) -> Result<zbus::Message, String> {
    let conn = zbus::Connection::session().await.map_err(|e| e.to_string())?;
    conn.call_method(Some(request.service.as_str()), request.path.as_str(), Some(REQUEST), method, body).await.map_err(|e| e.to_string())
}

/// Hands oo7 the password: written into one end of a socket pair, the other
/// end sent with `Accepted`. Its answer: 0 done, 1 wrong password (keep).
async fn accept(request: Request, password: String) -> Result<bool, String> {
    let (mut ours, theirs) = std::os::unix::net::UnixStream::pair().map_err(|e| e.to_string())?;
    ours.write_all(password.as_bytes()).map_err(|e| e.to_string())?;
    drop(ours);
    let fd = zbus::zvariant::OwnedFd::from(OwnedFd::from(theirs));
    let reply = call(&request, "Accepted", &(fd,)).await?;
    let body = reply.body();
    let action = body.deserialize::<u32>().or_else(|_| body.deserialize::<i32>().map(|v| v as u32)).map_err(|e| e.to_string())?;
    if action == 0 {
        let _ = call(&request, "Dismissed", &()).await;
    }
    Ok(action == 0)
}

async fn reject(request: Request) {
    let _ = call(&request, "Rejected", &()).await;
    let _ = call(&request, "Dismissed", &()).await;
}

/// Checks the login password, ends oo7's request, then starts over.
async fn start_over(request: Request, user: String, password: String) -> Result<(), String> {
    let (u, p) = (user.clone(), password.clone());
    let checked = blocking(move || brasa_login::pam::authenticate("brasa-lock", &u, &p)).await;
    if !matches!(checked, Some(Ok(()))) {
        return Err("That isn't your login password.".into());
    }
    reject(request).await;
    match blocking(move || brasa_services::keyring::start_over(&user, &password)).await {
        Some(Ok(kept)) => {
            eprintln!("brasa-keyring-prompt: old keyring kept in {}", kept.display());
            Ok(())
        }
        Some(Err(e)) => Err(e),
        None => Err("starting over stopped".into()),
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = futures::channel::oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.await.ok()
}

fn focus() -> Task<Message> {
    iced::widget::operation::focus(iced::widget::Id::new(FIELD))
}

/// Raw, because the focused password field keeps Escape to itself.
fn event(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    use iced::keyboard::{key::Named, Event, Key};
    match event {
        iced::Event::Window(iced::window::Event::Opened { .. } | iced::window::Event::Focused) => Some(Message::Opened),
        iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Cancel),
        _ => None,
    }
}

fn update(p: &mut Prompt, message: Message) -> Task<Message> {
    match message {
        Message::Opened => return focus(),
        Message::Tick if p.password.is_empty() && !p.busy => return focus(),
        Message::Password(s) if !p.busy => {
            p.password = s;
            p.note = None;
        }
        Message::Again(s) if !p.busy => {
            p.again = s;
            p.note = None;
        }
        Message::Submit => {
            if p.busy || p.password.is_empty() {
                return Task::none();
            }
            if p.stage == Stage::StartOver {
                p.busy = true;
                let (request, user, password) = (p.request.clone(), p.user.clone(), std::mem::take(&mut p.password));
                return Task::perform(start_over(request, user, password), Message::StartedOver);
            }
            if p.request.role == Role::Create && p.password != p.again {
                p.note = Some("The two passwords are different.".into());
                return Task::none();
            }
            p.busy = true;
            let (request, password) = (p.request.clone(), std::mem::take(&mut p.password));
            p.again.clear();
            return Task::perform(accept(request, password), Message::Answered);
        }
        Message::Answered(Ok(true)) | Message::StartedOver(Ok(())) => std::process::exit(0),
        Message::Answered(Ok(false)) => {
            p.busy = false;
            p.note = Some("Wrong password. Try again.".into());
            return focus();
        }
        Message::Answered(Err(e)) | Message::StartedOver(Err(e)) => {
            eprintln!("brasa-keyring-prompt: {e}");
            p.busy = false;
            p.note = Some(e);
            return focus();
        }
        Message::Forgot if !p.busy => {
            p.stage = Stage::StartOver;
            p.password.clear();
            p.note = None;
            return focus();
        }
        Message::Back if !p.busy => {
            p.stage = Stage::Ask;
            p.password.clear();
            p.note = None;
            return focus();
        }
        Message::Cancel if !p.busy => {
            let request = p.request.clone();
            return Task::perform(reject(request), |_| std::process::exit(1));
        }
        _ => {}
    }
    Task::none()
}

fn view(p: &Prompt) -> Element<'_, Message> {
    let mode = p.look.theme;
    let pal = mode.palette();
    let keyring = p.request.keyring.as_str();

    let (title, reason, label, action) = match (p.stage, &p.request.role) {
        (Stage::Ask, Role::Unlock) => (
            "Open your saved passwords".to_string(),
            format!("An app wants passwords saved in the keyring “{keyring}”, which is locked. Its password is the login password you had when it last opened."),
            "Keyring password",
            "Open",
        ),
        (Stage::Ask, Role::Create) => (
            format!("Choose a password for “{keyring}”"),
            "An app wants to make a new keyring to save passwords in. Use your login password to have it open when you log in.".to_string(),
            "New password",
            "Make keyring",
        ),
        (Stage::StartOver, _) => (
            "Start over with an empty keyring?".to_string(),
            "Your saved passwords are put aside, not deleted, and a new keyring opens with your login password from now on. Apps will ask you to sign in again.".to_string(),
            "Your login password",
            "Start over",
        ),
    };

    let icon = container(kindling::icons::icon(kindling::icons::Icon::Lock, kindling::icons::Weight::Bold, 28.0, pal.accent.on_fill))
        .center_x(56)
        .center_y(56)
        .style(move |_| container::Style { background: Some(Background::Color(pal.accent.fill)), border: iced::border::rounded(28), ..container::Style::default() });
    let mut title_font = type_scale::HEADLINE.font();
    title_font.weight = iced::font::Weight::Semibold;
    let title = kindling::styled(title, type_scale::HEADLINE).font(title_font).align_x(text::Alignment::Center);
    let reason = kindling::styled(reason, type_scale::FOOTNOTE).color(pal.text.on_glass).align_x(text::Alignment::Center).width(Length::Fill);

    let mut field = kindling::components::field(p.look, label, &p.password, Message::Password).secure(true).id(iced::widget::Id::new(FIELD)).width(Length::Fill);
    let mut body = column![icon, title, reason].spacing(space::SM).align_x(Alignment::Center);
    body = body.push(Space::new().height(space::XS));
    if p.stage == Stage::Ask && p.request.role == Role::Create {
        let mut again = kindling::components::field(p.look, "Again", &p.again, Message::Again).secure(true).width(Length::Fill);
        if !p.busy {
            again = again.on_submit(Message::Submit);
        }
        body = body.push(field).push(again);
    } else {
        if !p.busy {
            field = field.on_submit(Message::Submit);
        }
        body = body.push(field);
    }
    let note = p.note.clone().unwrap_or_else(|| if p.busy { "Checking…".into() } else { String::new() });
    body = body.push(kindling::styled(note, type_scale::FOOTNOTE).color(pal.text.on_glass));

    // Starting over is offered for the login keyring only: other keyrings
    // were made with a password of their own.
    let mut buttons = row![].spacing(space::XS).align_y(Alignment::Center);
    match p.stage {
        Stage::Ask if p.request.role == Role::Unlock && keyring.eq_ignore_ascii_case("login") => {
            buttons = buttons.push(kindling::components::button(p.look, ButtonKind::Ghost, "Forgot it?", Message::Forgot));
        }
        Stage::StartOver => buttons = buttons.push(kindling::components::button(p.look, ButtonKind::Ghost, "Back", Message::Back)),
        _ => {}
    }
    let kind = if p.stage == Stage::StartOver { ButtonKind::Destructive } else { ButtonKind::Primary };
    buttons = buttons
        .push(Space::new().width(Length::Fill))
        .push(kindling::components::button(p.look, ButtonKind::Secondary, "Cancel", Message::Cancel))
        .push(kindling::components::button(p.look, kind, action, Message::Submit));
    body = body.push(buttons);

    // Nothing is blurred behind it, so the card uses the solid glass tint, as
    // on the admin prompt.
    container(body)
        .padding(space::XL)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |theme| {
            let mut style = kindling::glass_style(mode, Material::Thick, kindling::radius::XL)(theme);
            style.background = Some(Background::Color(mode.palette().glass(Material::Thick).solid_tint));
            style
        })
        .into()
}
