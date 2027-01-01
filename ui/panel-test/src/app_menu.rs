//! The app menu: every installed app in a grid over the whole screen, with a
//! search field on top, opened from the button at the start of the dock.
//!
//! A full-screen layer-shell surface of regular glass (the compositor blurs
//! what is behind it), with the keyboard while it is open. Typing filters the
//! grid by name, generic name, description and keywords; Enter opens the
//! first app shown. An app opens with a click, and the menu closes; Escape or
//! a click outside the grid closes it too. Right-click an app to add it to
//! the dock or take it off (the settings file's `[dock] pinned`, which the
//! dock watches).
//!
//! The session keeps it running in the background (`kindling-panel-test
//! apps-daemon`, one of the panel services), with the app list loaded and the
//! GPU set up, so it opens at once: `kindling-panel-test apps` (the Super key,
//! the dock's button) only asks it, over a socket, to open or close. Each open
//! is a new full-screen surface, on the screen in use. A tiny invisible
//! surface stays up in between, or the toolkit would tear down its GPU setup
//! whenever the menu closed. If the background menu isn't running, `apps`
//! runs the menu itself as a short-lived process, as before: opening it again
//! while it is open closes it.
//!
//! Motion: the glass fades in and the icons ripple in, each rising a little
//! a moment after the one before it (Kindling's motion tokens); closing is a
//! quick fade of everything.

use iced::widget::{button, column, container, mouse_area, pin, responsive, row, scrollable, stack, text, Space};
use iced::{border, Alignment, Background, Color, Element, Length, Task, Theme};
use iced_layershell::daemon;
use iced_layershell::reexport::{Anchor, IcedId, KeyboardInteractivity, Layer, NewLayerShellSettings, OutputOption};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::text as type_scale;
use kindling::motion::{duration, Curve, Spring};
use kindling::transform::{transform, Entrance};
use kindling::{components as k, radius, space, Look, Material, Mode, SizeMode};
use std::time::Duration;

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
    opened: Entrance,
    /// Fading out, then this app to open (if one was chosen).
    closing: Option<(Entrance, Option<usize>)>,
    /// The menu's surface while it is open.
    window: Option<IcedId>,
    /// The invisible surface that keeps the GPU set up between opens.
    keeper: Option<IcedId>,
    /// Kept running by the session; otherwise it quits once closed.
    kept: bool,
    /// The volume meter, while it shows (from `volume`, over the socket).
    meter: Option<Meter>,
}

/// The volume meter: a small glass card above the dock with the level, shown
/// for `METER_TIME` after the last change.
struct Meter {
    window: IcedId,
    level: f32,
    muted: bool,
    mic: bool,
    until: std::time::Instant,
}

const METER_TIME: Duration = Duration::from_millis(1500);
const METER_WIDTH: f32 = 280.0;
const METER_HEIGHT: f32 = 56.0;
/// Above the dock.
const METER_LIFT: f32 = 112.0;

/// The icons' ripple: each starts this long after the one before it (by its
/// row plus column), up to a limit, and rises this far.
const RIPPLE_STEP: Duration = Duration::from_millis(28);
const RIPPLE_MAX: Duration = Duration::from_millis(280);
const RIPPLE_RISE: f32 = 14.0;

fn ripple_delay(row: usize, column: usize) -> Duration {
    (RIPPLE_STEP * (row + column) as u32).min(RIPPLE_MAX)
}

#[to_layer_message(multi)]
#[derive(Debug, Clone)]
enum Message {
    /// Open the menu, or close it if it is open (from `apps`, over the socket).
    Toggle,
    /// Show the volume meter (from `volume`, over the socket).
    Volume { level: f32, muted: bool, mic: bool },
    MeterTick,
    /// A surface was closed (by the compositor, or once the menu faded out).
    Closed(IcedId),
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
    Frame,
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
    // A menu that has exited but not been collected yet is not open.
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    if stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with(['Z', 'X'])) {
        return None;
    }
    // The same program as this one, by the name the system gives it: the
    // wrapper's (".kindling-panel") when started by name, as the Super key
    // does, or "kindling-panel-" when started by path, as the bar does.
    let ours = |c: &str| c.trim().trim_start_matches('.').starts_with("kindling-pane");
    (ours(&comm) && pid != std::process::id().to_string()).then_some(pid)
}

pub fn run(settings: Settings, size_mode: SizeMode) -> Result<(), iced_layershell::Error> {
    // The session's menu, kept running: ask it to open or close.
    if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(socket_path()) {
        use std::io::Write;
        let _ = stream.write_all(b"toggle\n");
        return Ok(());
    }
    // Run it here instead. Open already: this press closes it.
    if let Some(pid) = open_menu() {
        let _ = std::process::Command::new("kill").arg(&pid).status();
        return Ok(());
    }
    let _ = std::fs::write(pid_file(), std::process::id().to_string());
    serve(settings, size_mode, false)
}

/// The menu kept running by the session (`kindling-panel-test apps-daemon`).
pub fn run_daemon(settings: Settings, size_mode: SizeMode) -> Result<(), iced_layershell::Error> {
    serve(settings, size_mode, true)
}

/// Where the session's menu listens for `apps` (and `volume`).
pub fn socket_path() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("brasa/app-menu.sock")
}

/// What a connection asks: "volume <level> <muted> <speaker|mic>" shows the
/// volume meter; anything else ("toggle") opens or closes the menu.
fn request(line: &str) -> Message {
    let mut words = line.split_whitespace();
    if words.next() == Some("volume") {
        let level = words.next().and_then(|w| w.parse::<f32>().ok());
        let muted = words.next() == Some("1");
        let mic = words.next() == Some("mic");
        if let Some(level) = level {
            return Message::Volume { level, muted, mic };
        }
    }
    Message::Toggle
}

/// Each connection to the socket: open or close the menu, or show the volume.
fn toggles() -> impl futures::Stream<Item = Message> {
    let (tx, rx) = futures::channel::mpsc::unbounded();
    let path = socket_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    // Left behind by one that stopped: nobody is listening on it.
    let _ = std::fs::remove_file(&path);
    match std::os::unix::net::UnixListener::bind(&path) {
        Ok(listener) => {
            std::thread::spawn(move || {
                for connection in listener.incoming() {
                    let Ok(connection) = connection else { continue };
                    use std::io::BufRead;
                    let _ = connection.set_read_timeout(Some(Duration::from_millis(200)));
                    let mut line = String::new();
                    let _ = std::io::BufReader::new(connection).read_line(&mut line);
                    if tx.unbounded_send(request(&line)).is_err() {
                        break;
                    }
                }
            });
        }
        Err(e) => eprintln!("kindling: app menu could not listen on {}: {e}", path.display()),
    }
    rx
}

/// The menu's surface: the whole screen in use, over everything, with the keyboard.
fn menu_surface() -> NewLayerShellSettings {
    NewLayerShellSettings {
        size: Some((0, 0)),
        layer: Layer::Overlay,
        anchor: Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right,
        exclusive_zone: Some(-1),
        margin: None,
        keyboard_interactivity: KeyboardInteractivity::Exclusive,
        output_option: OutputOption::None,
        events_transparent: false,
        namespace: Some("kindling-apps".to_string()),
    }
}

/// One transparent pixel under everything, taking no input. Its name doesn't
/// start with "kindling", so the compositor gives it no glass.
fn keeper_surface() -> NewLayerShellSettings {
    NewLayerShellSettings {
        size: Some((1, 1)),
        layer: Layer::Background,
        anchor: Anchor::Top | Anchor::Left,
        exclusive_zone: None,
        margin: None,
        keyboard_interactivity: KeyboardInteractivity::None,
        output_option: OutputOption::None,
        events_transparent: true,
        namespace: Some("brasa-apps-keeper".to_string()),
    }
}

/// The volume meter's surface: centred above the dock, taking no input.
fn meter_surface(scale: f32) -> NewLayerShellSettings {
    NewLayerShellSettings {
        size: Some(((METER_WIDTH * scale) as u32, (METER_HEIGHT * scale) as u32)),
        layer: Layer::Overlay,
        anchor: Anchor::Bottom,
        exclusive_zone: None,
        margin: Some((0, 0, (METER_LIFT * scale) as i32, 0)),
        keyboard_interactivity: KeyboardInteractivity::None,
        output_option: OutputOption::None,
        events_transparent: true,
        namespace: Some("kindling-osd".to_string()),
    }
}

/// Fresh state for an open, and the task that opens the surface.
fn open_window(menu: &mut Menu) -> Task<Message> {
    if let Some(look) = menu.look.changed() {
        menu.mode = look.mode;
    }
    menu.query.clear();
    menu.context = None;
    menu.closing = None;
    menu.focus_tries = 5;
    menu.pinned = apps::pinned_ids();
    menu.opened = Entrance::start(duration::BASE, Curve::Spring(Spring::SNAPPY));
    let (id, task) = Message::layershell_open(menu_surface());
    menu.window = Some(id);
    task
}

fn serve(settings: Settings, size_mode: SizeMode, kept: bool) -> Result<(), iced_layershell::Error> {
    let scale = size_mode.scale();
    let settings = Settings {
        layer_settings: LayerShellSettings { start_mode: StartMode::Background, ..LayerShellSettings::default() },
        ..settings
    };

    daemon(
        move || {
            let look = kindling::appearance::Follow::new();
            let mut menu = Menu {
                mode: look.current().mode,
                look,
                size_mode,
                apps: apps::all_apps(),
                query: String::new(),
                focus_tries: 0,
                pinned: apps::pinned_ids(),
                context: None,
                pointer: iced::Point::ORIGIN,
                opened: Entrance::start(duration::BASE, Curve::Spring(Spring::SNAPPY)),
                closing: None,
                window: None,
                keeper: None,
                kept,
                meter: None,
            };
            let task = if kept {
                let (id, task) = Message::layershell_open(keeper_surface());
                menu.keeper = Some(id);
                task
            } else {
                open_window(&mut menu)
            };
            (menu, task)
        },
        || "kindling-apps".to_string(),
        update,
        view,
    )
    .style(|menu: &Menu, _theme: &Theme| iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: menu.mode.palette().text.primary,
    })
    .scale_factor(move |_, _| scale)
    .subscription(|menu: &Menu| {
        use iced::keyboard::{key::Named, Event, Key};
        let escape = iced::event::listen_raw(|event, _status, _window| match event {
            iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Outside),
            _ => None,
        });
        let closed = iced::event::listen_with(|event, _status, window| match event {
            iced::Event::Window(iced::window::Event::Closed) => Some(Message::Closed(window)),
            _ => None,
        });
        let mut subs = vec![escape, closed];
        if menu.kept {
            subs.push(iced::Subscription::run(toggles));
        }
        if menu.window.is_some() || menu.meter.is_some() {
            subs.push(iced::time::every(std::time::Duration::from_secs(1)).map(|_| Message::Look));
        }
        if menu.meter.is_some() {
            subs.push(iced::time::every(Duration::from_millis(100)).map(|_| Message::MeterTick));
        }
        // Frames while the ripple or the fade-out runs.
        if menu.window.is_some() && (menu.opened.running(RIPPLE_MAX) || menu.closing.is_some()) {
            subs.push(iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame));
        }
        if menu.window.is_some() && menu.focus_tries > 0 {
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

/// Start fading out; `then` is the app to open once gone.
fn leave(menu: &mut Menu, then: Option<usize>) {
    if menu.closing.is_none() {
        // Start the app straight away, so it isn't waiting on the fade.
        if let Some(app) = then.and_then(|i| menu.apps.get(i)) {
            if let Some((cmd, args)) = app.app.exec.split_first() {
                if let Err(e) = apps::start(cmd, args) {
                    eprintln!("kindling: could not start {cmd}: {e}");
                }
            }
        }
        menu.context = None;
        menu.closing = Some((Entrance::start(kindling::motion::exit(duration::FAST), Curve::In), then));
    }
}

/// How much of everything shows: 1 while open, falling to 0 while closing.
fn shown_amount(menu: &Menu) -> f32 {
    menu.closing.map_or(1.0, |(e, _)| 1.0 - e.progress())
}

#[allow(dead_code)]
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
        Message::Open(i) => leave(menu, Some(i)),
        Message::OpenFirst => {
            if let Some(&i) = menu.shown().first() {
                leave(menu, Some(i));
            }
        }
        Message::Close => leave(menu, None),
        Message::Frame => {
            if menu.closing.is_some_and(|(e, _)| !e.running(Duration::ZERO)) {
                if !menu.kept {
                    close();
                }
                // Faded out: take the surface away, and read the apps again
                // for next time (installed or removed meanwhile).
                menu.closing = None;
                menu.apps = apps::all_apps();
                if let Some(id) = menu.window.take() {
                    return Task::done(Message::RemoveWindow(id));
                }
            }
        }
        Message::Toggle => {
            if menu.window.is_none() {
                return open_window(menu);
            }
            leave(menu, None);
        }
        Message::Volume { level, muted, mic } => {
            let until = std::time::Instant::now() + METER_TIME;
            if let Some(m) = &mut menu.meter {
                *m = Meter { window: m.window, level, muted, mic, until };
            } else {
                if let Some(look) = menu.look.changed() {
                    menu.mode = look.mode;
                }
                let (window, task) = Message::layershell_open(meter_surface(menu.size_mode.scale()));
                menu.meter = Some(Meter { window, level, muted, mic, until });
                return task;
            }
        }
        Message::MeterTick => {
            if let Some(m) = menu.meter.as_ref().filter(|m| m.until <= std::time::Instant::now()) {
                let id = m.window;
                menu.meter = None;
                return Task::done(Message::RemoveWindow(id));
            }
        }
        Message::Closed(id) => {
            if menu.keeper == Some(id) {
                // Its screen went away: start again (the session restarts it).
                std::process::exit(0);
            }
            if menu.meter.as_ref().is_some_and(|m| m.window == id) {
                menu.meter = None;
            }
            if menu.window == Some(id) {
                menu.window = None;
                menu.closing = None;
                if !menu.kept {
                    close();
                }
            }
        }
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
                leave(menu, None);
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

fn tile<'a>(mode: Mode, index: usize, app: &'a Listed, shown: f32) -> Element<'a, Message> {
    let p = mode.palette();
    let shown = shown.clamp(0.0, 1.0);
    let mut label = p.text.primary;
    label.a *= shown;
    let content = column![
        app.app.icon.view_faded(mode, ICON, kindling::Icon::Apps, shown),
        text(app.name.as_str())
            .color(label)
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
            button::Style { background, text_color: label, border: border::rounded(radius::LG), ..button::Style::default() }
        });
    mouse_area(tile).on_right_press(Message::Context(index)).into()
}

/// The volume meter: the speaker (or microphone), a bar, and the level.
fn meter_view(mode: Mode, m: &Meter) -> Element<'_, Message> {
    use kindling::icons::{icon, Icon, Weight};
    let p = mode.palette();
    let level = if m.muted { 0.0 } else { m.level.clamp(0.0, 1.0) };
    let symbol = if m.mic {
        Icon::Microphone
    } else if m.muted || level < 0.01 {
        Icon::SpeakerMuted
    } else if level < 0.34 {
        Icon::SpeakerNone
    } else if level < 0.67 {
        Icon::SpeakerLow
    } else {
        Icon::SpeakerHigh
    };
    let symbol_color = if m.muted { p.text.secondary } else { p.text.primary };
    let filled = level.max(0.0);
    let track = container(
        row![
            container(Space::new()).width(Length::FillPortion((filled * 1000.0).round() as u16)).height(Length::Fill).style(move |_| container::Style {
                background: Some(Background::Color(p.accent.brand)),
                border: border::rounded(radius::PILL),
                ..container::Style::default()
            }),
            Space::new().width(Length::FillPortion(((1.0 - filled) * 1000.0).round() as u16)),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(6.0)
    .style(move |_| container::Style { background: Some(Background::Color(p.control_hover)), border: border::rounded(radius::PILL), ..container::Style::default() });
    let words = if m.muted { "Muted".to_string() } else { format!("{}%", (m.level * 100.0).round() as i32) };
    let amount = kindling::styled(words, type_scale::LABEL).color(p.text.secondary).width(44.0).align_x(Alignment::End);
    container(
        row![icon(symbol, Weight::Regular, 20.0, symbol_color), track, amount]
            .spacing(space::MD)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .padding([0.0, space::LG])
    .center_y(Length::Fill)
    .style(kindling::glass_style(mode, Material::Regular, radius::XL))
    .into()
}

fn view(menu: &Menu, window: IcedId) -> Element<'_, Message> {
    if menu.keeper == Some(window) {
        return Space::new().into();
    }
    if let Some(m) = menu.meter.as_ref().filter(|m| m.window == window) {
        return meter_view(menu.mode, m);
    }
    let mode = menu.mode;
    let look = Look::new(mode, menu.size_mode);
    let shown = menu.shown();
    let amount = shown_amount(menu);
    let opened = menu.opened;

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
            let rows = shown.chunks(columns).enumerate().fold(column![].spacing(space::SM), |c, (row_n, chunk)| {
                c.push(chunk.iter().enumerate().fold(row![].spacing(space::SM), |r, (col_n, &i)| {
                    // Rippling in: a moment after its neighbour, rising into place.
                    let p = opened.progress_after(ripple_delay(row_n, col_n));
                    let rise = RIPPLE_RISE * (1.0 - p);
                    r.push(transform(tile(mode, i, &menu.apps[i], p.min(1.0) * amount)).offset(0.0, rise))
                }))
            });
            // Clicks between tiles count as inside, so only the space around
            // the grid closes the menu.
            let grid = mouse_area(container(rows).center_x(Length::Fill)).on_press(Message::Inside);
            scrollable(grid).height(Length::Fill).into()
        })
        .into()
    };

    let search = transform(search).offset(0.0, -8.0 * (1.0 - opened.progress()));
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
            .style(move |theme| {
                // The glass fades in quicker than the icons, and out with them.
                let mut style = kindling::glass_style(mode, Material::Regular, 0.0)(theme);
                let glass = (opened.started_ago().as_secs_f32() / duration::FAST.as_secs_f32()).min(1.0) * amount;
                if let Some(Background::Color(c)) = &mut style.background {
                    c.a *= glass;
                }
                style
            }),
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
