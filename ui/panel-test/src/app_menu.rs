//! The app menu: every installed app in a grid over the whole screen, with a
//! search field on top, opened from the button at the start of the dock.
//!
//! A full-screen layer-shell surface of regular glass (the compositor blurs
//! what is behind it), with the keyboard while it is open. Typing filters the
//! grid by name, generic name, description and keywords; Enter opens the
//! first app shown. An app opens with a click, and the menu closes; Escape or
//! a click outside the grid closes it too. Right-click an app to add it to
//! the dock or take it off (the settings file's `[dock] pinned`, which the
//! dock watches). It runs as its own short-lived process: opening it again
//! while it is open closes it.

use iced::widget::{button, column, container, mouse_area, pin, responsive, row, scrollable, stack, text, Space};
use iced::{border, Alignment, Background, Color, Element, Length, Task, Theme};
use iced_layershell::application;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::text as type_scale;
use kindling::{components as k, radius, space, Look, Material, Mode, SizeMode};

use crate::apps::{self, Listed};

const SEARCH_FIELD: &str = "app-menu-search";
/// An app's icon in the grid, and the width of its tile (desk px).
const ICON: f32 = 64.0;
const TILE: f32 = 120.0;

struct Menu {
    look: kindling::appearance::Follow,
    mode: Mode,
    size_mode: SizeMode,
    apps: Vec<Listed>,
    query: String,
    /// Times left to give the search field the keyboard: the surface takes a
    /// moment to appear, and focus asked for before that is lost.
    focus_tries: u8,
    /// The apps kept in the dock, by desktop-file id.
    pinned: Vec<String>,
    /// The app whose right-click menu is open, and where (the pointer).
    context: Option<(usize, iced::Point)>,
    pointer: iced::Point,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Query(String),
    Open(usize),
    OpenFirst,
    Close,
    Look,
    Focus,
    /// A click inside the grid's area, kept from reaching the close behind it.
    Inside,
    /// A click on the glass outside the grid: closes an app's menu, else this.
    Outside,
    Pointer(iced::Point),
    Context(usize),
    Pin(usize, bool),
}

/// Width of an app's right-click menu.
const CONTEXT_WIDTH: f32 = 200.0;

impl Menu {
    /// The apps the search shows, best matches first, as indexes into `apps`.
    fn shown(&self) -> Vec<usize> {
        let mut shown: Vec<usize> = (0..self.apps.len()).filter(|&i| self.apps[i].matches(&self.query)).collect();
        if !self.query.trim().is_empty() {
            shown.sort_by_key(|&i| self.apps[i].rank(&self.query));
        }
        shown
    }
}

/// Where the open menu's process id is kept.
fn pid_file() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("brasa-app-menu.pid")
}

/// The menu already open, by its process id, if it is still running.
fn open_menu() -> Option<String> {
    let pid = std::fs::read_to_string(pid_file()).ok()?.trim().to_string();
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    (comm.trim() == "kindling-panel-" && pid != std::process::id().to_string()).then_some(pid)
}

pub fn run(settings: Settings, size_mode: SizeMode) -> Result<(), iced_layershell::Error> {
    // Open already: this press closes it.
    if let Some(pid) = open_menu() {
        let _ = std::process::Command::new("kill").arg(&pid).status();
        return Ok(());
    }
    let _ = std::fs::write(pid_file(), std::process::id().to_string());

    let scale = size_mode.scale();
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
        ..settings
    };

    application(
        move || {
            let look = kindling::appearance::Follow::new();
            let menu = Menu { mode: look.current().mode, look, size_mode, apps: apps::all_apps(), query: String::new(), focus_tries: 5, pinned: apps::pinned_ids(), context: None, pointer: iced::Point::ORIGIN };
            (menu, focus_search())
        },
        || "kindling-apps".to_string(),
        update,
        view,
    )
    .style(|menu: &Menu, _theme: &Theme| iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: menu.mode.palette().text.primary,
    })
    .scale_factor(move |_| scale)
    .subscription(|menu: &Menu| {
        use iced::keyboard::{key::Named, Event, Key};
        let escape = iced::event::listen_raw(|event, _status, _window| match event {
            iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Outside),
            _ => None,
        });
        let look = iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Look);
        let mut subs = vec![escape, look];
        if menu.focus_tries > 0 {
            subs.push(iced::time::every(std::time::Duration::from_millis(100)).map(|_| Message::Focus));
        }
        iced::Subscription::batch(subs)
    })
    .settings(settings)
    .run()
}

fn focus_search() -> Task<Message> {
    iced::widget::operation::focus(iced::widget::Id::new(SEARCH_FIELD))
}

fn close() -> ! {
    let _ = std::fs::remove_file(pid_file());
    std::process::exit(0)
}

fn open(app: &Listed) -> ! {
    if let Some((cmd, args)) = app.app.exec.split_first() {
        if let Err(e) = apps::start(cmd, args) {
            eprintln!("kindling: could not start {cmd}: {e}");
        }
    }
    close()
}

fn update(menu: &mut Menu, message: Message) -> Task<Message> {
    match message {
        Message::Query(q) => menu.query = q,
        Message::Open(i) => {
            if let Some(app) = menu.apps.get(i) {
                open(app);
            }
        }
        Message::OpenFirst => {
            if let Some(&i) = menu.shown().first() {
                open(&menu.apps[i]);
            }
        }
        Message::Close => close(),
        Message::Look => {
            if let Some(look) = menu.look.changed() {
                menu.mode = look.mode;
            }
        }
        Message::Focus => {
            menu.focus_tries = menu.focus_tries.saturating_sub(1);
            return focus_search();
        }
        Message::Inside => menu.context = None,
        Message::Outside => {
            if menu.context.take().is_none() {
                close();
            }
        }
        Message::Pointer(at) => menu.pointer = at,
        Message::Context(i) => menu.context = Some((i, menu.pointer)),
        Message::Pin(i, keep) => {
            menu.context = None;
            if let Some(desktop) = menu.apps.get(i).and_then(|a| a.app.desktop.clone()) {
                apps::set_pinned(&desktop, keep);
                menu.pinned = apps::pinned_ids();
            }
        }
        _ => {}
    }
    Task::none()
}

fn tile<'a>(mode: Mode, index: usize, app: &'a Listed) -> Element<'a, Message> {
    let p = mode.palette();
    let content = column![
        app.app.icon(mode, ICON),
        text(app.name.as_str())
            .size(type_scale::FOOTNOTE.size)
            .line_height(text::LineHeight::Absolute(type_scale::FOOTNOTE.line_height.into()))
            .align_x(Alignment::Center)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
            .height(type_scale::FOOTNOTE.line_height * 2.0),
    ]
    .spacing(space::SM)
    .align_x(Alignment::Center);
    let tile = button(content)
        .width(TILE)
        .padding([space::MD, space::SM])
        .on_press(Message::Open(index))
        .style(move |_theme, status| {
            let background = match status {
                button::Status::Hovered => Some(Background::Color(p.control_hover)),
                button::Status::Pressed => Some(Background::Color(p.control_pressed)),
                _ => None,
            };
            button::Style { background, text_color: p.text.primary, border: border::rounded(radius::LG), ..button::Style::default() }
        });
    mouse_area(tile).on_right_press(Message::Context(index)).into()
}

fn view(menu: &Menu) -> Element<'_, Message> {
    let mode = menu.mode;
    let look = Look::new(mode, menu.size_mode);
    let shown = menu.shown();

    let search = container(
        k::field(look, "Search apps", &menu.query, Message::Query)
            .on_submit(Message::OpenFirst)
            .id(iced::widget::Id::new(SEARCH_FIELD)),
    )
    .max_width(360.0);

    let grid: Element<'_, Message> = if shown.is_empty() {
        container(kindling::styled("No apps match", type_scale::BODY).color(mode.palette().text.secondary))
            .center_x(Length::Fill)
            .padding(space::XXL)
            .into()
    } else {
        responsive(move |size| {
            let columns = ((size.width / (TILE + space::SM)).floor() as usize).clamp(1, 8);
            let rows = shown.chunks(columns).fold(column![].spacing(space::SM), |c, chunk| {
                c.push(chunk.iter().fold(row![].spacing(space::SM), |r, &i| r.push(tile(mode, i, &menu.apps[i]))))
            });
            // Clicks between tiles count as inside, so only the space around
            // the grid closes the menu.
            let grid = mouse_area(container(rows).center_x(Length::Fill)).on_press(Message::Inside);
            scrollable(grid).height(Length::Fill).into()
        })
        .into()
    };

    let content = column![search, Space::new().height(space::XL), grid]
        .align_x(Alignment::Center)
        .max_width(8.0 * (TILE + space::SM))
        .height(Length::Fill);

    // The glass fills the screen; clicks outside the grid close the menu.
    let glass = mouse_area(
        container(content)
            .center_x(Length::Fill)
            .height(Length::Fill)
            .padding([space::XXXL * 2.0, space::XXL])
            .style(kindling::glass_style(mode, Material::Regular, 0.0)),
    )
    .on_press(Message::Outside)
    .on_move(Message::Pointer);

    let Some((i, at)) = menu.context else { return glass.into() };
    let Some(app) = menu.apps.get(i) else { return glass.into() };
    let kept = app.app.desktop.as_ref().is_some_and(|d| menu.pinned.contains(d));
    let can_keep = app.app.desktop.is_some();
    // At the pointer, kept on screen.
    let context = responsive(move |size| {
        let mut entries: Vec<Element<'_, Message>> = vec![k::menu_item(look, "Open", None, false, false, Message::Open(i)).into()];
        if can_keep {
            entries.push(if kept {
                k::menu_item(look, "Remove from dock", None, false, false, Message::Pin(i, false)).into()
            } else {
                k::menu_item(look, "Add to dock", None, false, false, Message::Pin(i, true)).into()
            });
        }
        let x = at.x.min(size.width - CONTEXT_WIDTH - space::SM).max(0.0);
        let y = at.y.min(size.height - 120.0).max(0.0);
        // Solid: the compositor blurs only once, under the whole app menu.
        let p = look.theme.palette();
        let solid = k::menu(look, entries).width(CONTEXT_WIDTH).style(move |_| iced::widget::container::Style {
            background: Some(Background::Color(p.surface[3])),
            border: border::rounded(radius::LG),
            shadow: iced::Shadow { color: p.shadow, offset: iced::Vector::new(0.0, 4.0), blur_radius: 16.0 },
            ..iced::widget::container::Style::default()
        });
        pin(solid).x(x).y(y).into()
    });
    stack![glass, context].into()
}
