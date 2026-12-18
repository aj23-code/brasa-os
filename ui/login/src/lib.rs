//! Brasa's lock screen (`brasa-lock`) and login screen (`brasa-greeter`):
//! one look, built from Kindling. The wallpaper, the time and date, and a
//! glass card with the person's initial, name and a password field.
//!
//! The lock screen is a session-lock client (Brasa's compositor draws only it
//! while locked, and keeps the session locked if it crashes) and checks the
//! password with PAM. The login screen runs inside the compositor's kiosk
//! mode under greetd and logs in through greetd's socket.
//!
//! `brasa-admin-prompt` asks for a password when an app needs administrator
//! rights (polkit), in the same look.

pub mod greetd;
pub mod pam;
pub mod polkit;
pub mod sessions;
pub mod users;

use std::path::{Path, PathBuf};

use iced::widget::{button, column, container, image, row, stack, Space};
use iced::{Alignment, Background, Color, Element, Font, Length};
use kindling::metrics::text as type_scale;
use kindling::components::{self as k, ButtonKind};
use kindling::icons::Weight;
use kindling::{icon, space, Icon, Look, Material, Mode};

/// The password field, for focusing it.
pub const PASSWORD_FIELD: &str = "password";

/// The look chosen in Settings (dark or light, accent colour; the login
/// screen has no settings file and so uses the session's `KINDLING_MODE`).
/// Also switches Kindling to that accent colour.
pub fn mode() -> Mode {
    let look = kindling::appearance::load();
    kindling::set_accent(look.accent);
    look.mode
}

/// Fonts named by `KINDLING_FONT` and `KINDLING_DISPLAY_FONT`.
pub fn fonts() -> Vec<Vec<u8>> {
    ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .filter_map(|path| std::fs::read(&path).map_err(|e| eprintln!("brasa-login: could not read font {path}: {e}")).ok())
        .collect()
}

pub fn ui_font() -> Font {
    Font::with_name(kindling::metrics::UI_FAMILY)
}

/// The wallpaper chosen in Settings, else the session's (`BRASA_WALLPAPER`):
/// one image, or a KDE-style folder with contents/images and
/// contents/images_dark, from which the biggest image up to 4K for the mode
/// (bigger ones take long to decode).
pub fn wallpaper(mode: Mode) -> Option<PathBuf> {
    let chosen = brasa_config::load_from(&brasa_config::path()).0.appearance.wallpaper_path();
    let path = chosen.or_else(|| std::env::var_os("BRASA_WALLPAPER").map(PathBuf::from))?;
    if path.is_file() {
        return Some(path);
    }
    let dirs = if mode == Mode::Dark { ["contents/images_dark", "contents/images"] } else { ["contents/images", "contents/images_dark"] };
    dirs.iter().find_map(|d| biggest_image(&path.join(d)))
}

fn biggest_image(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("jpg" | "jpeg" | "png")))
        .max_by_key(|p| {
            let n = pixels(p);
            // Up to 4K, bigger is better; past it, smaller is.
            if n <= 3840 * 2160 { n } else { u64::MAX - n }
        })
}

/// "3840x2160.jpg" → 3840 * 2160.
fn pixels(path: &Path) -> u64 {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let mut parts = stem.split('x').map(|n| n.parse::<u64>().unwrap_or(0));
    parts.next().unwrap_or(0) * parts.next().unwrap_or(0)
}

/// The power choices in the screen's corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Sleep,
    Restart,
    ShutDown,
}

impl Power {
    pub const ALL: [Power; 3] = [Power::Sleep, Power::Restart, Power::ShutDown];

    pub fn label(self) -> &'static str {
        match self {
            Power::Sleep => "Sleep",
            Power::Restart => "Restart",
            Power::ShutDown => "Shut down",
        }
    }

    /// Through logind (systemctl), which lets the person at the computer do
    /// these from the login and lock screens.
    fn verb(self) -> &'static str {
        match self {
            Power::Sleep => "suspend",
            Power::Restart => "reboot",
            Power::ShutDown => "poweroff",
        }
    }

    /// Do it; what went wrong, if it didn't work, as a line for the card.
    pub fn run(self) -> Option<String> {
        let failed = match std::process::Command::new("systemctl").arg(self.verb()).output() {
            Ok(out) if out.status.success() => return None,
            Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
            Err(e) => e.to_string(),
        };
        eprintln!("brasa-login: {} failed: {failed}", self.verb());
        Some(format!("Couldn't {}.", self.label().to_lowercase()))
    }
}

/// A round button that stays readable over any wallpaper.
fn round_button<'a, M: Clone + 'a>(look: Look, glyph: Icon, on_press: M) -> button::Button<'a, M> {
    let p = look.theme.palette();
    button(container(icon(glyph, Weight::Regular, kindling::icons::size::MD, p.text.primary)).center(Length::Fill))
        .width(44)
        .height(44)
        .padding(0)
        .on_press(on_press)
        .style(move |_, status| {
            let glass = p.glass(Material::Thick).solid_tint;
            let fill = match status {
                button::Status::Hovered | button::Status::Pressed => p.surface[3],
                _ => glass,
            };
            button::Style { background: Some(Background::Color(fill)), border: iced::border::rounded(22), text_color: p.text.primary, ..Default::default() }
        })
}

/// The corner's power button, and above it, when `open`, its menu: Sleep,
/// Restart, Shut down.
pub fn power_corner<'a, M: Clone + 'a>(look: Look, open: bool, toggle: M, choose: fn(Power) -> M) -> Element<'a, M> {
    let mode = look.theme;
    let mut corner = column![].spacing(space::SM).align_x(Alignment::End);
    if open {
        let items = Power::ALL.into_iter().fold(column![].spacing(2), |c, power| c.push(k::menu_item(look, power.label(), None, false, false, choose(power))));
        corner = corner.push(container(items).padding(space::XS).width(180).style(move |theme| {
            let mut style = kindling::glass_style(mode, Material::Thick, kindling::radius::LG)(theme);
            style.background = Some(Background::Color(mode.palette().glass(Material::Thick).solid_tint));
            style
        }));
    }
    corner.push(round_button(look, Icon::Power, toggle)).into()
}

/// What the card says and does.
pub struct Card<'a, M> {
    pub initial: String,
    /// Their picture (chosen in Settings), shown instead of the initial.
    pub picture: Option<image::Handle>,
    pub name: &'a str,
    pub password: &'a str,
    /// Checking the password now: the field waits.
    pub busy: bool,
    /// What went wrong, or a hint.
    pub note: Option<&'a str>,
    pub on_input: fn(String) -> M,
    pub on_submit: M,
    /// Shown above the card (the login screen's choice of person).
    pub above: Option<Element<'a, M>>,
    /// Shown under the card (the login screen's choice of session, when
    /// there is more than one).
    pub below: Option<Element<'a, M>>,
    /// Shown at the bottom right (the power button, [`power_corner`]).
    pub corner: Option<Element<'a, M>>,
}

/// The whole screen: wallpaper, time and date, the card.
pub fn screen<'a, M: Clone + 'a>(look: Look, wallpaper: Option<&image::Handle>, now: chrono::DateTime<chrono::Local>, card: Card<'a, M>) -> Element<'a, M> {
    let mode = look.theme;
    let p = mode.palette();
    let white = Color::WHITE;

    // Behind: the wallpaper, dimmed so the card and clock read on any image.
    let backdrop: Element<'a, M> = match wallpaper {
        Some(h) => image(h.clone()).content_fit(iced::ContentFit::Cover).width(Length::Fill).height(Length::Fill).into(),
        None => container(Space::new()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(p.surface[0])),
            ..container::Style::default()
        }).into(),
    };
    let dim = container(Space::new()).width(Length::Fill).height(Length::Fill).style(|_| container::Style {
        background: Some(Background::Color(Color { a: 0.35, ..Color::BLACK })),
        ..container::Style::default()
    });

    let mut clock_font = type_scale::DISPLAY.font();
    clock_font.weight = iced::font::Weight::Semibold;
    let clock = column![
        kindling::styled(now.format("%H:%M").to_string(), type_scale::DISPLAY)
            .size(type_scale::DISPLAY.size * 2.0)
            .line_height(iced::widget::text::LineHeight::Relative(1.1))
            .font(clock_font)
            .color(white),
        kindling::styled(now.format("%A %-d %B").to_string(), type_scale::TITLE_3).color(white),
    ]
    .spacing(space::XS)
    .align_x(Alignment::Center);

    // The card: picture (or initial badge), name, password field, note.
    let badge: Element<'a, M> = match card.picture {
        Some(handle) => image(handle).width(72).height(72).content_fit(iced::ContentFit::Cover).border_radius(36).into(),
        None => container(kindling::styled(card.initial, type_scale::TITLE_2).color(p.accent.on_fill))
            .center_x(72)
            .center_y(72)
            .style(move |_| container::Style {
                background: Some(Background::Color(p.accent.fill)),
                border: iced::border::rounded(36),
                ..container::Style::default()
            })
            .into(),
    };
    let mut name_font = type_scale::HEADLINE.font();
    name_font.weight = iced::font::Weight::Semibold;
    let mut field = kindling::components::field(look, "Password", card.password, card.on_input)
        .secure(true)
        .id(iced::widget::Id::new(PASSWORD_FIELD))
        .width(Length::Fill);
    if !card.busy {
        field = field.on_submit(card.on_submit.clone());
    }
    // Enter logs in too; the arrow is there to click.
    let go = k::icon_button(look, ButtonKind::Primary, Icon::ArrowRight, card.on_submit.clone())
        .on_press_maybe((!card.busy && !card.password.is_empty()).then(|| card.on_submit.clone()));
    let entry = row![field, go].spacing(space::SM).align_y(Alignment::Center);
    // Only when there is something to say (checking, or what went wrong),
    // just under the card in white like the clock. The line keeps its place
    // so nothing jumps, and being outside the card it leaves no gap in it.
    let note: Element<'a, M> = match (card.note, card.busy) {
        (Some(note), _) => kindling::styled(note, type_scale::FOOTNOTE).color(white).into(),
        (None, true) => kindling::styled("Checking…", type_scale::FOOTNOTE).color(white).into(),
        (None, false) => Space::new().height(type_scale::FOOTNOTE.line_height).into(),
    };
    let inner = column![
        badge,
        kindling::styled(card.name, type_scale::HEADLINE).font(name_font),
        Space::new().height(space::XS),
        entry,
    ]
    .spacing(space::SM)
    .align_x(Alignment::Center);
    // Nothing blurs behind a lock or login screen, so the card uses the solid
    // glass tint to stay readable over any wallpaper.
    let glass = container(inner).padding(space::XL).width(340).style(move |theme| {
        let mut style = kindling::glass_style(mode, Material::Thick, kindling::radius::XL)(theme);
        style.background = Some(Background::Color(mode.palette().glass(Material::Thick).solid_tint));
        style
    });

    let mut middle = column![clock, Space::new().height(space::XXL)].align_x(Alignment::Center);
    if let Some(above) = card.above {
        middle = middle.push(above).push(Space::new().height(space::MD));
    }
    middle = middle.push(glass).push(Space::new().height(space::SM)).push(note);
    if let Some(below) = card.below {
        middle = middle.push(Space::new().height(space::MD)).push(below);
    }

    let mut layers = stack![backdrop, dim, container(middle).center(Length::Fill)];
    if let Some(corner) = card.corner {
        layers = layers.push(container(corner).padding(space::LG).align_right(Length::Fill).align_bottom(Length::Fill));
    }
    layers.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_biggest_wallpaper() {
        assert_eq!(pixels(Path::new("/w/contents/images/3840x2160.jpg")), 3840 * 2160);
        assert_eq!(pixels(Path::new("/w/contents/images/screenshot.jpg")), 0);
    }
}
