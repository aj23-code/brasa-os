//! brasa-admin-prompt: asks for a password when an app needs administrator
//! rights (polkit). `brasa-polkit-agent` starts it with the request as JSON
//! on stdin (see `brasa_login::polkit::Request`); it shows a card in the
//! middle of the screen holding the keyboard, checks the password through
//! polkit's helper, and exits 0 when allowed, 1 when cancelled, 2 on error.

use brasa_login::polkit::{self, Outcome, Request};
use brasa_login::users::{self, User};
use iced::widget::{column, container, row, text, Space};
use iced::{Alignment, Background, Color, Element, Length, Task, Theme};
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::text as type_scale;
use kindling::{space, ButtonKind, Look, Material};

const FIELD: &str = "admin-password";
const WIDTH: u32 = 420;

struct Prompt {
    look: Look,
    request: Request,
    people: Vec<User>,
    chosen: usize,
    password: String,
    busy: bool,
    note: Option<String>,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Opened,
    Tick,
    Choose(usize),
    Password(String),
    Allow,
    Checked(Result<Outcome, String>),
    Cancel,
}

fn main() -> Result<(), iced_layershell::Error> {
    let mut input = String::new();
    let request: Request = match std::io::Read::read_to_string(&mut std::io::stdin(), &mut input).map_err(|e| e.to_string()).and_then(|_| serde_json::from_str(&input).map_err(|e| e.to_string())) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("brasa-admin-prompt: unreadable request: {e}");
            std::process::exit(2);
        }
    };
    let people = users::approvers(&request.uids, &request.gids);
    if people.is_empty() {
        eprintln!("brasa-admin-prompt: no one can approve {}", request.action);
        std::process::exit(2);
    }

    let mode = brasa_login::mode();
    // Sized to what it holds, top to bottom: padding, badge, title, the
    // reason (taller when long), field, note and buttons, with the gaps
    // between; a row of names when more than one person may approve.
    // About 56 characters fit on a line of the reason.
    let lines = request.message.chars().count().div_ceil(56).clamp(1, 5) as f32;
    let control = Look::new(mode, kindling::SizeMode::Desk).control();
    let mut height = 2.0 * space::XL + 56.0 + type_scale::HEADLINE.line_height + lines * type_scale::FOOTNOTE.line_height
        + space::XS + control + type_scale::FOOTNOTE.line_height + control + 6.0 * space::SM + 4.0;
    if people.len() > 1 {
        height += control + space::SM;
    }
    let height = height.ceil() as u32;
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
            let prompt = Prompt { look: Look::new(mode, kindling::SizeMode::Desk), request: request.clone(), people: people.clone(), chosen: 0, password: String::new(), busy: false, note: None };
            (prompt, focus())
        },
        || "brasa-admin-prompt".to_string(),
        update,
        view,
    )
    .style(|_: &Prompt, _: &Theme| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: Color::WHITE })
    .subscription(|_| {
        // The field doesn't always take focus as the card opens: try again
        // each second while it is empty.
        iced::Subscription::batch([iced::event::listen_raw(event), iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Tick)])
    })
    .settings(settings)
    .run()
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
        Message::Choose(i) => {
            if !p.busy && i < p.people.len() {
                p.chosen = i;
                p.password.clear();
                p.note = None;
                return focus();
            }
        }
        Message::Password(s) => {
            if !p.busy {
                p.password = s;
                p.note = None;
            }
        }
        Message::Allow => {
            if p.busy || p.password.is_empty() {
                return Task::none();
            }
            p.busy = true;
            let user = p.people[p.chosen].name.clone();
            let (cookie, password) = (p.request.cookie.clone(), std::mem::take(&mut p.password));
            let (tx, rx) = futures::channel::oneshot::channel();
            std::thread::spawn(move || {
                let _ = tx.send(polkit::authenticate(&user, &cookie, &password));
            });
            return Task::perform(async move { rx.await.unwrap_or_else(|_| Err("the check stopped".into())) }, Message::Checked);
        }
        Message::Checked(Ok(Outcome::Allowed)) => std::process::exit(0),
        Message::Checked(Ok(Outcome::WrongPassword)) => {
            p.busy = false;
            p.note = Some("Wrong password. Try again.".into());
            return focus();
        }
        Message::Checked(Err(e)) => {
            eprintln!("brasa-admin-prompt: {e}");
            p.busy = false;
            p.note = Some("Couldn't check the password.".into());
            return focus();
        }
        Message::Cancel if !p.busy => std::process::exit(1),
        _ => {}
    }
    Task::none()
}

fn view(p: &Prompt) -> Element<'_, Message> {
    let mode = p.look.theme;
    let pal = mode.palette();
    let person = &p.people[p.chosen];

    let badge = container(kindling::styled(person.initial(), type_scale::TITLE_3).color(pal.accent.on_fill))
        .center_x(56)
        .center_y(56)
        .style(move |_| container::Style { background: Some(Background::Color(pal.accent.fill)), border: iced::border::rounded(28), ..container::Style::default() });
    let mut title_font = type_scale::HEADLINE.font();
    title_font.weight = iced::font::Weight::Semibold;
    let title = kindling::styled("Allow this change?", type_scale::HEADLINE).font(title_font);
    let reason = kindling::styled(p.request.message.as_str(), type_scale::FOOTNOTE).color(pal.text.on_glass).align_x(text::Alignment::Center).width(Length::Fill);

    let mut field = kindling::components::field(p.look, &format!("Password for {}", person.full_name), &p.password, Message::Password)
        .secure(true)
        .id(iced::widget::Id::new(FIELD))
        .width(Length::Fill);
    if !p.busy {
        field = field.on_submit(Message::Allow);
    }
    let note = p.note.as_deref().unwrap_or(if p.busy { "Checking…" } else { "An administrator's password is needed." });

    let mut body = column![badge, title, reason].spacing(space::SM).align_x(Alignment::Center);
    // More than one person may approve: their names, to pick from.
    if p.people.len() > 1 {
        let people = p.people.iter().enumerate().fold(row![].spacing(space::XS), |r, (i, u)| {
            let kind = if i == p.chosen { ButtonKind::Primary } else { ButtonKind::Secondary };
            r.push(kindling::components::button(p.look, kind, &u.full_name, Message::Choose(i)))
        });
        body = body.push(people);
    }
    let cancel = kindling::components::button(p.look, ButtonKind::Secondary, "Cancel", Message::Cancel);
    let allow = kindling::components::button(p.look, ButtonKind::Primary, "Allow", Message::Allow);
    let buttons = row![Space::new().width(Length::Fill), cancel, allow].spacing(space::XS);
    body = body.push(Space::new().height(space::XS)).push(field).push(kindling::styled(note, type_scale::FOOTNOTE).color(pal.text.on_glass)).push(buttons);

    // Nothing is blurred behind it, so the card uses the solid glass tint, as
    // on the lock and login screens.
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
