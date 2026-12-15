//! brasa-viewer: Brasa's image viewer ("Image Viewer"), in Kindling's look.
//!
//! `brasa-viewer [picture]` shows a picture fitted to the window (small ones
//! at actual size), or a file chooser when started without one. Then:
//!
//! - zoom with the wheel (around the pointer), the toolbar or + and -;
//!   0 fits the window, 1 shows actual size, and double-clicking switches
//!   between the two
//! - drag to move around a picture larger than the window
//! - the other pictures in the same folder with the arrows on either side,
//!   or Left and Right
//! - rotate left or right (the view only; the file is not changed)
//! - full screen with the toolbar button, F11 or F (Escape leaves)
//!
//! Pictures are decoded off the window's thread by the image crate (JPEG,
//! PNG, WebP, GIF's first frame, BMP, TIFF and more), turned the way the
//! camera says they were held.

mod folder;
mod picture;

use std::path::PathBuf;
use std::sync::Arc;

use iced::keyboard::{self, key::Named, Key};
use iced::widget::{canvas, column, container, row, stack, Space};
use iced::{window, Alignment, Background, Element, Font, Length, Size, Subscription, Task, Theme, Vector};
use kindling::components::{self as k, ButtonKind};
use kindling::metrics::text as type_scale;
use kindling::metrics::UI_FAMILY;
use kindling::{icon, icons::Weight, space, styled, Icon, Look, Mode, SizeMode};

use picture::{fit_scale, Input, View, STEP};

fn main() -> iced::Result {
    let first = std::env::args().nth(1).map(|a| PathBuf::from(a.strip_prefix("file://").unwrap_or(&a)));
    let size = match std::env::var("KINDLING_SIZE").as_deref() {
        Ok("handheld") => SizeMode::Handheld,
        Ok("couch") => SizeMode::Couch,
        _ => SizeMode::Desk,
    };
    let mut app = iced::application(
        move || {
            let follow = kindling::appearance::Follow::new();
            let viewer = Viewer {
                look: Look::new(follow.current().mode, size),
                follow,
                files: Vec::new(),
                index: 0,
                shown: Shown::Empty,
                zoom: Zoom::Fit,
                offset: Vector::ZERO,
                area: Size::new(1.0, 1.0),
                full_screen: false,
            };
            let start = match first.clone() {
                Some(path) => Task::done(Message::Open(path)),
                None => Task::done(Message::Choose),
            };
            (viewer, start)
        },
        update,
        view,
    )
    .title(title)
    .subscription(subscription)
    .theme(|v: &Viewer| if v.look.theme == Mode::Light { Theme::Light } else { Theme::Dark })
    .window(window::Settings {
        size: Size::new(1000.0, 700.0),
        min_size: Some(Size::new(420.0, 320.0)),
        platform_specific: window::settings::PlatformSpecific { application_id: "brasa-viewer".into(), ..Default::default() },
        ..Default::default()
    })
    .scale_factor(move |_: &Viewer| size.scale())
    .default_font(Font::with_name(UI_FAMILY));
    for var in ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"] {
        if let Ok(path) = std::env::var(var) {
            match std::fs::read(&path) {
                Ok(bytes) => app = app.font(bytes),
                Err(e) => eprintln!("brasa-viewer: could not read font {path}: {e}"),
            }
        }
    }
    app.run()
}

/// A decoded picture.
#[derive(Clone, Debug)]
struct Loaded {
    path: PathBuf,
    pixels: Arc<image::RgbaImage>,
    handle: iced::widget::image::Handle,
}

impl Loaded {
    fn new(path: PathBuf, pixels: image::RgbaImage) -> Loaded {
        let handle = iced::widget::image::Handle::from_rgba(pixels.width(), pixels.height(), pixels.as_raw().clone());
        Loaded { path, pixels: Arc::new(pixels), handle }
    }

    fn size(&self) -> Size {
        Size::new(self.pixels.width() as f32, self.pixels.height() as f32)
    }
}

#[derive(Debug)]
enum Shown {
    /// Nothing opened yet (or the chooser was cancelled).
    Empty,
    Loading(PathBuf),
    Picture(Loaded),
    Failed(PathBuf, String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    /// Fitted to the window, following its size.
    Fit,
    Scale(f32),
}

struct Viewer {
    look: Look,
    follow: kindling::appearance::Follow,
    /// The pictures in the shown one's folder, in name order.
    files: Vec<PathBuf>,
    index: usize,
    shown: Shown,
    zoom: Zoom,
    offset: Vector,
    /// The picture area's size.
    area: Size,
    full_screen: bool,
}

#[derive(Clone, Debug)]
enum Message {
    Choose,
    Chosen(Option<PathBuf>),
    Open(PathBuf),
    Loaded(PathBuf, Result<Loaded, String>),
    Step(isize),
    ZoomIn,
    ZoomOut,
    Fit,
    ActualSize,
    /// The percentage button: fit if zoomed, actual size if fitted.
    ToggleZoom,
    Rotate(bool),
    Rotated(Loaded),
    FullScreen(bool),
    Canvas(Input),
    Key(Key),
    Tick,
}

impl From<Input> for Message {
    fn from(input: Input) -> Message {
        Message::Canvas(input)
    }
}

impl Viewer {
    fn picture(&self) -> Option<&Loaded> {
        match &self.shown {
            Shown::Picture(p) => Some(p),
            _ => None,
        }
    }

    fn scale(&self) -> f32 {
        match (self.zoom, self.picture()) {
            (Zoom::Scale(s), _) => s,
            (Zoom::Fit, Some(p)) => fit_scale(p.size(), self.area),
            (Zoom::Fit, None) => 1.0,
        }
    }

    fn current_view(&self) -> Option<View> {
        let p = self.picture()?;
        Some(View { picture: p.size(), area: self.area, scale: self.scale(), offset: self.offset })
    }

    /// Zoom to `scale` around `anchor` (relative to the view's centre).
    fn zoom_to(&mut self, scale: f32, anchor: Vector) {
        if let Some(v) = self.current_view() {
            let next = v.zoom_to(scale, anchor);
            self.zoom = Zoom::Scale(next.scale);
            self.offset = next.offset;
        }
    }

    fn fit(&mut self) {
        self.zoom = Zoom::Fit;
        self.offset = Vector::ZERO;
    }
}

fn title(v: &Viewer) -> String {
    let name = match &v.shown {
        Shown::Picture(p) => Some(&p.path),
        Shown::Loading(p) | Shown::Failed(p, _) => Some(p),
        Shown::Empty => None,
    };
    match name.and_then(|p| p.file_name()) {
        Some(n) => format!("{} – Image Viewer", n.to_string_lossy()),
        None => "Image Viewer".into(),
    }
}

/// Decode a picture, turned the way the camera recorded, off the window's thread.
async fn load(path: PathBuf) -> Result<Loaded, String> {
    let p = path.clone();
    tokio::task::spawn_blocking(move || {
        use image::ImageDecoder;
        let reader = image::ImageReader::open(&p).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
        let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
        let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
        let mut picture = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        picture.apply_orientation(orientation);
        Ok(Loaded::new(p, picture.into_rgba8()))
    })
    .await
    .map_err(|e| e.to_string())?
}

async fn choose() -> Option<PathBuf> {
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};
    let mut filter = FileFilter::new("Pictures");
    for mime in folder::MIME_TYPES {
        filter = filter.mimetype(mime);
    }
    let request = SelectedFiles::open_file().title("Open a picture").accept_label("Open").modal(true).multiple(false).filter(filter).send().await.ok()?;
    request.response().ok()?.uris().first().and_then(|u| u.to_file_path().ok())
}

fn set_full_screen(on: bool) -> Task<Message> {
    let mode = if on { window::Mode::Fullscreen } else { window::Mode::Windowed };
    window::latest().and_then(move |id| window::set_mode(id, mode))
}

fn update(v: &mut Viewer, message: Message) -> Task<Message> {
    match message {
        Message::Choose => return Task::perform(choose(), Message::Chosen),
        Message::Chosen(Some(path)) => return Task::done(Message::Open(path)),
        Message::Chosen(None) => {}
        Message::Open(path) => {
            v.files = folder::pictures_beside(&path);
            v.index = v.files.iter().position(|f| f == &path).unwrap_or(0);
            if v.files.is_empty() {
                v.files.push(path.clone());
            }
            v.shown = Shown::Loading(path.clone());
            v.fit();
            return Task::perform(load(path.clone()), move |r| Message::Loaded(path.clone(), r));
        }
        Message::Loaded(path, result) => {
            // Only the picture asked for last (stepping quickly skips some).
            if matches!(&v.shown, Shown::Loading(p) if *p == path) {
                v.shown = match result {
                    Ok(picture) => Shown::Picture(picture),
                    Err(e) => Shown::Failed(path, e),
                };
            }
        }
        Message::Step(by) => {
            if v.files.len() > 1 {
                let n = v.files.len() as isize;
                v.index = (v.index as isize + by).rem_euclid(n) as usize;
                let path = v.files[v.index].clone();
                v.shown = Shown::Loading(path.clone());
                v.fit();
                return Task::perform(load(path.clone()), move |r| Message::Loaded(path.clone(), r));
            }
        }
        Message::ZoomIn => v.zoom_to(v.scale() * STEP, Vector::ZERO),
        Message::ZoomOut => v.zoom_to(v.scale() / STEP, Vector::ZERO),
        Message::Fit => v.fit(),
        Message::ActualSize => v.zoom_to(1.0, Vector::ZERO),
        Message::ToggleZoom => {
            if v.zoom == Zoom::Fit {
                v.zoom_to(1.0, Vector::ZERO);
            } else {
                v.fit();
            }
        }
        Message::Rotate(clockwise) => {
            if let Some(p) = v.picture().cloned() {
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            let turned = if clockwise { image::imageops::rotate90(&*p.pixels) } else { image::imageops::rotate270(&*p.pixels) };
                            Loaded::new(p.path, turned)
                        })
                        .await
                        .ok()
                    },
                    |r| match r {
                        Some(l) => Message::Rotated(l),
                        None => Message::Tick,
                    },
                );
            }
        }
        Message::Rotated(turned) => {
            if v.picture().is_some_and(|p| p.path == turned.path) {
                v.shown = Shown::Picture(turned);
                v.fit();
            }
        }
        Message::FullScreen(on) => {
            v.full_screen = on;
            return set_full_screen(on);
        }
        Message::Canvas(input) => match input {
            Input::Area(area) => {
                v.area = area;
                if let Some(view) = v.current_view() {
                    v.offset = view.clamped().offset;
                }
            }
            Input::ZoomAt(factor, at) => v.zoom_to(v.scale() * factor, at),
            Input::Pan(delta) => {
                if let Some(view) = v.current_view() {
                    v.offset = view.pan(delta).offset;
                }
            }
            Input::Toggle(at) => {
                if v.zoom == Zoom::Fit && v.scale() < 1.0 {
                    v.zoom_to(1.0, at);
                } else {
                    v.fit();
                }
            }
        },
        Message::Key(key) => {
            let next = match key.as_ref() {
                Key::Named(Named::ArrowRight) => Some(Message::Step(1)),
                Key::Named(Named::ArrowLeft) => Some(Message::Step(-1)),
                Key::Named(Named::F11) => Some(Message::FullScreen(!v.full_screen)),
                Key::Named(Named::Escape) if v.full_screen => Some(Message::FullScreen(false)),
                Key::Character("+" | "=") => Some(Message::ZoomIn),
                Key::Character("-") => Some(Message::ZoomOut),
                Key::Character("0") => Some(Message::Fit),
                Key::Character("1") => Some(Message::ActualSize),
                Key::Character("f") => Some(Message::FullScreen(!v.full_screen)),
                Key::Character("r") => Some(Message::Rotate(true)),
                Key::Character("o") => Some(Message::Choose),
                _ => None,
            };
            if let Some(m) = next {
                return Task::done(m);
            }
        }
        Message::Tick => {
            if let Some(now) = v.follow.changed() {
                v.look = Look::new(now.mode, v.look.size);
            }
        }
    }
    Task::none()
}

fn subscription(_: &Viewer) -> Subscription<Message> {
    let keys = keyboard::listen().filter_map(|event| match event {
        keyboard::Event::KeyPressed { key, modifiers, .. } if !modifiers.control() && !modifiers.alt() && !modifiers.logo() => Some(Message::Key(key)),
        _ => None,
    });
    // Follow the look chosen in Settings.
    let look = iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Tick);
    Subscription::batch([keys, look])
}

fn view(v: &Viewer) -> Element<'_, Message> {
    let look = v.look;
    let p = look.theme.palette();
    let background = p.surface[0];

    let body: Element<'_, Message> = match &v.shown {
        Shown::Picture(picture) => {
            let program = picture::Picture {
                handle: picture.handle.clone(),
                view: View { picture: picture.size(), area: v.area, scale: v.scale(), offset: v.offset },
                background,
            };
            canvas(program).width(Length::Fill).height(Length::Fill).into()
        }
        Shown::Loading(_) => centred(styled("Opening…", type_scale::BODY).color(p.text.secondary).into()),
        Shown::Failed(path, why) => centred(
            column![
                styled("This picture can't be shown", type_scale::HEADLINE).color(p.text.primary),
                styled(
                    match path.file_name() {
                        Some(name) => format!("{}: {why}", name.to_string_lossy()),
                        None => why.clone(),
                    },
                    type_scale::FOOTNOTE
                )
                .color(p.text.secondary),
            ]
            .spacing(space::SM)
            .align_x(Alignment::Center)
            .into(),
        ),
        Shown::Empty => centred(
            column![
                icon(Icon::Pictures, Weight::Regular, 48.0, p.text.muted),
                styled("No picture open", type_scale::HEADLINE).color(p.text.primary),
                k::button(look, ButtonKind::Primary, "Open a picture…", Message::Choose),
            ]
            .spacing(space::MD)
            .align_x(Alignment::Center)
            .into(),
        ),
    };

    // The previous and next arrows, on either side of the picture.
    let mut layers = stack![container(body).width(Length::Fill).height(Length::Fill).style(move |_| container::Style { background: Some(Background::Color(background)), ..Default::default() })];
    if v.files.len() > 1 {
        // Solid round buttons, so they show over any picture (a control
        // tint would vanish into it).
        let arrow = move |glyph, by| {
            iced::widget::button(container(icon(glyph, Weight::Regular, kindling::icons::size::MD, p.text.primary)).center(Length::Fill))
                .width(44)
                .height(44)
                .padding(0)
                .on_press(Message::Step(by))
                .style(move |_, status| {
                    let fill = match status {
                        iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed => p.surface[3],
                        _ => iced::Color { a: 0.88, ..p.surface[2] },
                    };
                    iced::widget::button::Style {
                        background: Some(Background::Color(fill)),
                        border: iced::border::rounded(22),
                        shadow: iced::Shadow { color: p.shadow, offset: Vector::new(0.0, 2.0), blur_radius: 8.0 },
                        ..Default::default()
                    }
                })
        };
        layers = layers.push(
            container(row![arrow(Icon::ChevronLeft, -1), Space::new().width(Length::Fill), arrow(Icon::ChevronRight, 1)])
                .center_y(Length::Fill)
                .width(Length::Fill)
                .padding(space::LG),
        );
    }

    if v.full_screen {
        return layers.into();
    }
    column![toolbar(v), layers].into()
}

fn centred(content: Element<'_, Message>) -> Element<'_, Message> {
    container(content).center(Length::Fill).into()
}

fn toolbar(v: &Viewer) -> Element<'_, Message> {
    let look = v.look;
    let p = look.theme.palette();
    let ghost = |glyph, m| k::icon_button(look, ButtonKind::Ghost, glyph, m);
    let has_picture = v.picture().is_some();

    let mut place = row![ghost(Icon::Open, Message::Choose)].spacing(space::SM).align_y(Alignment::Center);
    if v.files.len() > 1 {
        place = place.push(styled(format!("{} of {}", v.index + 1, v.files.len()), type_scale::FOOTNOTE).color(p.text.secondary));
    }
    if let Some(picture) = v.picture() {
        place = place.push(styled(format!("{} × {}", picture.pixels.width(), picture.pixels.height()), type_scale::FOOTNOTE).color(p.text.secondary));
    }

    let mut tools = row![].spacing(space::XS).align_y(Alignment::Center);
    if has_picture {
        let percent = format!("{:.0}%", v.scale() * 100.0);
        tools = tools
            .push(ghost(Icon::ZoomOut, Message::ZoomOut))
            // The zoom, which switches between fitting and actual size.
            .push(
                iced::widget::button(container(styled(percent, type_scale::LABEL)).center(Length::Fill))
                    .width(72)
                    .height(look.control())
                    .padding(0)
                    .on_press(Message::ToggleZoom)
                    .style(k::button_style(look.theme, ButtonKind::Ghost)),
            )
            .push(ghost(Icon::ZoomIn, Message::ZoomIn))
            .push(Space::new().width(space::SM))
            .push(ghost(Icon::RotateLeft, Message::Rotate(false)))
            .push(ghost(Icon::RotateRight, Message::Rotate(true)));
    }
    tools = tools.push(ghost(Icon::FullScreen, Message::FullScreen(true)));

    container(row![place, Space::new().width(Length::Fill), tools].align_y(Alignment::Center))
        .padding([space::XS, space::MD])
        .width(Length::Fill)
        .style(move |_| container::Style { background: Some(Background::Color(p.surface[1])), ..Default::default() })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_name_the_picture() {
        let follow = kindling::appearance::Follow::new();
        let mut v = Viewer {
            look: Look::new(Mode::Dark, SizeMode::Desk),
            follow,
            files: vec![],
            index: 0,
            shown: Shown::Empty,
            zoom: Zoom::Fit,
            offset: Vector::ZERO,
            area: Size::new(800.0, 600.0),
            full_screen: false,
        };
        assert_eq!(title(&v), "Image Viewer");
        v.shown = Shown::Loading(PathBuf::from("/home/me/Pictures/hills.jpg"));
        assert_eq!(title(&v), "hills.jpg – Image Viewer");
    }

    #[test]
    fn zoom_buttons_step_and_fit_resets() {
        let follow = kindling::appearance::Follow::new();
        let pixels = image::RgbaImage::new(4000, 3000);
        let mut v = Viewer {
            look: Look::new(Mode::Dark, SizeMode::Desk),
            follow,
            files: vec![],
            index: 0,
            shown: Shown::Picture(Loaded::new(PathBuf::from("a.png"), pixels)),
            zoom: Zoom::Fit,
            offset: Vector::ZERO,
            area: Size::new(800.0, 600.0),
            full_screen: false,
        };
        assert_eq!(v.scale(), 0.2);
        let _ = update(&mut v, Message::ZoomIn);
        assert!((v.scale() - 0.25).abs() < 1e-6);
        let _ = update(&mut v, Message::ToggleZoom);
        assert_eq!(v.zoom, Zoom::Fit);
        let _ = update(&mut v, Message::ToggleZoom);
        assert_eq!(v.scale(), 1.0);
    }
}
