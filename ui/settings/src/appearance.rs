//! Appearance: dark or light, the accent colour, and the background picture
//! (one of the installed Brasa wallpapers, or a picture of your own).
//!
//! Everything is saved to `[appearance]` in the settings file as soon as it
//! is chosen; the compositor, the panels, Kindling apps and the settings
//! portal (so GTK apps and Firefox) follow within a second.
//!
//! A picture of your own is picked through the desktop's file chooser (the
//! xdg-desktop-portal FileChooser) and copied to
//! `~/.local/share/brasa/wallpapers`, so it stays even if the original is
//! moved or was on a USB stick.

use std::path::{Path, PathBuf};

use iced::widget::{button, column, container, image, row, stack, Space};
use iced::{Alignment, Background, Color, Element, Length, Shadow, Task, Vector};
use kindling::icons::Weight;
use kindling::metrics::text as type_scale;
use kindling::{icon, radius, space, styled, AccentColor, ButtonKind, Icon, Look, Mode};

use crate::ui;

/// An installed wallpaper (KDE package layout, as `pkgs/brasa-wallpapers.nix`
/// makes them).
#[derive(Clone, Debug, PartialEq)]
pub struct Wallpaper {
    /// Its folder name, which the settings file stores ("Brasa-Halo").
    pub id: String,
    pub name: String,
    /// Small previews of the dark and light pictures.
    pub preview_dark: Option<PathBuf>,
    pub preview_light: Option<PathBuf>,
}

impl Wallpaper {
    fn preview(&self, mode: Mode) -> Option<&PathBuf> {
        match mode {
            Mode::Dark => self.preview_dark.as_ref().or(self.preview_light.as_ref()),
            Mode::Light => self.preview_light.as_ref().or(self.preview_dark.as_ref()),
        }
    }
}

/// Every installed wallpaper, Brasa's own (the default) first, then by name.
/// A wallpaper installed in two places is listed once (the user's wins).
pub fn installed() -> Vec<Wallpaper> {
    let mut found: Vec<Wallpaper> = Vec::new();
    for dir in config::wallpaper_dirs() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let id = entry.file_name().to_string_lossy().to_string();
            if found.iter().any(|w| w.id == id) || !(path.join("contents/images").is_dir() || path.join("contents/images_dark").is_dir()) {
                continue;
            }
            found.push(read_package(&path, id));
        }
    }
    found.sort_by(|a, b| (a.id != "Brasa", a.name.to_lowercase()).cmp(&(b.id != "Brasa", b.name.to_lowercase())));
    found
}

fn read_package(path: &Path, id: String) -> Wallpaper {
    let name = std::fs::read_to_string(path.join("metadata.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["KPlugin"]["Name"].as_str().map(str::to_string))
        .unwrap_or_else(|| id.trim_start_matches("Brasa-").to_string());
    let file = |name: &str| Some(path.join("contents").join(name)).filter(|p| p.is_file());
    Wallpaper { name, preview_dark: file("screenshot.png"), preview_light: file("screenshot_light.png"), id }
}

/// What the background is set to.
#[derive(Clone, Debug, PartialEq)]
enum Background_ {
    Installed(String),
    Picture(PathBuf),
}

#[derive(Clone, Debug)]
pub enum Message {
    Mode(Mode),
    Accent(AccentColor),
    Wallpaper(String),
    ChoosePicture,
    Picked(Result<Option<PathBuf>, String>),
    UsePicture,
    /// Keep the dock hidden until the pointer reaches the bottom.
    DockAutohide(bool),
}

pub struct Page {
    settings: config::Appearance,
    dock_autohide: bool,
    wallpapers: Vec<Wallpaper>,
    /// The last picture of your own, offered again after picking another background.
    own_picture: Option<PathBuf>,
    problem: Option<String>,
}

impl Page {
    pub fn load() -> Page {
        let (settings, problem) = config::load_from(&config::path());
        let own_picture = settings.appearance.wallpaper.as_deref().filter(|w| w.contains('/')).map(PathBuf::from).or_else(latest_own_picture);
        Page { dock_autohide: settings.dock.autohide, settings: settings.appearance, wallpapers: installed(), own_picture, problem: problem.map(|p| format!("The settings file couldn't be read: {p}")) }
    }

    /// The look changed elsewhere (another Settings window, the file).
    pub fn reload(&mut self) {
        if let (settings, None) = config::load_from(&config::path()) {
            self.dock_autohide = settings.dock.autohide;
            self.settings = settings.appearance;
        }
    }

    fn background(&self) -> Background_ {
        match self.settings.wallpaper.as_deref().filter(|w| !w.is_empty()) {
            Some(w) if w.contains('/') => Background_::Picture(PathBuf::from(w)),
            Some(w) => Background_::Installed(w.to_string()),
            // Not chosen: the session's (normally Brasa's own).
            None => Background_::Installed(
                std::env::var_os("BRASA_WALLPAPER").map(PathBuf::from).and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_else(|| "Brasa".into()),
            ),
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if let Message::DockAutohide(on) = message {
            self.dock_autohide = on;
            self.problem = save_dock_autohide(on).err();
            return Task::none();
        }
        match message {
            Message::DockAutohide(_) => {}
            Message::Mode(mode) => self.settings.mode = Some(mode.name().into()),
            Message::Accent(accent) => self.settings.accent = Some(accent.name().into()),
            Message::Wallpaper(id) => self.settings.wallpaper = Some(id),
            Message::UsePicture => match &self.own_picture {
                Some(p) => self.settings.wallpaper = Some(p.to_string_lossy().into()),
                None => return Task::done(Message::ChoosePicture),
            },
            Message::ChoosePicture => return Task::perform(choose_picture(), Message::Picked),
            Message::Picked(Ok(None)) => return Task::none(),
            Message::Picked(Ok(Some(original))) => match keep_copy(&original) {
                Ok(copy) => {
                    self.settings.wallpaper = Some(copy.to_string_lossy().into());
                    self.own_picture = Some(copy);
                }
                Err(e) => {
                    self.problem = Some(format!("Couldn't use that picture: {e}"));
                    return Task::none();
                }
            },
            Message::Picked(Err(e)) => {
                self.problem = Some(format!("Couldn't open the file chooser: {e}"));
                return Task::none();
            }
        }
        self.problem = save(&self.settings).err();
        Task::none()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let p = look.theme.palette();
        let current = kindling::appearance::resolve(&self.settings);

        let modes = row![mode_tile(look, Mode::Dark, current.mode), mode_tile(look, Mode::Light, current.mode)].spacing(space::LG);

        let swatches = AccentColor::ALL.iter().fold(row![].spacing(space::MD), |r, &a| r.push(swatch(look, a, a == current.accent)));
        let accent = column![swatches, styled(current.accent.label(), type_scale::FOOTNOTE).color(p.text.secondary)].spacing(space::SM);

        let chosen = self.background();
        let mut tiles: Vec<Element<'_, Message>> = self
            .wallpapers
            .iter()
            .map(|w| picture_tile(look, w.preview(look.theme).cloned(), w.name.clone(), chosen == Background_::Installed(w.id.clone()), Message::Wallpaper(w.id.clone())))
            .collect();
        let own_chosen = matches!(chosen, Background_::Picture(_));
        let own = match &chosen {
            Background_::Picture(p) => Some(p.clone()),
            _ => self.own_picture.clone(),
        };
        tiles.push(match own {
            Some(path) => picture_tile(look, Some(path), "Your picture".into(), own_chosen, Message::UsePicture),
            None => add_tile(look),
        });
        let grid = grid(tiles);
        let choose = row![Space::new().width(Length::Fill), k_button(look, "Choose a picture…", Message::ChoosePicture)];

        let mut page = column![
            ui::title("Appearance"),
            ui::card(look, column![ui::heading("Style"), modes].spacing(space::MD)),
            ui::card(look, column![ui::heading("Accent colour"), accent].spacing(space::MD)),
            ui::card(look, column![ui::heading("Background"), grid, choose].spacing(space::MD)),
            ui::card(
                look,
                column![
                    ui::heading("Dock"),
                    ui::setting(look, "Hide the dock automatically", kindling::components::toggle(look, self.dock_autohide, Message::DockAutohide)),
                    ui::note(look, "It slides up when the pointer reaches the bottom of the screen. Behind a maximised window or a game it always hides."),
                ]
                .spacing(space::MD)
            ),
        ]
        .spacing(space::LG);
        if let Some(problem) = &self.problem {
            page = page.push(styled(problem.as_str(), type_scale::BODY).color(p.status.danger));
        }
        page.into()
    }
}

fn k_button<'a>(look: Look, label: &'a str, on_press: Message) -> Element<'a, Message> {
    kindling::components::button(look, ButtonKind::Secondary, label, on_press).into()
}

/// Tiles side by side, wrapping onto more rows as the window narrows.
fn grid(tiles: Vec<Element<'_, Message>>) -> Element<'_, Message> {
    iced::widget::Row::with_children(tiles).spacing(space::MD).wrap().vertical_spacing(space::MD).into()
}

/// A small check in a white circle: how a chosen tile or swatch is marked
/// (no outlines).
fn check_badge<'a>(look: Look) -> Element<'a, Message> {
    let p = look.theme.palette();
    container(icon(Icon::Check, Weight::Bold, 12.0, p.accent.fill))
        .center(20)
        .style(move |_| container::Style {
            background: Some(Background::Color(Color::WHITE)),
            border: iced::border::rounded(10),
            shadow: Shadow { color: Color { a: 0.35, ..Color::BLACK }, offset: Vector::new(0.0, 1.0), blur_radius: 3.0 },
            ..container::Style::default()
        })
        .into()
}

/// A miniature window in one mode, to choose dark or light.
fn mode_tile<'a>(look: Look, mode: Mode, chosen: Mode) -> Element<'a, Message> {
    let p = look.theme.palette();
    let m = mode.palette();
    let bar = |w: f32, c: Color| container(Space::new().width(w).height(8)).style(move |_| container::Style { background: Some(Background::Color(c)), border: iced::border::rounded(4), ..container::Style::default() });
    let window = container(
        column![
            bar(90.0, m.text.primary),
            bar(60.0, m.text.secondary),
            Space::new().height(Length::Fill),
            row![Space::new().width(Length::Fill), container(Space::new().width(44).height(18)).style(move |_| container::Style {
                background: Some(Background::Color(m.accent.fill)),
                border: iced::border::rounded(radius::SM),
                ..container::Style::default()
            })],
        ]
        .spacing(6),
    )
    .padding(space::MD)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(move |_| container::Style { background: Some(Background::Color(m.surface[1])), border: iced::border::rounded(radius::MD), ..container::Style::default() });
    let preview = container(window).padding(space::MD).width(200).height(120).style(move |_| container::Style {
        background: Some(Background::Color(m.surface[0])),
        border: iced::border::rounded(radius::LG),
        shadow: Shadow { color: p.shadow, offset: Vector::new(0.0, 2.0), blur_radius: 8.0 },
        ..container::Style::default()
    });
    let picked = mode == chosen;
    let face: Element<'a, Message> = if picked {
        stack![preview, container(check_badge(look)).padding(space::SM).align_right(200).align_bottom(120)].into()
    } else {
        preview.into()
    };
    let label = styled(if mode == Mode::Dark { "Dark" } else { "Light" }, if picked { type_scale::LABEL } else { type_scale::BODY }).color(if picked { p.text.primary } else { p.text.secondary });
    button(column![face, label].spacing(space::SM).align_x(Alignment::Center))
        .padding(0)
        .on_press(Message::Mode(mode))
        .style(|_, _| button::Style::default())
        .into()
}

/// One accent colour: a filled circle, with a check when chosen.
fn swatch<'a>(look: Look, accent: AccentColor, chosen: bool) -> Element<'a, Message> {
    let colour = accent.swatch();
    let inner: Element<'a, Message> = if chosen { icon(Icon::Check, Weight::Bold, 16.0, Color::WHITE).into() } else { Space::new().into() };
    let _ = look;
    button(container(inner).center(Length::Fill))
        .width(32)
        .height(32)
        .padding(0)
        .on_press(Message::Accent(accent))
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style {
                background: Some(Background::Color(colour)),
                border: iced::border::rounded(16),
                shadow: Shadow { color: Color { a: if hovered { 0.45 } else { 0.25 }, ..Color::BLACK }, offset: Vector::new(0.0, 1.0), blur_radius: if hovered { 6.0 } else { 3.0 } },
                ..button::Style::default()
            }
        })
        .into()
}

const TILE_W: f32 = 160.0;
const TILE_H: f32 = 90.0;

/// A background picture to choose, with its name under it.
fn picture_tile<'a>(look: Look, preview: Option<PathBuf>, name: String, chosen: bool, on_press: Message) -> Element<'a, Message> {
    let p = look.theme.palette();
    let picture: Element<'a, Message> = match preview {
        Some(path) => image(image::Handle::from_path(path)).width(TILE_W).height(TILE_H).content_fit(iced::ContentFit::Cover).border_radius(radius::MD).into(),
        None => container(Space::new()).width(TILE_W).height(TILE_H).style(move |_| container::Style { background: Some(Background::Color(p.surface[3])), border: iced::border::rounded(radius::MD), ..container::Style::default() }).into(),
    };
    let face: Element<'a, Message> = if chosen { stack![picture, container(check_badge(look)).padding(space::SM).align_right(TILE_W).align_bottom(TILE_H)].into() } else { picture };
    let label = styled(name, if chosen { type_scale::LABEL } else { type_scale::FOOTNOTE }).color(if chosen { p.text.primary } else { p.text.secondary });
    button(column![face, label].spacing(space::XS))
        .padding(0)
        .on_press(on_press)
        .style(|_, _| button::Style::default())
        .into()
}

/// The empty tile for a picture of your own.
fn add_tile<'a>(look: Look) -> Element<'a, Message> {
    let mode = look.theme;
    let p = mode.palette();
    let face = container(column![icon(Icon::Pictures, Weight::Regular, 24.0, p.text.secondary), styled("Your picture", type_scale::FOOTNOTE).color(p.text.secondary)].spacing(space::XS).align_x(Alignment::Center))
        .center_x(TILE_W)
        .center_y(TILE_H);
    button(face)
        .padding(0)
        .on_press(Message::ChoosePicture)
        .style(move |_, status| {
            let p = mode.palette();
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            button::Style { background: Some(Background::Color(if hovered { p.control_hover } else { p.control })), border: iced::border::rounded(radius::MD), ..button::Style::default() }
        })
        .into()
}

/// Ask the desktop's file chooser for a background picture. None: cancelled.
async fn choose_picture() -> Result<Option<PathBuf>, String> {
    pick_picture("Choose a background picture").await
}

/// Ask the desktop's file chooser for a picture. None: cancelled.
pub async fn pick_picture(title: &str) -> Result<Option<PathBuf>, String> {
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
    let request = SelectedFiles::open_file()
        .title(title)
        .accept_label("Use picture")
        .modal(true)
        .multiple(false)
        .filter(FileFilter::new("Pictures").mimetype("image/jpeg").mimetype("image/png").mimetype("image/webp"))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    match request.response() {
        Ok(files) => Ok(files.uris().first().and_then(|u| u.to_file_path().ok())),
        // Cancelled.
        Err(ashpd::Error::Response(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Where pictures of your own are kept.
fn own_pictures_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("brasa/wallpapers")
}

/// The most recently added picture of your own, if any.
fn latest_own_picture() -> Option<PathBuf> {
    std::fs::read_dir(own_pictures_dir()).ok()?.flatten().filter(|e| e.path().is_file()).max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok()).map(|e| e.path())
}

/// Copy a picture into Brasa's own folder (unless it is there already).
fn keep_copy(original: &Path) -> std::io::Result<PathBuf> {
    let dir = own_pictures_dir();
    if original.starts_with(&dir) {
        return Ok(original.to_path_buf());
    }
    std::fs::create_dir_all(&dir)?;
    let name = original.file_name().ok_or_else(|| std::io::Error::other("not a file"))?;
    let copy = dir.join(name);
    std::fs::copy(original, &copy)?;
    Ok(copy)
}

/// Write the appearance, keeping everything else in the file.
fn save_dock_autohide(on: bool) -> Result<(), String> {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        return Err(format!("Not saved, because the settings file couldn't be read: {problem}"));
    }
    settings.dock.autohide = on;
    config::save_to(&path, &settings).map_err(|e| format!("Not saved: {e}"))
}

fn save(appearance: &config::Appearance) -> Result<(), String> {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    if let Some(problem) = problem {
        return Err(format!("Not saved, because the settings file couldn't be read: {problem}"));
    }
    settings.appearance = appearance.clone();
    config::save_to(&path, &settings).map_err(|e| format!("Not saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_wallpaper_packages() {
        let dir = std::env::temp_dir().join(format!("brasa-settings-wp-{}", std::process::id()));
        let pkg = dir.join("Brasa-Halo");
        std::fs::create_dir_all(pkg.join("contents/images_dark")).unwrap();
        std::fs::write(pkg.join("metadata.json"), r#"{"KPlugin":{"Id":"Brasa-Halo","Name":"Halo"}}"#).unwrap();
        std::fs::write(pkg.join("contents/screenshot.png"), b"x").unwrap();
        let w = read_package(&pkg, "Brasa-Halo".into());
        assert_eq!(w.name, "Halo");
        // No light preview: the dark one stands in.
        assert_eq!(w.preview(Mode::Light), Some(&pkg.join("contents/screenshot.png")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unset_background_is_the_session_default() {
        let page = Page { dock_autohide: false, settings: config::Appearance::default(), wallpapers: Vec::new(), own_picture: None, problem: None };
        assert!(matches!(page.background(), Background_::Installed(_)));
        let mut page = page;
        page.settings.wallpaper = Some("/home/me/hills.jpg".into());
        assert_eq!(page.background(), Background_::Picture(PathBuf::from("/home/me/hills.jpg")));
    }
}
