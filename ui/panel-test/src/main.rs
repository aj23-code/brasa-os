//! Throwaway test panel for Kindling: a glass status pill (top) and dock (bottom)
//! as layer-shell surfaces. It runs on any compositor with wlr-layer-shell,
//! including KDE Plasma, so iced can be tried before Brasa's compositor exists.
//!
//! Usage: kindling-panel-test bar | dock | pill | notifications | apps
//!        bar: the Blaze/Forge menu bar; pill: the Spark/couch status pill;
//!        notifications: the notification server and its popups;
//!        apps: the app menu (opened from the dock's first button)
//! Env:   KINDLING_FONT   path to a .ttf/.otf to use as the UI font (optional)
//!        KINDLING_FONT_FAMILY  its family name (default "Inter")
//!        KINDLING_DOCK_MARGIN  gap under the dock in px (default 12)
//!        KINDLING_MODE  "dark" (default) or "light", unless Settings chose one
//!                       ([appearance] in ~/.config/brasa/settings.toml, followed live)
//!        KINDLING_SIZE  "desk" (default), "handheld" or "couch"
//!        KINDLING_DISPLAY_FONT  path to Space Grotesk, for titles (optional)
//!        KINDLING_BAR_DEMO  seconds per menu: the bar opens each of its menus in
//!                           turn and shows every status icon, for screenshots.
//!                           Also read from the kernel command line as
//!                           kindling.demo=N, so the test VM can turn it on.

use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use iced::widget::{row, Space};
use iced::{Alignment, Color, Element, Font, Length, Task, Theme};
use iced_layershell::application;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::{text as type_scale, UI_FAMILY};
use kindling::icons::{self, Weight};
use kindling::{icon, space, Icon, Look, Mode, SizeMode};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Bar,
    Pill,
    Dock,
    Notifications,
}

/// Which dropdown hangs off the menu bar.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dropdown {
    System,
    Bluetooth,
    Wired,
    Network,
    Sound,
    Battery,
    Notifications,
    Clock,
    About,
    /// A tray icon's menu (`Panel::tray_menu` says whose), and the drawer.
    Tray,
    TrayDrawer,
}

/// Height of the bar surface while a dropdown is open: room for the tallest
/// menu (clicks on the clear part below a menu close it).
const BAR_OPEN_HEIGHT: f32 = 600.0;
/// The Wi-Fi password field, for focusing it.
const PASSWORD_FIELD: &str = "wifi-password";
const PIN_FIELD: &str = "bluetooth-pin";
/// Notifications listed in the menu.
const NOTES_SHOWN: usize = 3;

mod app_menu;
mod clipboard;
mod share_picker;
mod volume;
mod apps;
mod hardware;
mod popups;
mod strip;
mod toplevels;
mod tray;

use apps::App;
use services::{bluetooth, network, system};

/// The Wi-Fi password prompt in the Wi-Fi menu.
struct Prompt {
    device: String,
    network: network::Network,
    password: String,
    /// Joining now (the field waits).
    busy: bool,
    /// What went wrong last time, if anything.
    note: Option<&'static str>,
}

struct Panel {
    part: Part,
    mode: Mode,
    /// Follows the look chosen in Settings (dark or light, accent colour).
    look: kindling::appearance::Follow,
    size_mode: SizeMode,
    now: DateTime<Local>,
    /// The pinned apps; `apps` adds the unpinned ones that have windows.
    pinned: Vec<App>,
    /// Settings > Appearance: the dock stays hidden until the pointer
    /// reaches the bottom of the screen.
    dock_autohide: bool,
    /// When to look the dock's icons up again (after a look change).
    icons_due: Option<std::time::Instant>,
    /// The app-menu button's icon, at the start of the dock.
    menu_icon: apps::AppIcon,
    /// The settings file, for the dock's apps when the app menu changes them.
    dock_watch: config::Watch,
    /// The dock item whose right-click menu is open.
    context: Option<usize>,
    /// Open windows, from the window list (titles shortened for menus).
    windows: Vec<toplevels::Toplevel>,
    /// A press on a dock item: a click, or a drag once the pointer moves.
    drag: Option<Drag>,
    /// The pointer across the dock's row of icons (desk px).
    pointer_x: f32,
    /// Motion: each dock icon's size (growing on hover) and sideways offset
    /// (sliding to a new place, or following the pointer while dragged), the
    /// app-menu button's size, and when the open menu (bar or dock) appeared.
    dock_sizes: Vec<kindling::motion::SpringState>,
    dock_offsets: Vec<kindling::motion::SpringState>,
    menu_size: kindling::motion::SpringState,
    menu_entrance: Option<kindling::transform::Entrance>,
    /// Apps started from the dock that have no window yet (by key), and
    /// since when: their icons bounce until one shows, or for at most
    /// LAUNCH_LIMIT.
    launching: Vec<(String, Instant)>,
    last_frame: Instant,
    apps: Vec<App>,
    /// How many windows each dock app has open (0 or 1 without the window list).
    running: Vec<usize>,
    /// The compositor's window list, when it has one (Brasa's does).
    toplevels: Option<std::sync::Arc<toplevels::Toplevels>>,
    /// The bar: the focused window's app name ("Desktop" when none), and
    /// names found so far by app id.
    app_name: String,
    app_names: std::collections::HashMap<String, String>,
    hovered: Option<usize>,
    /// The window previews over an app's icon, while open; the icon the
    /// pointer rests on (and since when), to open them; the pictures.
    strip: Option<strip::Strip>,
    strip_hover: Option<(usize, Instant)>,
    pictures: std::collections::HashMap<u64, strip::Picture>,
    /// The size last asked for while the previews were open.
    strip_size: Option<(u32, u32)>,
    /// The dock's gap under it (KINDLING_DOCK_MARGIN), and how far it has
    /// slid out of the way: 0 shown, 1 hidden below the screen's edge
    /// (while the focused window is maximised or full screen).
    dock_margin: i32,
    dock_hide: kindling::motion::SpringState,
    /// The bottom margin last asked of the compositor.
    dock_margin_set: i32,
    /// The pointer is over the dock; when it left.
    dock_pointer: bool,
    dock_left: Option<Instant>,
    dropdown: Option<Dropdown>,
    quiet: bool,
    hw: hardware::Hardware,
    /// Live system state (brasa-services), for the bar's status menus.
    net: services::network::State,
    bt: services::bluetooth::State,
    sound: services::sound::State,
    power: services::power::State,
    media: services::media::State,
    notes: services::notifications::State,
    /// Icons for `notes.items`, found once per update.
    note_icons: Vec<apps::AppIcon>,
    /// The slider position while dragging, ahead of PipeWire's answer.
    volume_drag: Option<f32>,
    /// The tray: apps' background icons, their pictures, the icons kept
    /// in the drawer (keys) and the open tray menu.
    tray: services::tray::State,
    tray_icons: Vec<apps::AppIcon>,
    tray_drawer: Vec<String>,
    tray_menu: Option<tray::Menu>,
    /// Notification popups, newest first, and the server behind them.
    popups: Vec<popups::Popup>,
    server: Option<services::notifications::Handle>,
    /// Wi-Fi: the password prompt while open, the network being joined
    /// (radio, network) and the last one that couldn't be joined.
    prompt: Option<Prompt>,
    joining: Option<(String, network::Network)>,
    join_failed: Option<String>,
    /// Bluetooth pairing: the agent, its open question (and the PIN or
    /// passkey being typed for it), the device being paired (path) and the
    /// last one that failed (name).
    agent: Option<bluetooth::Agent>,
    question: Option<bluetooth::Request>,
    pin: String,
    pairing: Option<String>,
    pair_failed: Option<String>,
    /// The power item waiting for "are you sure", and which ones logind allows
    /// (`None` until it answers).
    confirm: Option<system::Power>,
    allowed: Option<system::Allowed>,
    about: system::About,
    /// The clock menu's calendar: months from this one.
    month: i32,
    input_drag: Option<f32>,
    /// Menu demo: seconds per menu, and seconds counted so far.
    demo: Option<u32>,
    demo_clock: u32,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Tick,
    /// Check whether the look changed in Settings.
    Look,
    Launch(usize),
    /// The dock's app-menu button.
    AppMenu,
    /// Dock items: pressed, the press let go, the pointer over the row.
    Press(usize),
    Release,
    /// The button let go anywhere on the dock, maybe away from the icons.
    ReleasedAnywhere,
    Move(iced::Point),
    /// A dock item's right-click menu, and its choice: keep or remove.
    Context(usize),
    CloseContext,
    OpenFromMenu(usize),
    Pin(usize, bool),
    /// From an app's dock menu: another window, one of its desktop actions,
    /// one of its windows to the front, close all its windows.
    NewWindow(usize),
    RunAction(usize, usize),
    FocusWindow(u64),
    CloseWindows(usize),
    /// The window previews: their timer, the pointer over them, a window
    /// picked, a window's close button.
    StripTick,
    StripPointer(bool),
    PickWindow(u64),
    CloseWindow(u64),
    /// A frame of motion.
    Frame,
    /// The pointer came onto the dock (true) or left it.
    DockPointer(bool),
    /// The compositor closed the panel's surface.
    Closed,
    Hover(usize),
    Unhover(usize),
    Open(Dropdown),
    Close,
    /// Start the first of these programs that exists (a settings app).
    Run(&'static [&'static str]),
    Quiet(bool),
    Service(services::Update),
    /// An action finished (the next update shows its effect).
    Done,
    WifiEnabled(bool),
    /// Join (or leave, if connected) network `.1` seen by Wi-Fi radio `.0`.
    Network(usize, usize),
    Wired(usize),
    BluetoothPower(bool),
    BluetoothDevice(usize),
    Volume(f32),
    VolumeRelease,
    Mute(bool),
    Output(u32),
    Profile(String),
    Media(services::media::Command),
    /// From the notification server (popups part).
    Notes(services::notifications::Event),
    PopupOpen(u32),
    PopupAction(u32, String),
    PopupClose(u32),
    PopupHover(u32, bool),
    /// The bar's Notifications menu: open entry `.0`, dismiss one, clear all.
    NoteOpen(usize),
    NoteDismiss(u32),
    NotesClear,
    /// Wi-Fi: how joining went; the password prompt.
    Joined(Result<network::Join, String>),
    Password(String),
    PasswordJoin,
    PasswordCancel,
    /// Escape while the bar has the keyboard.
    Escape,
    /// Bluetooth: the pairing agent, answering it, pairing nearby device `.0`.
    Agent(bluetooth::AgentEvent),
    Answer(bool),
    /// Typing a PIN or passkey the device asks for; sending it.
    BtPin(String),
    PinEnter,
    Pair(usize),
    Paired(String, bool),
    /// The Brasa menu's power items: ask first (or sleep at once), then do it.
    Power(system::Power),
    PowerConfirmed,
    PowerCancel,
    /// Lock the session (logind tells brasa-lockd to start the lock screen).
    LockScreen,
    Allowed(system::Allowed),
    /// The clock menu's calendar: a month back (-1) or forward (+1).
    Month(i32),
    InputVolume(f32),
    InputVolumeRelease,
    /// The tray: new icons; a click on one (by key) and whether the app
    /// took it; its menu opened, read, an entry chosen, a submenu entered
    /// or left; an icon moved to the drawer (true) or back to the bar.
    Tray(services::tray::State),
    TrayClick(String),
    TrayClicked(String, bool),
    TrayOpenMenu(String),
    TrayMenuLoaded(String, Option<Vec<services::tray::MenuEntry>>),
    TrayPick(i32),
    TraySub(usize),
    TrayBack,
    TrayDrawer(String, bool),
}

/// Settings for each area, best first: Brasa Settings on its page (a command
/// line: program, then arguments), else KDE's on Plasma.
const NETWORK_SETTINGS: &[&str] = &["brasa-settings network", "systemsettings"];
const SOUND_SETTINGS: &[&str] = &["brasa-settings sound", "systemsettings"];
const BLUETOOTH_SETTINGS: &[&str] = &["brasa-settings bluetooth", "systemsettings"];
const NOTIFICATION_SETTINGS: &[&str] = &["brasa-settings notifications", "systemsettings"];
const SETTINGS: &[&str] = &["brasa-settings", "systemsettings"];

/// Start a command line from the lists above.
fn start_line(line: &str) -> std::io::Result<()> {
    let mut words = line.split_whitespace();
    let cmd = words.next().unwrap_or_default();
    apps::start(cmd, &words.collect::<Vec<_>>())
}

fn main() -> Result<(), iced_layershell::Error> {
    let size_mode = match std::env::var("KINDLING_SIZE").as_deref() {
        Ok("handheld") => SizeMode::Handheld,
        Ok("couch") => SizeMode::Couch,
        _ => SizeMode::Desk,
    };
    // The app menu is its own short-lived program (app_menu.rs).
    if std::env::args().nth(1).as_deref() == Some("apps") {
        return app_menu::run(base_settings(), size_mode);
    }
    // The same menu kept running by the session, so it opens at once.
    if std::env::args().nth(1).as_deref() == Some("apps-daemon") {
        return app_menu::run_daemon(base_settings(), size_mode);
    }
    // For checking window pictures: `preview-dump <app id part> <file.ppm>`
    // saves the dock's picture of the first such window and quits.
    if std::env::args().nth(1).as_deref() == Some("preview-dump") {
        let args: Vec<String> = std::env::args().skip(2).collect();
        let (Some(app), Some(out)) = (args.first(), args.get(1)) else {
            eprintln!("usage: kindling-panel-test preview-dump <app id part> <file.ppm>");
            std::process::exit(2);
        };
        std::process::exit(toplevels::dump_preview(app, out));
    }
    // Clipboard history (Super+V), also its own program (clipboard.rs).
    if std::env::args().nth(1).as_deref() == Some("clipboard") {
        return clipboard::run(base_settings(), size_mode);
    }
    // The volume keys, from the compositor (volume.rs): change it, show the meter.
    if std::env::args().nth(1).as_deref() == Some("volume") {
        volume::run(std::env::args().nth(2).as_deref().unwrap_or_default());
        return Ok(());
    }
    // Picking a window to share, for the screen-sharing portal (share_picker.rs).
    if std::env::args().nth(1).as_deref() == Some("share-picker") {
        return share_picker::run(base_settings(), size_mode);
    }
    let part = match std::env::args().nth(1).as_deref() {
        Some("bar") => Part::Bar,
        Some("pill") => Part::Pill,
        Some("dock") => Part::Dock,
        Some("notifications") => Part::Notifications,
        _ => {
            eprintln!("usage: kindling-panel-test bar | dock | pill | notifications | apps | apps-daemon");
            std::process::exit(2);
        }
    };

    let scale = size_mode.scale();
    // Surface sizes are in compositor px, so they grow with the size mode.
    let px = |v: f32| (v * scale).round() as u32;

    let dock_margin: i32 = std::env::var("KINDLING_DOCK_MARGIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);

    let dock_apps = apps::dock_apps();
    let dock_width = dock_width(dock_apps.len());

    let layer_settings = match part {
        Part::Bar => LayerShellSettings {
            anchor: Anchor::Top | Anchor::Left | Anchor::Right,
            layer: Layer::Top,
            size: Some((0, px(kindling::shell::MENU_BAR))),
            exclusive_zone: px(kindling::shell::MENU_BAR) as i32,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
        Part::Pill => LayerShellSettings {
            anchor: Anchor::Top,
            layer: Layer::Top,
            size: Some((px(420.0), px(44.0))),
            margin: (8, 0, 0, 0),
            exclusive_zone: px(52.0) as i32,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
        Part::Dock => LayerShellSettings {
            anchor: Anchor::Bottom,
            layer: Layer::Top,
            // The gap under the dock is part of its surface (clear), so the
            // pointer at the screen's edge is on the dock: shown, it doesn't
            // count as leaving (which made it hide and come back in a loop).
            size: Some((px(dock_width), px(DOCK_HEIGHT) + dock_margin.max(0) as u32)),
            margin: (0, 0, 0, 0),
            exclusive_zone: 0,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
        // Top right, under the bar (exclusive zone 0 keeps it clear of the
        // bar's). One pixel tall, below everything, until a notification
        // arrives (`resize_popups`).
        Part::Notifications => LayerShellSettings {
            anchor: Anchor::Top | Anchor::Right,
            layer: Layer::Background,
            size: Some((px(popups::surface_size(&[], Look::default()).0), 1)),
            exclusive_zone: 0,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
    };

    let settings = Settings { layer_settings, ..base_settings() };

    application(
        move || {
            let running = apps::running(&dock_apps).into_iter().map(usize::from).collect();
            let toplevels = if matches!(part, Part::Dock | Part::Bar) { toplevels::Toplevels::connect().map(std::sync::Arc::new) } else { None };
            let look = kindling::appearance::Follow::new();
            Panel {
                part,
                mode: look.current().mode,
                look,
                size_mode,
                now: Local::now(),
                pinned: dock_apps.clone(),
                dock_autohide: apps::dock_autohide(),
                icons_due: None,
                menu_icon: apps::menu_icon(),
                dock_watch: config::Watch::new(config::path()),
                context: None,
                drag: None,
                pointer_x: 0.0,
                dock_sizes: Vec::new(),
                dock_offsets: Vec::new(),
                menu_size: kindling::motion::SpringState::new(HOVER_SPRING, kindling::dock_icon::REST),
                menu_entrance: None,
                launching: Vec::new(),
                last_frame: Instant::now(),
                apps: dock_apps.clone(),
                running,
                windows: Vec::new(),
                toplevels,
                app_name: "Desktop".into(),
                app_names: Default::default(),
                hovered: None,
                strip: None,
                strip_hover: None,
                pictures: std::collections::HashMap::new(),
                strip_size: None,
                dock_margin,
                dock_hide: kindling::motion::SpringState::new(DOCK_HIDE_SPRING, 0.0),
                dock_margin_set: 0,
                dock_pointer: false,
                dock_left: None,
                dropdown: None,
                quiet: false,
                hw: hardware::detect(),
                net: Default::default(),
                bt: Default::default(),
                sound: Default::default(),
                power: Default::default(),
                media: Default::default(),
                notes: Default::default(),
                note_icons: Vec::new(),
                tray: Default::default(),
                tray_icons: Vec::new(),
                tray_drawer: Vec::new(),
                tray_menu: None,
                volume_drag: None,
                popups: Vec::new(),
                server: None,
                prompt: None,
                joining: None,
                join_failed: None,
                agent: None,
                question: None,
                pin: String::new(),
                pairing: None,
                pair_failed: None,
                confirm: None,
                allowed: None,
                about: system::About::default(),
                month: 0,
                input_drag: None,
                demo: demo_seconds(),
                demo_clock: 0,
            }
        },
        namespace,
        update,
        view,
    )
    .style(|state: &Panel, _theme: &Theme| iced::theme::Style {
        background_color: Color::TRANSPARENT,
        text_color: state.mode.palette().text.primary,
    })
    .scale_factor(move |_state: &Panel| scale)
    // The dock checks the window list often so its dots follow quickly.
    .subscription(|state: &Panel| {
        // The dock's dots and the bar's app name follow the window list quickly.
        let every = if state.toplevels.is_some() { Duration::from_millis(300) } else { Duration::from_secs(1) };
        let tick = iced::time::every(every).map(|_| Message::Tick);
        // The look chosen in Settings, switched while running.
        let look = iced::time::every(Duration::from_secs(1)).map(|_| Message::Look);
        let parts = match state.part {
            Part::Bar => {
                let mut subs = vec![tick, iced::Subscription::run(service_updates), iced::Subscription::run(bluetooth_agent), iced::Subscription::run(tray_updates)];
                // Escape backs out of a prompt, or closes the open menu, while
                // the bar has the keyboard.
                if state.prompt.is_some() || state.dropdown.is_some() {
                    // Raw: the focused password field captures Escape itself.
                    subs.push(iced::event::listen_raw(escape));
                }
                iced::Subscription::batch(subs)
            }
            // Popups count down only while there are some.
            Part::Notifications if state.popups.is_empty() => iced::Subscription::run(notification_events),
            Part::Notifications => iced::Subscription::batch([
                iced::Subscription::run(notification_events),
                iced::time::every(Duration::from_millis(250)).map(|_| Message::Tick),
            ]),
            Part::Dock => {
                let strip = if state.strip.is_some() || state.strip_hover.is_some() {
                    iced::time::every(strip::REFRESH).map(|_| Message::StripTick)
                } else {
                    iced::Subscription::none()
                };
                iced::Subscription::batch([tick, iced::event::listen_with(dock_pointer), strip])
            }
            _ => tick,
        };
        // Frames only while something moves.
        let frames = if animating(state) { iced::time::every(Duration::from_millis(16)).map(|_| Message::Frame) } else { iced::Subscription::none() };
        iced::Subscription::batch([parts, look, frames, iced::event::listen_with(panel_closed)])
    })
    .settings(settings)
    .run()
}

/// Settings every part shares: fonts and text size.
fn base_settings() -> Settings {
    let mut settings = Settings {
        antialiasing: true,
        default_text_size: type_scale::BODY.size.into(),
        ..Settings::default()
    };
    for var in ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"] {
        if let Ok(path) = std::env::var(var) {
            match std::fs::read(&path) {
                Ok(bytes) => settings.fonts.push(bytes.into()),
                Err(e) => eprintln!("kindling: could not read font {path}: {e}"),
            }
        }
    }
    settings.default_font = Font::with_name(UI_FAMILY);
    settings
}

/// Live system state for the bar's menus.
fn service_updates() -> impl futures::Stream<Item = Message> {
    use futures::StreamExt;
    services::watch().map(Message::Service)
}

/// Apps' tray icons (the bar serves the tray's watcher).
fn tray_updates() -> impl futures::Stream<Item = Message> {
    use futures::StreamExt;
    services::tray::watch().map(Message::Tray)
}

/// The Bluetooth pairing agent's questions.
fn bluetooth_agent() -> impl futures::Stream<Item = Message> {
    use futures::StreamExt;
    bluetooth::agent().map(Message::Agent)
}

fn escape(event: iced::Event, _status: iced::event::Status, _window: iced::window::Id) -> Option<Message> {
    use iced::keyboard::{key::Named, Event, Key};
    match event {
        iced::Event::Keyboard(Event::KeyPressed { key: Key::Named(Named::Escape), .. }) => Some(Message::Escape),
        _ => None,
    }
}

/// The notification server's events, for the popups.
fn notification_events() -> impl futures::Stream<Item = Message> {
    use futures::StreamExt;
    services::notifications::serve().map(Message::Notes)
}

/// Run an action, then report back.
fn act<F: std::future::Future + Send + 'static>(f: F) -> Task<Message>
where
    F::Output: Send,
{
    Task::perform(f, |_| Message::Done)
}

/// Width of the dock surface for a number of apps (desk px), with the
/// app-menu button and its gap before them.
fn dock_width(n: usize) -> f32 {
    let n = n.max(1) as f32 + 1.0;
    n * kindling::dock_icon::HOVER + (n - 1.0) * space::XS + MENU_GAP + 2.0 * space::MD + 2.0 + 2.0 * space::XL
}

/// A press on a dock item.
#[derive(Clone, Copy, Debug)]
struct Drag {
    /// Where the item is now (it moves along while dragged).
    index: usize,
    start_x: f32,
    moved: bool,
}

/// Dock icons grow and slide on this spring.
const HOVER_SPRING: kindling::motion::Spring = kindling::motion::Spring::SNAPPY;

fn spring_at(value: f32) -> kindling::motion::SpringState {
    kindling::motion::SpringState::new(HOVER_SPRING, value)
}

/// Whether anything is still moving (frames are asked for only then).
fn animating(panel: &Panel) -> bool {
    let moving = |s: &kindling::motion::SpringState| !s.is_settled(0.05);
    !panel.launching.is_empty()
        || panel.drag.is_some_and(|d| d.moved)
        || panel.dock_sizes.iter().any(moving)
        || panel.dock_offsets.iter().any(moving)
        || moving(&panel.menu_size)
        || panel.menu_entrance.is_some_and(|e| e.running(Duration::ZERO))
        || panel.strip.as_ref().is_some_and(|s| s.opened.running(Duration::from_millis(25 * strip::MAX_CARDS as u64)))
        || !panel.dock_hide.is_settled(0.01)
}

/// The dragged icon stays under the pointer: set on every move and the
/// moment it takes a new place, so it is never drawn a frame behind (one
/// place off, which looked like a flicker).
fn follow_pointer(panel: &mut Panel) {
    if let Some(drag) = panel.drag.filter(|d| d.moved) {
        let x = panel.pointer_x - dock_slot_x(drag.index) - kindling::dock_icon::HOVER / 2.0;
        if let Some(o) = panel.dock_offsets.get_mut(drag.index) {
            *o = spring_at(x);
        }
    }
}

/// Bounce a starting app's icon for at most this long (some, like Steam,
/// update themselves before their first window).
const LAUNCH_LIMIT: Duration = Duration::from_secs(45);

/// What the dock knows a starting app by.
fn launch_key(app: &App) -> String {
    app.desktop.clone().or_else(|| app.exec.first().cloned()).unwrap_or_default()
}

/// How high a starting app's icon is, `t` into its launch: a hop every
/// 0.7 s (up and down along a parabola, like a thrown ball), lower once it
/// has gone on a while.
fn bounce(t: Duration) -> f32 {
    const HOP: f32 = 0.7;
    let s = t.as_secs_f32();
    let phase = (s % HOP) / HOP * 2.0 - 1.0;
    let height = if s < 6.0 { 14.0 } else { 8.0 };
    height * (1.0 - phase * phase)
}

/// Stop bouncing icons whose app has a window now, or has taken too long.
fn settle_launches(panel: &mut Panel) {
    let (apps, running) = (&panel.apps, &panel.running);
    panel.launching.retain(|(key, since)| {
        let has_window = apps.iter().zip(running).any(|(a, r)| *r > 0 && launch_key(a) == *key);
        !has_window && since.elapsed() < LAUNCH_LIMIT
    });
}

/// Give each dock icon its motion state, keeping those it had.
fn fit_dock_motion(panel: &mut Panel) {
    let n = panel.apps.len();
    panel.dock_sizes.resize_with(n, || spring_at(kindling::dock_icon::REST));
    panel.dock_offsets.resize_with(n, || spring_at(0.0));
    for (i, s) in panel.dock_sizes.iter_mut().enumerate() {
        s.target = if panel.hovered == Some(i) { kindling::dock_icon::HOVER } else { kindling::dock_icon::REST };
    }
    panel.menu_size.target = if panel.hovered == Some(MENU_BUTTON) { kindling::dock_icon::HOVER } else { kindling::dock_icon::REST };
}

/// How far the pointer moves before a press becomes a drag (desk px).
const DRAG_START: f32 = 6.0;
/// Height of the dock surface, and while an item's menu is open (room for
/// the menu above it; clicks on the clear part close it). The surface grows
/// upwards, and until the pointer moves the panel still has its old place
/// in the surface: tall enough that this old place (over the icons) falls
/// on the clear part, not on the menu, which would look hovered.
const DOCK_HEIGHT: f32 = 100.0;
/// Hidden, this much of the dock's top stays on the screen: the tab (below)
/// shows where it went, and the pointer pushed against the bottom edge finds
/// it and brings it back.
const DOCK_PEEK: i32 = 8;
/// The tab: a small rounded bar at the top of the dock's surface, so it is
/// what peeks out while the dock is hidden; it fades in as the dock goes.
const DOCK_TAB_WIDTH: f32 = 44.0;
const DOCK_TAB_HEIGHT: f32 = 4.0;
const DOCK_TAB_TOP: f32 = 2.0;
/// The dock hides this long after the pointer leaves it.
const DOCK_HIDE_DELAY: Duration = Duration::from_millis(600);
const DOCK_HIDE_SPRING: kindling::motion::Spring = kindling::motion::Spring::SMOOTH;

/// The compositor closing the panel (its screen went, or the bar or dock
/// isn't on the main display any more). iced_layershell drops the surface but
/// keeps running, so the panel quits; its service starts it again, and the
/// compositor puts it where it belongs.
fn panel_closed(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    matches!(event, iced::Event::Window(iced::window::Event::Closed)).then_some(Message::Closed)
}

/// The pointer coming onto or leaving the dock's surface.
fn dock_pointer(event: iced::Event, _: iced::event::Status, _: iced::window::Id) -> Option<Message> {
    match event {
        iced::Event::Mouse(iced::mouse::Event::CursorEntered) => Some(Message::DockPointer(true)),
        iced::Event::Mouse(iced::mouse::Event::CursorLeft) => Some(Message::DockPointer(false)),
        // After the icon's own release (if it got one): ends a press it didn't.
        iced::Event::Mouse(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)) => Some(Message::ReleasedAnywhere),
        _ => None,
    }
}

/// Whether the dock should be out of the way: the focused window is
/// maximised or full screen (or the dock is set to hide always), and nobody
/// is using the dock (the pointer is off it for a moment, no menu open,
/// nothing dragged).
fn dock_should_hide(panel: &Panel) -> bool {
    // Only for a window on the main display (the dock's screen), which the
    // compositor names in $XDG_RUNTIME_DIR/brasa/main-display.
    let main = std::env::var_os("XDG_RUNTIME_DIR")
        .and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join("brasa/main-display")).ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    let fills = panel.toplevels.as_ref().is_some_and(|t| {
        t.list().iter().any(|w| w.activated && !w.minimized && w.fills_screen && main.as_ref().is_none_or(|m| w.outputs.contains(m)))
    });
    let in_use = panel.dock_pointer
        || panel.context.is_some()
        || panel.strip.is_some()
        || panel.drag.is_some()
        || panel.dock_left.is_some_and(|t| t.elapsed() < DOCK_HIDE_DELAY);
    (fills || panel.dock_autohide) && !in_use
}

/// Point the dock's slide at shown or hidden.
fn aim_dock_hide(panel: &mut Panel) {
    panel.dock_hide.target = if dock_should_hide(panel) { 1.0 } else { 0.0 };
}

/// The dock surface's height: the shelf's row and the gap under it (px).
fn dock_surface_height(panel: &Panel) -> i32 {
    (DOCK_HEIGHT * panel.size_mode.scale()).round() as i32 + panel.dock_margin.max(0)
}

/// The bottom margin for how far the dock has slid: from the screen's edge
/// down to all but DOCK_PEEK px below it.
fn dock_hide_margin(panel: &Panel) -> i32 {
    let hidden = -(dock_surface_height(panel) - DOCK_PEEK);
    let p = panel.dock_hide.position.clamp(0.0, 1.0);
    (hidden as f32 * p).round() as i32
}
const DOCK_MENU_WIDTH: f32 = 240.0;
/// The most windows an app's dock menu lists.
const DOCK_MENU_WINDOWS: usize = 8;

/// Where app `i` starts along the dock's row (after the app-menu button).
fn dock_slot_x(i: usize) -> f32 {
    kindling::dock_icon::HOVER + space::XS + MENU_GAP + space::XS + i as f32 * (kindling::dock_icon::HOVER + space::XS)
}

/// The dock's apps again (kept ones, then others with windows), and its
/// surface resized when their number changed or `resize` asks.
fn refresh_dock(panel: &mut Panel, resize: bool) -> Task<Message> {
    panel.windows = panel.toplevels.as_ref().map(|t| t.list()).unwrap_or_default();
    for w in &mut panel.windows {
        w.title = short_title(&w.title);
    }
    let (apps, running) = match &panel.toplevels {
        Some(t) => apps::with_windows(&panel.pinned, &t.list()),
        None => {
            let running = apps::running(&panel.pinned).into_iter().map(usize::from).collect();
            (panel.pinned.clone(), running)
        }
    };
    let changed = apps.len() != panel.apps.len();
    panel.apps = apps;
    panel.running = running;
    fit_dock_motion(panel);
    if panel.context.is_some_and(|i| i >= panel.apps.len()) {
        panel.context = None;
    }
    // The previews go when their app has no windows left.
    if panel.strip.as_ref().is_some_and(|s| panel.running.get(s.app).is_none_or(|n| *n == 0)) {
        panel.strip = None;
        panel.pictures.clear();
    }
    // While they're open the dock's surface is tall and wide enough for them.
    let strip_size = panel.strip.as_ref().filter(|_| panel.context.is_none()).map(|s| {
        let scale = panel.size_mode.scale();
        let (sw, sh) = strip::size(panel.running.get(s.app).copied().unwrap_or(1));
        let w = (dock_width(panel.apps.len()).max(sw) * scale).round() as u32;
        (w, dock_surface_height(panel) as u32 + (sh * scale).round() as u32)
    });
    if strip_size != panel.strip_size {
        panel.strip_size = strip_size;
        if let Some(size) = strip_size {
            return Task::done(Message::AnchorSizeChange(Anchor::Bottom, size));
        }
        if panel.context.is_none() {
            let scale = panel.size_mode.scale();
            let w = (dock_width(panel.apps.len()) * scale).round() as u32;
            return Task::done(Message::AnchorSizeChange(Anchor::Bottom, (w, dock_surface_height(panel) as u32)));
        }
    }
    if changed || resize {
        if panel.context.is_some() {
            // The whole screen while an item's menu is open (see dock()).
            return Task::done(Message::AnchorSizeChange(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right, (0, 0)));
        }
        if let Some(size) = strip_size {
            return Task::done(Message::AnchorSizeChange(Anchor::Bottom, size));
        }
        let scale = panel.size_mode.scale();
        let w = (dock_width(panel.apps.len()) * scale).round() as u32;
        return Task::done(Message::AnchorSizeChange(Anchor::Bottom, (w, dock_surface_height(panel) as u32)));
    }
    Task::none()
}

/// Open the window previews over a dock app's icon.
fn open_strip(panel: &mut Panel, app: usize) -> Task<Message> {
    panel.strip = Some(strip::Strip::open(app));
    panel.strip_hover = None;
    request_pictures(panel);
    refresh_dock(panel, false)
}

/// Ask for new pictures of the previewed app's windows, and take in those
/// that came since last time.
fn request_pictures(panel: &mut Panel) {
    let (Some(s), Some(t)) = (&panel.strip, &panel.toplevels) else { return };
    let Some(app) = panel.apps.get(s.app) else { return };
    let ids: Vec<u64> = panel.windows.iter().filter(|w| app.matches(&w.app_id)).take(strip::MAX_CARDS).map(|w| w.id).collect();
    for id in &ids {
        t.request_preview(*id, strip::PICTURE_SIZE);
        if let Some(p) = t.preview(*id) {
            if panel.pictures.get(id).is_none_or(|have| have.generation != p.generation) {
                let handle = iced::widget::image::Handle::from_rgba(p.width, p.height, (*p.rgba).clone());
                panel.pictures.insert(*id, strip::Picture { generation: p.generation, handle });
            }
        }
    }
    // Pictures of windows no longer shown go.
    panel.pictures.retain(|id, _| ids.contains(id));
}

/// The previews' timer: open them once the pointer has rested on an icon,
/// close them a moment after it has left the icon and them, and keep their
/// pictures coming.
fn strip_tick(panel: &mut Panel) -> Task<Message> {
    if panel.strip.is_none() {
        if let Some((i, since)) = panel.strip_hover {
            // Not while an icon is held: opening it makes the dock taller under the
            // pressed pointer, whose positions then go wrong and whose release
            // was lost (the icon then followed the pointer as if dragged).
            let ready = panel.hovered == Some(i) && since.elapsed() >= strip::HOVER_DELAY && panel.context.is_none() && panel.drag.is_none();
            if ready && panel.running.get(i).is_some_and(|n| *n > 0) {
                return open_strip(panel, i);
            }
        }
        return Task::none();
    }
    let hovered = panel.hovered;
    if let Some(s) = &mut panel.strip {
        if s.pointer || hovered == Some(s.app) {
            s.left = None;
        } else if s.left.get_or_insert_with(Instant::now).elapsed() >= strip::LEAVE_DELAY {
            panel.strip = None;
            panel.pictures.clear();
            return refresh_dock(panel, false);
        }
    }
    request_pictures(panel);
    Task::none()
}

/// Where a dock app's icon's middle is, in a dock surface `width` wide
/// (the dock centred in it).
fn icon_center(panel: &Panel, i: usize, width: f32) -> f32 {
    let dock_w = dock_width(panel.apps.len());
    let row_w = dock_slot_x(panel.apps.len()) - space::XS;
    (width - dock_w) / 2.0 + (dock_w - row_w) / 2.0 + dock_slot_x(i) + kindling::dock_icon::HOVER / 2.0
}

/// A window title short enough for a menu row.
fn short_title(title: &str) -> String {
    const MAX: usize = 26;
    let title = title.trim();
    if title.is_empty() {
        return "Untitled window".into();
    }
    match title.char_indices().nth(MAX) {
        Some((cut, _)) => format!("{}…", title[..cut].trim_end()),
        None => title.to_string(),
    }
}

/// Start a command from a desktop file (the app's own, or one of its actions).
fn start_command(exec: &[String]) {
    if let Some((cmd, args)) = exec.split_first() {
        if let Err(e) = apps::start(cmd, args) {
            eprintln!("kindling: could not start {cmd}: {e}");
        }
    }
}

/// Extra space between the app-menu button and the apps.
const MENU_GAP: f32 = space::MD;
/// `hovered` for the app-menu button.
const MENU_BUTTON: usize = usize::MAX;

/// Layer-shell namespace: `kindling-*` asks Brasa's compositor for the glass blur.
fn namespace() -> String {
    let part = std::env::args().nth(1).unwrap_or_default();
    format!("kindling-{part}")
}

fn update(panel: &mut Panel, message: Message) -> Task<Message> {
    match message {
        Message::Look => {
            if let Some(look) = panel.look.changed() {
                panel.mode = look.mode;
                refresh_tray_icons(panel);
                // Brasa's app icons follow the accent colour: brasa-portal
                // redraws them on the same change, so look them up again
                // once it has.
                if panel.part == Part::Dock {
                    panel.icons_due = Some(std::time::Instant::now() + Duration::from_secs(2));
                }
            }
            if panel.icons_due.is_some_and(|due| std::time::Instant::now() >= due) {
                panel.icons_due = None;
                panel.pinned = apps::dock_apps();
                panel.menu_icon = apps::menu_icon();
            }
            // Apps kept or taken off from the app menu (or the dock itself).
            if panel.part == Part::Dock && panel.dock_watch.changed() && panel.drag.is_none() {
                panel.pinned = apps::dock_apps();
                panel.dock_autohide = apps::dock_autohide();
                aim_dock_hide(panel);
                return refresh_dock(panel, false);
            }
        }
        Message::Tick => {
            let last_second = panel.now.timestamp();
            panel.now = Local::now();
            if panel.part == Part::Bar {
                if let Some(t) = &panel.toplevels {
                    panel.app_name = match t.list().into_iter().find(|w| w.activated && !w.minimized) {
                        Some(w) => {
                            let key = if w.app_id.is_empty() { w.title.clone() } else { w.app_id.clone() };
                            panel.app_names.entry(key).or_insert_with(|| apps::app_name(&w.app_id, &w.title)).clone()
                        }
                        None => "Desktop".into(),
                    };
                }
                // The rest (hardware, the menu demo) once a second.
                if panel.toplevels.is_some() && panel.now.timestamp() == last_second {
                    return Task::none();
                }
                panel.hw = hardware::detect();
                if let Some(every) = panel.demo {
                    // Show every status icon, whatever the hardware.
                    panel.hw = hardware::Hardware { wifi: true, bluetooth: true, ethernet: true, ethernet_linked: true };
                    panel.demo_clock += 1;
                    if panel.demo_clock % every.max(1) == 0 {
                        const ORDER: [Option<Dropdown>; 9] = [
                            None,
                            Some(Dropdown::System),
                            Some(Dropdown::About),
                            Some(Dropdown::Bluetooth),
                            Some(Dropdown::Wired),
                            Some(Dropdown::Network),
                            Some(Dropdown::Sound),
                            Some(Dropdown::Notifications),
                            Some(Dropdown::Clock),
                        ];
                        let at = ORDER.iter().position(|d| *d == panel.dropdown).unwrap_or(0);
                        return set_dropdown(panel, ORDER[(at + 1) % ORDER.len()]);
                    }
                }
            }
            if panel.part == Part::Notifications {
                let now = Instant::now();
                let gone: Vec<u32> =
                    panel.popups.iter().filter(|p| !p.hovered && p.until.is_some_and(|u| u <= now)).map(|p| p.n.id).collect();
                if !gone.is_empty() {
                    panel.popups.retain(|p| !gone.contains(&p.n.id));
                    let mut tasks = vec![resize_popups(panel)];
                    if let Some(server) = &panel.server {
                        tasks.extend(gone.into_iter().map(|id| act(server.clone().expired(id))));
                    }
                    return Task::batch(tasks);
                }
            }
            if panel.part == Part::Dock {
                let task = refresh_dock(panel, false);
                settle_launches(panel);
                aim_dock_hide(panel);
                return task;
            }
        }
        Message::Launch(i) => {
            if let Some(app) = panel.apps.get(i) {
                // A running app: its window in front goes down to the dock,
                // another comes to the front (or back from minimised).
                // Otherwise it starts.
                if panel.toplevels.as_ref().is_some_and(|t| t.click(|id| app.matches(id))) {
                    return Task::none();
                }
                if let Some((cmd, args)) = app.exec.split_first() {
                    match apps::start(cmd, args) {
                        Ok(()) => {
                            let key = launch_key(app);
                            panel.launching.retain(|(k, _)| *k != key);
                            panel.launching.push((key, Instant::now()));
                        }
                        Err(e) => eprintln!("kindling: could not start {cmd}: {e}"),
                    }
                }
            }
        }
        Message::Open(which) => {
            let next = if panel.dropdown == Some(which) { None } else { Some(which) };
            return set_dropdown(panel, next);
        }
        Message::Close => return set_dropdown(panel, None),
        Message::Tray(state) => {
            panel.tray = state;
            panel.tray_drawer = tray::drawer();
            refresh_tray_icons(panel);
            // Its app went away: its menu goes too.
            if let Some(m) = &panel.tray_menu {
                if !panel.tray.items.iter().any(|i| i.key() == m.key) && panel.dropdown == Some(Dropdown::Tray) {
                    return set_dropdown(panel, None);
                }
            }
        }
        Message::TrayClick(key) => {
            let Some(item) = panel.tray.items.iter().find(|i| i.key() == key) else { return Task::none() };
            if tray::click_opens_menu(item) {
                return update(panel, Message::TrayOpenMenu(key));
            }
            let (service, path) = (item.service.clone(), item.path.clone());
            let closing = set_dropdown(panel, None);
            return Task::batch([closing, Task::perform(services::tray::activate(service, path), move |r| Message::TrayClicked(key.clone(), r.is_ok()))]);
        }
        // An app with no click action: its menu instead.
        Message::TrayClicked(key, false) => return update(panel, Message::TrayOpenMenu(key)),
        Message::TrayClicked(_, true) => {}
        Message::TrayOpenMenu(key) => {
            let Some(item) = panel.tray.items.iter().find(|i| i.key() == key) else { return Task::none() };
            let target = item.menu.clone().map(|m| (item.service.clone(), m));
            panel.tray_menu = Some(tray::Menu::new(key.clone()));
            let opening = set_dropdown(panel, Some(Dropdown::Tray));
            let Some((service, menu)) = target else {
                // No menu of its own: only Brasa's entries.
                if let Some(m) = &mut panel.tray_menu {
                    m.entries = Some(Vec::new());
                }
                return opening;
            };
            return Task::batch([opening, Task::perform(services::tray::menu(service, menu), move |e| Message::TrayMenuLoaded(key.clone(), e))]);
        }
        Message::TrayMenuLoaded(key, entries) => {
            if let Some(m) = panel.tray_menu.as_mut().filter(|m| m.key == key) {
                m.entries = Some(entries.unwrap_or_default());
            }
            return resize_bar(panel);
        }
        Message::TrayPick(id) => {
            let target = panel.tray_menu.as_ref().and_then(|m| panel.tray.items.iter().find(|i| i.key() == m.key)).and_then(|i| Some((i.service.clone(), i.menu.clone()?)));
            let closing = set_dropdown(panel, None);
            if let Some((service, menu)) = target {
                return Task::batch([closing, act(services::tray::menu_click(service, menu, id))]);
            }
            return closing;
        }
        Message::TraySub(i) => {
            if let Some(m) = &mut panel.tray_menu {
                m.trail.push(i);
            }
            return resize_bar(panel);
        }
        Message::TrayBack => {
            if let Some(m) = &mut panel.tray_menu {
                m.trail.pop();
            }
            return resize_bar(panel);
        }
        Message::TrayDrawer(key, in_drawer) => {
            tray::save_drawer(&key, in_drawer);
            panel.tray_drawer = tray::drawer();
            return set_dropdown(panel, None);
        }
        Message::Run(candidates) => {
            // Already open: bring its window forward instead of a second one.
            let open = panel.toplevels.as_ref().and_then(|t| {
                candidates.iter().find(|c| {
                    let program = c.split_whitespace().next().unwrap_or_default();
                    t.activate(|id| id == program)
                })
            });
            match open {
                // Brasa Settings hands the page to the open window and exits.
                Some(line) if line.starts_with("brasa-settings ") => {
                    let _ = start_line(line);
                }
                Some(_) => {}
                None => {
                    if !candidates.iter().any(|c| start_line(c).is_ok()) {
                        eprintln!("kindling: none of {candidates:?} could be started");
                    }
                }
            }
            return set_dropdown(panel, None);
        }
        Message::Quiet(v) => {
            panel.quiet = v;
            return act(services::notifications::set_quiet(v));
        }
        Message::Service(update) => match update {
            services::Update::Network(s) => panel.net = s,
            services::Update::Bluetooth(s) => panel.bt = s,
            services::Update::Sound(s) => panel.sound = s,
            services::Update::Power(s) => panel.power = s,
            services::Update::Media(s) => panel.media = s,
            services::Update::Notifications(s) => {
                panel.note_icons = s.items.iter().take(NOTES_SHOWN).map(|i| apps::notification_icon(&i.icon, "", &i.app)).collect();
                panel.quiet = s.quiet;
                panel.notes = s;
            }
        },
        Message::Notes(event) => {
            use services::notifications::Event;
            match event {
                Event::Ready(server) => panel.server = Some(server),
                Event::Show(n) => match panel.popups.iter_mut().find(|p| p.n.id == n.id) {
                    Some(p) => *p = popups::Popup::new(n),
                    None => {
                        panel.popups.insert(0, popups::Popup::new(n));
                        panel.popups.truncate(popups::MAX);
                    }
                },
                Event::Close(id) => panel.popups.retain(|p| p.n.id != id),
            }
            return resize_popups(panel);
        }
        Message::PopupOpen(id) => {
            let (Some(server), Some(p)) = (panel.server.clone(), panel.popups.iter().find(|p| p.n.id == id)) else { return Task::none() };
            if p.n.has_default() {
                // The server closes it (unless it is resident).
                return act(server.invoke(id, "default".into()));
            }
            // Nothing to open: the click just puts it away (it stays in the menu).
            panel.popups.retain(|p| p.n.id != id);
            return Task::batch([resize_popups(panel), act(server.expired(id))]);
        }
        Message::PopupAction(id, key) => {
            if let Some(server) = panel.server.clone() {
                return act(server.invoke(id, key));
            }
        }
        Message::PopupClose(id) => {
            if let Some(server) = panel.server.clone() {
                return act(server.dismiss(id));
            }
        }
        Message::PopupHover(id, inside) => {
            if let Some(p) = panel.popups.iter_mut().find(|p| p.n.id == id) {
                p.hovered = inside;
                // Leaving gives a moment to read before it goes.
                if !inside {
                    p.until = p.until.map(|u| u.max(Instant::now() + Duration::from_secs(2)));
                }
            }
        }
        Message::NoteOpen(i) => {
            let Some(item) = panel.notes.items.get(i) else { return Task::none() };
            if item.clickable {
                panel.dropdown = None;
                return Task::batch([resize_bar(panel), act(services::notifications::open(item.id))]);
            }
            return act(services::notifications::dismiss(item.id));
        }
        Message::NoteDismiss(id) => return act(services::notifications::dismiss(id)),
        Message::NotesClear => return act(services::notifications::clear()),
        Message::Done => {}
        Message::WifiEnabled(on) => return act(services::network::set_wifi_enabled(on)),
        Message::Network(r, n) => {
            let Some(radio) = panel.net.wifi.get(r) else { return Task::none() };
            let Some(network) = radio.networks.get(n).cloned() else { return Task::none() };
            let device = radio.device.clone();
            if network.active {
                return act(network::disconnect(device));
            }
            if panel.joining.is_some() {
                return Task::none();
            }
            panel.join_failed = None;
            panel.joining = Some((device.clone(), network.clone()));
            return Task::perform(network::join(device, network), |r| Message::Joined(r.map_err(|e| e.to_string())));
        }
        Message::Joined(result) => {
            use network::Join;
            let Some((device, net)) = panel.joining.take() else { return Task::none() };
            let asked = panel.prompt.is_some();
            match result {
                Ok(Join::Connected) => panel.prompt = None,
                Ok(Join::NeedsPassword) => return open_prompt(panel, device, net, None),
                Ok(Join::WrongPassword) => {
                    let note = if asked { "Wrong password. Try again." } else { "The saved password didn't work." };
                    return open_prompt(panel, device, net, Some(note));
                }
                Ok(Join::NeedsSettings) => return Task::done(Message::Run(NETWORK_SETTINGS)),
                Ok(Join::Failed) | Err(_) => match &mut panel.prompt {
                    Some(p) => {
                        p.busy = false;
                        p.note = Some("Couldn't join. Try again.");
                    }
                    None => panel.join_failed = Some(net.ssid),
                },
            }
            return keyboard(panel);
        }
        Message::Password(text) => {
            if let Some(p) = &mut panel.prompt {
                if !p.busy {
                    p.password = text;
                }
            }
        }
        Message::PasswordJoin => {
            let Some(p) = &mut panel.prompt else { return Task::none() };
            if p.busy {
                return Task::none();
            }
            if !network::password_fits(&p.password) {
                p.note = Some("Wi-Fi passwords have 8 to 63 characters.");
                return Task::none();
            }
            p.busy = true;
            p.note = None;
            panel.joining = Some((p.device.clone(), p.network.clone()));
            let join = network::join_with_password(p.device.clone(), p.network.clone(), p.password.clone());
            return Task::perform(join, |r| Message::Joined(r.map_err(|e| e.to_string())));
        }
        Message::PasswordCancel => {
            panel.prompt = None;
            return Task::batch([keyboard(panel), resize_bar(panel)]);
        }
        Message::Escape => {
            if panel.prompt.is_some() {
                return Task::done(Message::PasswordCancel);
            }
            return set_dropdown(panel, None);
        }
        Message::Agent(event) => match event {
            bluetooth::AgentEvent::Ready(agent) => panel.agent = Some(agent),
            bluetooth::AgentEvent::Ask(request) => {
                let typing = matches!(request.ask, bluetooth::Ask::EnterPin | bluetooth::Ask::EnterPasskey);
                panel.question = Some(request);
                panel.pin.clear();
                let focus = if typing { iced::widget::operation::focus(iced::widget::Id::new(PIN_FIELD)) } else { Task::none() };
                // A device asking to pair when the menu is shut: show the question.
                if panel.dropdown != Some(Dropdown::Bluetooth) {
                    return Task::batch([set_dropdown(panel, Some(Dropdown::Bluetooth)), focus]);
                }
                return focus;
            }
            bluetooth::AgentEvent::Done => panel.question = None,
        },
        Message::Answer(yes) => {
            if let Some(agent) = &panel.agent {
                agent.answer(yes);
            }
            panel.question = None;
        }
        Message::BtPin(text) => {
            let passkey = matches!(panel.question.as_ref().map(|q| &q.ask), Some(bluetooth::Ask::EnterPasskey));
            // A passkey is six digits; a PIN up to 16 letters or digits.
            let (most, ok): (usize, fn(char) -> bool) = if passkey { (6, |c| c.is_ascii_digit()) } else { (16, |c| c.is_ascii_alphanumeric()) };
            panel.pin = text.chars().filter(|c| ok(*c)).take(most).collect();
        }
        Message::PinEnter => {
            let Some(q) = &panel.question else { return Task::none() };
            let ready = match q.ask {
                bluetooth::Ask::EnterPasskey => bluetooth::parse_passkey(&panel.pin).is_some(),
                _ => bluetooth::valid_pin(&panel.pin),
            };
            if !ready {
                return Task::none();
            }
            if let Some(agent) = &panel.agent {
                agent.enter(std::mem::take(&mut panel.pin));
            }
            panel.question = None;
        }
        Message::Pair(i) => {
            let Some(device) = panel.bt.nearby.get(i).cloned() else { return Task::none() };
            if panel.pairing.is_some() {
                return Task::none();
            }
            panel.pairing = Some(device.path.clone());
            panel.pair_failed = None;
            let name = device.name.clone();
            return Task::perform(bluetooth::pair(device), move |r| Message::Paired(name.clone(), r.is_ok()));
        }
        Message::Paired(name, ok) => {
            panel.pairing = None;
            panel.question = None;
            if !ok {
                panel.pair_failed = Some(name);
            }
        }
        Message::Power(system::Power::Sleep) => {
            return Task::batch([set_dropdown(panel, None), act(system::power(system::Power::Sleep))]);
        }
        Message::Power(what) => panel.confirm = Some(what),
        Message::PowerConfirmed => {
            if let Some(what) = panel.confirm.take() {
                return Task::batch([set_dropdown(panel, None), act(system::power(what))]);
            }
        }
        Message::PowerCancel => panel.confirm = None,
        Message::LockScreen => return Task::batch([set_dropdown(panel, None), act(system::lock())]),
        Message::Allowed(a) => panel.allowed = Some(a),
        Message::Month(step) => panel.month += step,
        Message::InputVolume(v) => {
            panel.input_drag = Some(v);
            return act(services::sound::set_input_volume(v));
        }
        Message::InputVolumeRelease => panel.input_drag = None,
        Message::Wired(i) => {
            if let Some(w) = panel.net.wired.get(i) {
                let device = w.device.clone();
                return if w.link == services::network::Link::Down {
                    act(services::network::connect_wired(device))
                } else {
                    act(services::network::disconnect(device))
                };
            }
        }
        Message::BluetoothPower(on) => return act(services::bluetooth::set_powered(panel.bt.adapter.clone(), on)),
        Message::BluetoothDevice(i) => {
            if let Some(d) = panel.bt.devices.get(i).cloned() {
                return act(services::bluetooth::toggle(d));
            }
        }
        Message::Volume(v) => {
            panel.volume_drag = Some(v);
            return act(services::sound::set_volume(v));
        }
        Message::VolumeRelease => panel.volume_drag = None,
        Message::Mute(muted) => return act(services::sound::set_muted(muted)),
        Message::Output(id) => return act(services::sound::set_default(id)),
        Message::Profile(p) => return act(services::power::set_profile(p)),
        Message::Media(command) => {
            if let Some(p) = &panel.media.player {
                return act(services::media::send(p.bus.clone(), command));
            }
        }
        Message::AppMenu => {
            // The menu is this program again; run a second time, it closes.
            if let Ok(me) = std::env::current_exe() {
                if let Err(e) = apps::start(&me.to_string_lossy(), &["apps"]) {
                    eprintln!("kindling: could not open the app menu: {e}");
                }
            }
        }
        Message::Press(i) => {
            // A press with an item menu open only closes it: the surface
            // shrinks back to the dock (left tall, the dock was drawn high up
            // the screen), which moves the pointer's coordinates, so no drag.
            if panel.context.take().is_some() {
                panel.drag = None;
                return refresh_dock(panel, true);
            }
            panel.drag = Some(Drag { index: i, start_x: panel.pointer_x, moved: false });
        }
        Message::Move(at) => {
            panel.pointer_x = at.x;
            // A drag starting: the window previews go (they'd be for the
            // wrong app as the icons move).
            let starting = panel.drag.is_some_and(|d| !d.moved && d.index < panel.pinned.len() && (at.x - d.start_x).abs() > DRAG_START);
            if starting && panel.strip.is_some() {
                panel.strip = None;
                panel.strip_hover = None;
                panel.pictures.clear();
                if let Some(drag) = &mut panel.drag {
                    drag.moved = true;
                }
                follow_pointer(panel);
                return refresh_dock(panel, false);
            }
            if let Some(drag) = &mut panel.drag {
                // Only kept apps move; others with windows stay after them.
                let kept = panel.pinned.len();
                if drag.index < kept && (at.x - drag.start_x).abs() > DRAG_START {
                    drag.moved = true;
                    // It goes to the kept app's place the pointer is over; the
                    // icons it passes slide over to make room.
                    let step = kindling::dock_icon::HOVER + space::XS;
                    let to = (((at.x - dock_slot_x(0)) / step).floor().max(0.0) as usize).min(kept - 1);
                    if to != drag.index {
                        let from = drag.index;
                        let app = panel.pinned.remove(from);
                        panel.pinned.insert(to, app);
                        if from < panel.dock_offsets.len() && to < panel.dock_offsets.len() {
                            let o = panel.dock_offsets.remove(from);
                            panel.dock_offsets.insert(to, o);
                            let s = panel.dock_sizes.remove(from);
                            panel.dock_sizes.insert(to, s);
                            let shift = if to < from { -step } else { step };
                            let (lo, hi) = if to < from { (to + 1, from) } else { (from, to - 1) };
                            for k in lo..=hi {
                                panel.dock_offsets[k].position += shift;
                            }
                        }
                        drag.index = to;
                        panel.hovered = Some(to);
                        follow_pointer(panel);
                        return refresh_dock(panel, false);
                    }
                }
            }
            follow_pointer(panel);
        }
        Message::Release => {
            if let Some(drag) = panel.drag.take() {
                if let Some(o) = panel.dock_offsets.get_mut(drag.index) {
                    o.target = 0.0;
                }
                if drag.moved {
                    apps::save_pinned(panel.pinned.iter().filter_map(|a| a.desktop.clone()).collect());
                    // The dock's own save isn't news to it.
                    panel.dock_watch.changed();
                } else {
                    // An app with several windows: the previews, to pick one.
                    if panel.running.get(drag.index).is_some_and(|n| *n > 1) {
                        if panel.strip.as_ref().is_some_and(|s| s.app == drag.index) {
                            return Task::none();
                        }
                        return open_strip(panel, drag.index);
                    }
                    panel.strip = None;
                    panel.strip_hover = None;
                    return Task::batch([refresh_dock(panel, false), Task::done(Message::Launch(drag.index))]);
                }
            }
        }
        Message::ReleasedAnywhere => {
            // A press the icon's release didn't end: let go away from the
            // icons. A drag keeps its new order; a press that didn't move is
            // cancelled, as a button is when let go off it.
            if panel.drag.is_some_and(|d| d.moved) {
                return update(panel, Message::Release);
            }
            if let Some(drag) = panel.drag.take() {
                if let Some(o) = panel.dock_offsets.get_mut(drag.index) {
                    o.target = 0.0;
                }
            }
        }
        Message::Context(i) => {
            panel.drag = None;
            panel.strip = None;
            panel.strip_hover = None;
            panel.context = if panel.context == Some(i) { None } else { Some(i) };
            panel.menu_entrance = panel.context.map(|_| kindling::transform::Entrance::start(kindling::motion::duration::BASE, kindling::motion::Curve::Spring(kindling::motion::Spring::SNAPPY)));
            return refresh_dock(panel, true);
        }
        Message::OpenFromMenu(i) => {
            panel.context = None;
            return Task::batch([refresh_dock(panel, true), Task::done(Message::Launch(i))]);
        }
        Message::CloseContext => {
            panel.context = None;
            return refresh_dock(panel, true);
        }
        Message::NewWindow(i) => {
            panel.context = None;
            if let Some(app) = panel.apps.get(i) {
                let exec = app.actions.iter().find(|a| a.is_new_window()).map_or(&app.exec, |a| &a.exec);
                start_command(exec);
            }
            return refresh_dock(panel, true);
        }
        Message::RunAction(i, k) => {
            panel.context = None;
            if let Some(action) = panel.apps.get(i).and_then(|a| a.actions.get(k)) {
                start_command(&action.exec);
            }
            return refresh_dock(panel, true);
        }
        Message::FocusWindow(id) => {
            panel.context = None;
            if let Some(t) = &panel.toplevels {
                t.activate_window(id);
            }
            return refresh_dock(panel, true);
        }
        Message::CloseWindows(i) => {
            panel.context = None;
            if let (Some(app), Some(t)) = (panel.apps.get(i), &panel.toplevels) {
                let ids: Vec<u64> = panel.windows.iter().filter(|w| app.matches(&w.app_id)).map(|w| w.id).collect();
                t.close_windows(&ids);
            }
            return refresh_dock(panel, true);
        }
        Message::Pin(i, keep) => {
            panel.context = None;
            panel.hovered = None;
            if let Some(desktop) = panel.apps.get(i).and_then(|a| a.desktop.clone()) {
                apps::set_pinned(&desktop, keep);
                panel.dock_watch.changed();
                panel.pinned = apps::dock_apps();
            }
            return refresh_dock(panel, true);
        }
        Message::Frame => {
            let now = Instant::now();
            // The first frame after a rest counts as one frame, not the rest.
            let dt = (now - panel.last_frame).as_secs_f32();
            let dt = if dt > 0.05 { 0.016 } else { dt };
            let dt = dt / kindling::motion::slow();
            panel.last_frame = now;
            for s in panel.dock_sizes.iter_mut().chain(panel.dock_offsets.iter_mut()).chain(std::iter::once(&mut panel.menu_size)) {
                s.step(dt);
            }
            follow_pointer(panel);
            if panel.menu_entrance.is_some_and(|e| !e.running(Duration::ZERO)) {
                panel.menu_entrance = None;
            }
            if panel.part == Part::Dock {
                panel.dock_hide.step(dt);
                if panel.dock_hide.is_settled(0.01) {
                    panel.dock_hide.position = panel.dock_hide.target;
                    panel.dock_hide.velocity = 0.0;
                }
                let margin = dock_hide_margin(panel);
                if margin != panel.dock_margin_set {
                    panel.dock_margin_set = margin;
                    return Task::done(Message::MarginChange((0, 0, margin, 0)));
                }
            }
        }
        Message::Closed => std::process::exit(0),
        Message::DockPointer(on) => {
            if !on && panel.drag.is_some_and(|d| !d.moved) {
                panel.drag = None;
            }
            panel.dock_pointer = on;
            panel.dock_left = if on { None } else { Some(Instant::now()) };
            aim_dock_hide(panel);
        }
        Message::Hover(i) => {
            panel.hovered = Some(i);
            fit_dock_motion(panel);
            let has_windows = panel.running.get(i).is_some_and(|n| *n > 0);
            if panel.drag.is_some() {
                // Held or dragged: no previews until let go.
            } else if !has_windows || panel.context.is_some() {
                panel.strip_hover = None;
            } else if panel.strip.as_ref().is_some_and(|s| s.app != i) {
                // Already showing previews: they follow the pointer at once.
                return open_strip(panel, i);
            } else if panel.strip_hover.is_none_or(|(h, _)| h != i) {
                panel.strip_hover = Some((i, Instant::now()));
            }
        }
        Message::Unhover(i) => {
            if panel.hovered == Some(i) {
                panel.hovered = None;
                fit_dock_motion(panel);
            }
            if panel.strip_hover.is_some_and(|(h, _)| h == i) {
                panel.strip_hover = None;
            }
        }
        Message::StripTick => return strip_tick(panel),
        Message::StripPointer(on) => {
            if let Some(s) = &mut panel.strip {
                s.pointer = on;
            }
        }
        Message::PickWindow(id) => {
            if let Some(t) = &panel.toplevels {
                t.activate_window(id);
            }
            panel.strip = None;
            panel.strip_hover = None;
            return refresh_dock(panel, false);
        }
        Message::CloseWindow(id) => {
            if let Some(t) = &panel.toplevels {
                t.close_windows(&[id]);
            }
        }
        _ => {}
    }
    Task::none()
}

/// Menu demo length from KINDLING_BAR_DEMO or kindling.demo=N on the kernel
/// command line (seconds per menu).
fn demo_seconds() -> Option<u32> {
    if let Some(n) = std::env::var("KINDLING_BAR_DEMO").ok().and_then(|v| v.parse().ok()) {
        return Some(n);
    }
    let cmdline = std::fs::read_to_string("/proc/cmdline").ok()?;
    cmdline.split_whitespace().find_map(|w| w.strip_prefix("kindling.demo=")?.parse().ok())
}

/// Grows the bar surface to make room for an open dropdown, or shrinks it back.
fn resize_bar(panel: &Panel) -> Task<Message> {
    let scale = panel.size_mode.scale();
    let height = if panel.dropdown.is_some() { BAR_OPEN_HEIGHT } else { kindling::shell::MENU_BAR };
    Task::done(Message::SizeChange((0, (height * scale).round() as u32)))
}

/// The bar takes the keyboard while one of its menus is open (so Escape
/// closes it, as in the app menu) or the password prompt is.
fn keyboard(panel: &Panel) -> Task<Message> {
    let open = panel.prompt.is_some() || panel.dropdown.is_some();
    let mode = if open { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None };
    Task::done(Message::KeyboardInteractivityChange(mode))
}

/// Open a dropdown (or none), tidying up after the one that closes: the
/// password prompt, a pairing question, looking for Bluetooth devices, a
/// power item waiting to be confirmed.
fn set_dropdown(panel: &mut Panel, next: Option<Dropdown>) -> Task<Message> {
    let was = panel.dropdown;
    panel.dropdown = next;
    if next.is_some() && next != was {
        panel.menu_entrance = Some(kindling::transform::Entrance::start(kindling::motion::duration::BASE, kindling::motion::Curve::Spring(kindling::motion::Spring::SNAPPY)));
    }
    let mut tasks = vec![resize_bar(panel)];
    if was == next {
        return Task::batch(tasks);
    }
    let adapter = panel.bt.adapter.clone();
    match was {
        Some(Dropdown::Network) => panel.prompt = None,
        Some(Dropdown::Bluetooth) => {
            if panel.question.take().is_some() {
                if let Some(agent) = &panel.agent {
                    agent.answer(false);
                }
            }
            if panel.bt.discovering {
                tasks.push(act(bluetooth::set_discovering(adapter.clone(), false)));
            }
            panel.pair_failed = None;
        }
        Some(Dropdown::System) => panel.confirm = None,
        _ => {}
    }
    match next {
        // Opening the Wi-Fi menu looks for networks again.
        Some(Dropdown::Network) => {
            panel.join_failed = None;
            if let Some(radio) = panel.net.wifi.first() {
                tasks.push(act(network::scan(radio.device.clone())));
            }
        }
        Some(Dropdown::Bluetooth) if panel.bt.powered => tasks.push(act(bluetooth::set_discovering(adapter, true))),
        Some(Dropdown::System) => tasks.push(Task::perform(system::allowed(), Message::Allowed)),
        Some(Dropdown::About) => panel.about = system::about(),
        Some(Dropdown::Clock) => panel.month = 0,
        _ => {}
    }
    tasks.push(keyboard(panel));
    Task::batch(tasks)
}

/// Show the password prompt for a network, with the keyboard and the field focused.
fn open_prompt(panel: &mut Panel, device: String, net: network::Network, note: Option<&'static str>) -> Task<Message> {
    if panel.dropdown != Some(Dropdown::Network) {
        // The menu was closed meanwhile: just mark the network.
        panel.join_failed = Some(net.ssid);
        return Task::none();
    }
    panel.prompt = Some(Prompt { device, network: net, password: String::new(), busy: false, note });
    Task::batch([keyboard(panel), iced::widget::operation::focus(iced::widget::Id::new(PASSWORD_FIELD))])
}

/// A month for the clock's calendar, `offset` months from `today`'s: its
/// title, its weeks (Monday first) and today's day if it is in it.
fn month_grid(today: chrono::NaiveDate, offset: i32) -> (String, Vec<[Option<u32>; 7]>, Option<u32>) {
    use chrono::{Datelike, NaiveDate};
    let index = today.year() * 12 + today.month0() as i32 + offset;
    let (year, month) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(today);
    let next = if month == 12 { NaiveDate::from_ymd_opt(year + 1, 1, 1) } else { NaiveDate::from_ymd_opt(year, month + 1, 1) };
    let days = next.map(|n| (n - first).num_days() as u32).unwrap_or(30);
    let lead = first.weekday().num_days_from_monday() as usize;
    let mut weeks = Vec::new();
    let mut week = [None; 7];
    for day in 1..=days {
        let slot = (lead + day as usize - 1) % 7;
        week[slot] = Some(day);
        if slot == 6 {
            weeks.push(week);
            week = [None; 7];
        }
    }
    if week.iter().any(Option::is_some) {
        weeks.push(week);
    }
    let is_this_month = first.year() == today.year() && first.month() == today.month();
    (first.format("%B %Y").to_string(), weeks, is_this_month.then(|| today.day()))
}

/// Fits the popups surface to its cards. With none it goes below everything:
/// an empty surface over a full-screen game would make the compositor copy
/// every frame instead of letting the screen show the game's own (direct
/// scanout).
fn resize_popups(panel: &Panel) -> Task<Message> {
    let scale = panel.size_mode.scale();
    let (w, h) = popups::surface_size(&panel.popups, Look::new(panel.mode, panel.size_mode));
    let layer = if panel.popups.is_empty() { Layer::Background } else { Layer::Overlay };
    Task::batch([
        Task::done(Message::LayerChange(layer)),
        Task::done(Message::SizeChange(((w * scale).round() as u32, (h * scale).round().max(1.0) as u32))),
    ])
}

fn view(panel: &Panel) -> Element<'_, Message> {
    match panel.part {
        Part::Bar => bar(panel),
        Part::Pill => pill(panel),
        Part::Dock => dock(panel),
        Part::Notifications => popups::view(&panel.popups, Look::new(panel.mode, panel.size_mode)),
    }
}

fn pill(panel: &Panel) -> Element<'_, Message> {
    let p = panel.mode.palette();
    let content = row![
        kindling::mark(20.0),
        kindling::styled("Blaze", type_scale::LABEL),
        Space::new().width(Length::Fill),
        icon(Icon::WifiHigh, Weight::Regular, icons::size::SM, p.text.primary),
        icon(Icon::SpeakerHigh, Weight::Regular, icons::size::SM, p.text.primary),
        kindling::styled(panel.now.format("%a %-d %b").to_string(), type_scale::FOOTNOTE).color(p.text.primary),
        kindling::styled(panel.now.format("%H:%M").to_string(), type_scale::LABEL),
    ]
    .spacing(space::MD)
    .align_y(Alignment::Center);

    iced::widget::container(kindling::pill(panel.mode, content).width(Length::Fill).height(Length::Fill))
        .padding([space::XS / 2.0, space::XS])
        .into()
}

fn dock(panel: &Panel) -> Element<'_, Message> {
    let mode = panel.mode;
    // The app menu's button always comes first, apart from the apps.
    let menu_size = panel.menu_size.position;
    let menu = kindling::dock_item(
        mode,
        panel.menu_icon.view(mode, menu_size, Icon::Apps),
        false,
        Message::AppMenu,
        Message::Hover(MENU_BUTTON),
        Message::Unhover(MENU_BUTTON),
    );
    let first = row![menu, Space::new().width(MENU_GAP)].spacing(space::XS).align_y(Alignment::End);
    let items = panel.apps.iter().enumerate().fold(first, |r, (i, app)| {
        let size = panel.dock_sizes.get(i).map_or(kindling::dock_icon::REST, |s| s.position);
        let offset = panel.dock_offsets.get(i).map_or(0.0, |s| s.position);
        let running = panel.running.get(i).copied().unwrap_or(0);
        // Presses are handled here, not by a button, to tell a click (on
        // release) from a drag; right-click opens the item's menu.
        let item = iced::widget::mouse_area(kindling::dock_item_body(mode, app.icon(mode, size), running))
            .on_press(Message::Press(i))
            .on_release(Message::Release)
            .on_right_press(Message::Context(i))
            .on_enter(Message::Hover(i))
            .on_exit(Message::Unhover(i));
        let lift = panel.launching.iter().find(|(k, _)| *k == launch_key(app)).map_or(0.0, |(_, since)| bounce(since.elapsed()));
        r.push(kindling::transform::transform(item).offset(offset, -lift))
    });
    // The row reports the pointer, for dragging; a release anywhere ends it.
    let items = iced::widget::mouse_area(items).on_move(Message::Move).on_release(Message::Release);
    let shelf = iced::widget::container(kindling::dock_shelf(mode, items)).center_x(Length::Fill).height(DOCK_HEIGHT).center_y(DOCK_HEIGHT);
    // The gap under it, inside the surface.
    let gap = panel.dock_margin.max(0) as f32 / panel.size_mode.scale();
    let shelf = iced::widget::column![shelf, Space::new().height(gap)];
    // The tab, while the dock is (or is going) out of the way.
    let hidden = panel.dock_hide.position.clamp(0.0, 1.0);
    let shelf: Element<'_, Message> = if hidden > 0.0 && panel.context.is_none() {
        let color = Color { a: 0.55 * hidden * hidden, ..mode.palette().text.primary };
        let tab = iced::widget::container(Space::new().width(DOCK_TAB_WIDTH).height(DOCK_TAB_HEIGHT)).style(move |_| iced::widget::container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(DOCK_TAB_HEIGHT / 2.0),
            ..Default::default()
        });
        let tab = iced::widget::container(tab).center_x(Length::Fill).padding(iced::Padding { top: DOCK_TAB_TOP, ..iced::Padding::ZERO });
        iced::widget::stack![shelf, tab].into()
    } else {
        shelf.into()
    };

    // Without the menu, the dock sits at the bottom of its surface: for a
    // frame after the menu opens or closes the surface can be the whole
    // screen, and drawn at the top it flashed there.
    // The window previews, over their app's icon.
    if let (None, Some(s)) = (panel.context, &panel.strip) {
        if let Some(app) = panel.apps.get(s.app) {
            let windows: Vec<&toplevels::Toplevel> = panel.windows.iter().filter(|w| app.matches(&w.app_id)).collect();
            if !windows.is_empty() {
                let (strip_w, _) = strip::size(windows.len());
                let width = dock_width(panel.apps.len()).max(strip_w);
                let center = icon_center(panel, s.app, width);
                let previews = strip::view(mode, s, &windows, &panel.pictures, app.icon(mode, 48.0), width, center);
                // The previews take the room over the shelf (as the menu does).
                let previews = iced::widget::container(previews).height(Length::Fill).align_bottom(Length::Fill);
                let dock = iced::widget::container(iced::widget::column![previews, shelf]).width(width).height(Length::Fill);
                return iced::widget::container(dock).center_x(Length::Fill).align_bottom(Length::Fill).into();
            }
        }
    }
    let plain = |shelf| iced::widget::container(shelf).center_x(Length::Fill).align_bottom(Length::Fill).into();
    let Some(i) = panel.context else { return plain(shelf) };
    let Some(app) = panel.apps.get(i) else { return plain(shelf) };
    // The item's menu, above it.
    use kindling::components as k;
    let look = Look::new(mode, panel.size_mode);
    let kept = i < panel.pinned.len();
    let windows: Vec<&toplevels::Toplevel> = panel.windows.iter().filter(|w| app.matches(&w.app_id)).collect();
    let mut entries: Vec<Element<'_, Message>> = Vec::new();
    // Open, or another window: by the app's own "new window" action if it
    // has one, else by starting it again (most apps then open a window).
    if windows.is_empty() {
        entries.push(k::menu_item(look, "Open", None, false, false, Message::OpenFromMenu(i)).into());
    } else if !app.exec.is_empty() || app.actions.iter().any(|a| a.is_new_window()) {
        entries.push(k::menu_item(look, "New window", None, false, false, Message::NewWindow(i)).into());
    }
    for (n, action) in app.actions.iter().enumerate().filter(|(_, a)| !a.is_new_window()) {
        entries.push(k::menu_item(look, &action.name, None, false, false, Message::RunAction(i, n)).into());
    }
    // Its windows, the focused one ticked; at most eight.
    if !windows.is_empty() {
        entries.push(k::menu_separator(look));
        for w in windows.iter().take(DOCK_MENU_WINDOWS) {
            entries.push(k::menu_item(look, &w.title, None, w.activated && !w.minimized, false, Message::FocusWindow(w.id)).into());
        }
    }
    if app.desktop.is_some() || !windows.is_empty() {
        entries.push(k::menu_separator(look));
    }
    if app.desktop.is_some() {
        entries.push(if kept {
            k::menu_item(look, "Remove from dock", None, false, false, Message::Pin(i, false)).into()
        } else {
            k::menu_item(look, "Keep in dock", None, false, false, Message::Pin(i, true)).into()
        });
    }
    if !windows.is_empty() {
        let label = if windows.len() == 1 { "Close window" } else { "Close all windows" };
        entries.push(k::menu_item(look, label, None, false, false, Message::CloseWindows(i)).into());
    }
    // As wide as the menu if the dock is narrower; the dock stays centred.
    let width = dock_width(panel.apps.len()).max(DOCK_MENU_WIDTH);
    let center = icon_center(panel, i, width);
    let left = (center - DOCK_MENU_WIDTH / 2.0).clamp(0.0, (width - DOCK_MENU_WIDTH).max(0.0));
    let p = panel.menu_entrance.map_or(1.0, |e| e.progress());
    let grown = kindling::transform::transform(k::menu(look, entries).width(DOCK_MENU_WIDTH)).scale(0.94 + 0.06 * p).offset(0.0, 6.0 * (1.0 - p));
    let menu = iced::widget::container(grown)
        .padding(iced::Padding { left, ..iced::Padding::ZERO })
        .width(Length::Fill)
        .height(Length::Fill)
        .align_y(Alignment::End);
    // The menu takes what room is left over the shelf, so the shelf is drawn
    // whole even in the frame before the surface has grown for the menu
    // (laid out first, the menu squeezed it there, and the dock flashed).
    let dock = iced::widget::container(iced::widget::column![iced::widget::mouse_area(menu).on_press(Message::CloseContext), shelf]).width(width).height(Length::Fill);
    // While the menu is open the dock covers the whole screen, clear, so a
    // click anywhere else closes the menu (clicks outside a surface never
    // reach it).
    let elsewhere = iced::widget::mouse_area(Space::new().width(Length::Fill).height(Length::Fill)).on_press(Message::CloseContext);
    iced::widget::stack![elsewhere, iced::widget::container(dock).center_x(Length::Fill).align_bottom(Length::Fill)].into()
}

fn bar(panel: &Panel) -> Element<'_, Message> {
    use kindling::components as k;
    use kindling::shell::{self, bar_app_name, bar_icon, bar_item, status_choice, status_header, status_label, status_menu};
    use services::network::Link;

    let look = Look::new(panel.mode, panel.size_mode);
    let open = panel.dropdown;
    let hw = panel.hw;
    let net = &panel.net;
    let demo = panel.demo.is_some();

    let left = row![
        bar_item(look, kindling::accent_mark(16.0), open == Some(Dropdown::System), Message::Open(Dropdown::System)),
        bar_app_name(panel.app_name.as_str()),
    ]
    .spacing(space::XS)
    .align_y(Alignment::Center);

    // Status icons from live state.
    // Off, or on but joined to no network: the same slashed icon.
    let wifi_icon = match net.wifi_strength() {
        Some(s) if net.wifi_enabled => wifi_glyph(s),
        _ => Icon::WifiOff,
    };
    let bt_icon = if !panel.bt.powered {
        Icon::BluetoothOff
    } else if panel.bt.any_connected() {
        Icon::BluetoothConnected
    } else {
        Icon::Bluetooth
    };
    let wired_up = net.wired_up() || (net.wired.is_empty() && hw.ethernet_linked);
    let wired_icon = if wired_up { Icon::Wired } else { Icon::WiredOff };
    let volume = panel.volume_drag.unwrap_or(panel.sound.volume);
    let speaker = if panel.sound.muted || volume < 0.01 {
        Icon::SpeakerMuted
    } else if volume < 0.34 {
        Icon::SpeakerNone
    } else if volume < 0.67 {
        Icon::SpeakerLow
    } else {
        Icon::SpeakerHigh
    };
    let battery = panel.power.battery.as_ref();

    // Status icons, left to right. Bluetooth, wired, Wi-Fi and battery only
    // appear when the machine has them.
    let mut status: Vec<(Dropdown, Icon)> = Vec::new();
    if hw.bluetooth || panel.bt.available || demo {
        status.push((Dropdown::Bluetooth, bt_icon));
    }
    if hw.ethernet || !net.wired.is_empty() || demo {
        status.push((Dropdown::Wired, wired_icon));
    }
    if hw.wifi || !net.wifi.is_empty() || demo {
        status.push((Dropdown::Network, wifi_icon));
    }
    status.push((Dropdown::Sound, speaker));
    if let Some(b) = battery {
        status.push((Dropdown::Battery, battery_glyph(b)));
    }
    status.push((Dropdown::Notifications, if panel.quiet { Icon::DoNotDisturb } else { Icon::Notifications }));

    let mut right = row![].spacing(space::XS).align_y(Alignment::Center);
    // The tray, left of the status icons: the drawer's arrow, then the
    // icons that fit. Right-click an icon for its menu.
    let (shown, tucked) = tray::split(&panel.tray.items, &panel.tray_drawer);
    let tray_key = panel.tray_menu.as_ref().map(|m| m.key.as_str());
    if !tucked.is_empty() {
        right = right.push(bar_icon(look, Icon::ChevronDown, open == Some(Dropdown::TrayDrawer), Message::Open(Dropdown::TrayDrawer)));
    }
    for &i in &shown {
        let item = &panel.tray.items[i];
        let key = item.key();
        let lit = open == Some(Dropdown::Tray) && tray_key == Some(key.as_str());
        let picture = tray_picture(panel, i, icons::size::SM);
        let button = bar_item(look, picture, lit, Message::TrayClick(key.clone()));
        right = right.push(iced::widget::mouse_area(button).on_right_press(Message::TrayOpenMenu(key)));
    }
    for (which, glyph) in &status {
        right = right.push(bar_icon(look, *glyph, open == Some(*which), Message::Open(*which)));
    }
    right = right
        .push(bar_icon(look, Icon::Search, false, Message::Close))
        .push(bar_item(
            look,
            kindling::styled(panel.now.format("%a %-d %b  %H:%M").to_string(), type_scale::LABEL),
            open == Some(Dropdown::Clock),
            Message::Open(Dropdown::Clock),
        ));

    let strip = shell::menu_bar(look, left, right);
    let Some(which) = open else {
        return strip.into();
    };

    let settings_item = |label: &'static str, apps: &'static [&'static str]| -> Element<'_, Message> {
        k::menu_item(look, label, None, false, false, Message::Run(apps)).into()
    };

    let menu: Element<'_, Message> = match which {
        Dropdown::TrayDrawer => {
            let mut items: Vec<Element<'_, Message>> = Vec::new();
            for &i in &tucked {
                let item = &panel.tray.items[i];
                let key = item.key();
                let row = tray_row(look, tray_picture(panel, i, icons::size::SM), item.name(), Message::TrayClick(key.clone()));
                items.push(iced::widget::mouse_area(row).on_right_press(Message::TrayOpenMenu(key)).into());
            }
            items.push(k::menu_separator(look));
            items.push(status_label(look, "Right-click an icon for its menu"));
            let longest = tucked.iter().map(|&i| panel.tray.items[i].name().chars().count()).max().unwrap_or(0).max(32);
            k::menu(look, items).width((longest as f32 * 7.6 + 76.0).clamp(220.0, 400.0)).into()
        }
        Dropdown::Tray => tray_menu(panel, look),
        Dropdown::System => match panel.confirm {
            Some(what) => {
                let (title, words, button) = match what {
                    system::Power::Restart => ("Restart now?", "Open apps will close, and unsaved work is lost.", "Restart"),
                    system::Power::LogOut => ("Log out now?", "Open apps will close, and unsaved work is lost.", "Log out"),
                    _ => ("Shut down now?", "Open apps will close, and unsaved work is lost.", "Shut down"),
                };
                let buttons = row![
                    Space::new().width(Length::Fill),
                    k::button(look, kindling::ButtonKind::Secondary, "Cancel", Message::PowerCancel),
                    k::button(look, kindling::ButtonKind::Primary, button, Message::PowerConfirmed),
                ]
                .spacing(space::XS);
                status_menu(
                    look,
                    vec![
                        status_header(look, title, None),
                        status_label(look, words),
                        iced::widget::container(buttons).padding([space::XS, space::SM]).into(),
                    ],
                )
                .into()
            }
            None => {
                let allowed = panel.allowed.unwrap_or(system::Allowed { sleep: true, restart: true, shut_down: true });
                let power = |label: &'static str, ok: bool, what: system::Power| -> Element<'_, Message> {
                    if ok {
                        k::menu_item(look, label, None, false, false, Message::Power(what)).into()
                    } else {
                        k::menu_item_disabled(look, label, None)
                    }
                };
                k::menu(
                    look,
                    vec![
                        k::menu_item(look, "About Brasa", None, false, false, Message::Open(Dropdown::About)).into(),
                        k::menu_separator(look),
                        k::menu_item(look, "Settings", None, false, false, Message::Run(SETTINGS)).into(),
                        k::menu_separator(look),
                        power("Sleep", allowed.sleep, system::Power::Sleep),
                        power("Restart…", allowed.restart, system::Power::Restart),
                        power("Shut down…", allowed.shut_down, system::Power::ShutDown),
                        k::menu_separator(look),
                        k::menu_item(look, "Lock screen", Some("Super L"), false, false, Message::LockScreen).into(),
                        k::menu_item(look, "Log out…", None, false, false, Message::Power(system::Power::LogOut)).into(),
                    ],
                )
                .width(220)
                .into()
            }
        },
        Dropdown::About => {
            let a = &panel.about;
            let mut title = type_scale::TITLE_3.font();
            title.weight = iced::font::Weight::Semibold;
            let head = iced::widget::column![
                kindling::mark(48.0),
                kindling::styled(a.name.as_str(), type_scale::TITLE_3).font(title),
                kindling::styled(a.version.as_str(), type_scale::FOOTNOTE).color(panel.mode.palette().text.on_glass),
            ]
            .spacing(space::XS)
            .align_x(Alignment::Center)
            .width(Length::Fill);
            let mut items = vec![iced::widget::container(head).padding([space::SM, space::SM]).into(), k::menu_separator(look)];
            for (label, value) in [("Computer name", &a.computer), ("Processor", &a.processor), ("Memory", &a.memory)] {
                if !value.is_empty() {
                    items.push(shell::status_fact(look, label, value.as_str()));
                }
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("More in Settings", SETTINGS));
            status_menu(look, items).into()
        }
        Dropdown::Clock => {
            let (title, weeks, today) = month_grid(panel.now.date_naive(), panel.month);
            let days = ["M", "T", "W", "T", "F", "S", "S"];
            let full_date = panel.now.format("%A %-d %B %Y").to_string();
            let mut font = type_scale::LABEL.font();
            font.weight = iced::font::Weight::Semibold;
            status_menu(
                look,
                vec![
                    iced::widget::container(kindling::styled(full_date, type_scale::LABEL).font(font)).padding([space::XS, space::SM]).into(),
                    shell::calendar(look, title, days, weeks, today, Message::Month(-1), Message::Month(1)),
                    k::menu_separator(look),
                    settings_item("Date and time settings", SETTINGS),
                ],
            )
            .into()
        }
        Dropdown::Wired => {
            let mut items = vec![status_header(look, "Wired network", None)];
            if net.wired.is_empty() {
                items.push(status_label(look, if net.available { "No wired network card" } else { "Network service not running" }));
            }
            let many = net.wired.len() > 1;
            for (i, w) in net.wired.iter().enumerate() {
                let detail = match (w.link, w.carrier) {
                    (Link::Up, _) if w.speed >= 1000 => format!("Connected · {} Gb/s", w.speed / 1000),
                    (Link::Up, _) if w.speed > 0 => format!("Connected · {} Mb/s", w.speed),
                    (Link::Up, _) => "Connected".to_string(),
                    (Link::Connecting, _) => "Connecting…".to_string(),
                    (Link::Down, false) => "Cable unplugged".to_string(),
                    (Link::Down, true) => "Disconnected".to_string(),
                };
                let label = if many { format!("Wired ({})", w.interface) } else { "Wired connection".to_string() };
                let glyph = if w.link == Link::Up { Icon::Wired } else { Icon::WiredOff };
                items.push(status_choice(look, glyph, label, Some(detail), w.link == Link::Up, Message::Wired(i)));
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("Network settings", NETWORK_SETTINGS));
            status_menu(look, items).into()
        }
        Dropdown::Network => {
            let mut items = vec![status_header(look, "Wi-Fi", Some(k::toggle(look, net.wifi_enabled, Message::WifiEnabled).into()))];
            if let Some(p) = &panel.prompt {
                items.push(status_label(look, format!("Enter the password for “{}”.", p.network.ssid)));
                let mut field = k::field(look, "Password", &p.password, Message::Password).secure(true).id(iced::widget::Id::new(PASSWORD_FIELD));
                if !p.busy {
                    field = field.on_submit(Message::PasswordJoin);
                }
                items.push(iced::widget::container(field).padding([space::XS, space::SM]).into());
                if let Some(note) = p.note {
                    items.push(status_label(look, note));
                }
                let buttons = row![
                    Space::new().width(Length::Fill),
                    k::button(look, kindling::ButtonKind::Secondary, "Cancel", Message::PasswordCancel),
                    k::button(look, kindling::ButtonKind::Primary, if p.busy { "Joining…" } else { "Join" }, Message::PasswordJoin),
                ]
                .spacing(space::XS);
                items.push(iced::widget::container(buttons).padding([space::XS, space::SM]).into());
                return placed_menu(panel, &status, which, strip, status_menu(look, items).into());
            }
            if !net.wifi_enabled {
                items.push(status_label(look, "Wi-Fi is off"));
            } else if let Some((r, radio)) = net.wifi.iter().enumerate().next() {
                if radio.networks.is_empty() {
                    items.push(status_label(look, "Looking for networks…"));
                }
                let joining = panel.joining.as_ref().map(|(_, n)| n.ssid.as_str());
                for (n, network) in radio.networks.iter().take(8).enumerate() {
                    let detail = if joining == Some(network.ssid.as_str()) {
                        Some("Connecting…")
                    } else if panel.join_failed.as_deref() == Some(network.ssid.as_str()) {
                        Some("Couldn't join")
                    } else if network.active {
                        Some("Connected")
                    } else if radio.link == Link::Connecting && network.saved {
                        None
                    } else if network.saved {
                        Some("Saved")
                    } else if network.secured {
                        Some("Secured")
                    } else {
                        None
                    };
                    items.push(status_choice(look, wifi_glyph(network.strength), network.ssid.as_str(), detail, network.active, Message::Network(r, n)));
                }
            } else {
                items.push(status_label(look, "No Wi-Fi card"));
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("Network settings", NETWORK_SETTINGS));
            status_menu(look, items).into()
        }
        Dropdown::Sound => {
            let s = &panel.sound;
            let mut items = vec![status_header(look, "Sound", Some(k::toggle(look, !s.muted, |on| Message::Mute(!on)).into()))];
            if !s.available {
                items.push(status_label(look, "No sound output"));
            } else {
                let slider = k::control_slider(look, speaker, volume, Message::Volume);
                items.push(iced::widget::mouse_area(iced::widget::container(slider).padding([0.0, space::SM])).on_release(Message::VolumeRelease).into());
                items.push(status_label(look, "Output"));
                for o in &s.outputs {
                    items.push(status_choice(look, Icon::SpeakerHigh, o.name.as_str(), None::<&str>, o.default, Message::Output(o.id)));
                }
            }
            if !s.inputs.is_empty() {
                items.push(status_label(look, "Input"));
                let mic = panel.input_drag.unwrap_or(if s.input_muted { 0.0 } else { s.input_volume });
                let slider = k::control_slider(look, Icon::Microphone, mic, Message::InputVolume);
                items.push(iced::widget::mouse_area(iced::widget::container(slider).padding([0.0, space::SM])).on_release(Message::InputVolumeRelease).into());
                for i in &s.inputs {
                    items.push(status_choice(look, Icon::Microphone, i.name.as_str(), None::<&str>, i.default, Message::Output(i.id)));
                }
            }
            if let Some(p) = &panel.media.player {
                use services::media::Command as Media;
                items.push(k::menu_separator(look));
                items.push(status_label(look, format!("Playing in {}", p.app)));
                let title = if p.title.is_empty() { p.app.clone() } else { p.title.clone() };
                let artist = (!p.artist.is_empty()).then(|| p.artist.clone());
                items.push(status_choice(look, Icon::SpeakerHigh, title, artist, p.playing, Message::Media(Media::PlayPause)));
                let mut controls = row![].spacing(space::XS);
                if p.can_previous {
                    controls = controls.push(k::button(look, kindling::ButtonKind::Ghost, "Previous", Message::Media(Media::Previous)));
                }
                controls = controls.push(k::button(look, kindling::ButtonKind::Ghost, if p.playing { "Pause" } else { "Play" }, Message::Media(Media::PlayPause)));
                if p.can_next {
                    controls = controls.push(k::button(look, kindling::ButtonKind::Ghost, "Next", Message::Media(Media::Next)));
                }
                items.push(iced::widget::container(controls).padding([space::XS, space::SM]).into());
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("Sound settings", SOUND_SETTINGS));
            status_menu(look, items).into()
        }
        Dropdown::Battery => {
            let mut items = vec![status_header(look, "Battery", None)];
            if let Some(b) = battery {
                items.push(status_label(look, battery_words(b)));
            }
            if let Some(active) = &panel.power.profile {
                items.push(status_label(look, "Power mode"));
                for p in &panel.power.profiles {
                    let (glyph, name) = match p.as_str() {
                        "power-saver" => (Icon::BatteryLow, "Power saver"),
                        "performance" => (Icon::Power, "Performance"),
                        _ => (Icon::BatteryHigh, "Balanced"),
                    };
                    items.push(status_choice(look, glyph, name, None::<&str>, p == active, Message::Profile(p.clone())));
                }
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("Power settings", SETTINGS));
            status_menu(look, items).into()
        }
        Dropdown::Bluetooth => {
            let bt = &panel.bt;
            let mut items = vec![status_header(look, "Bluetooth", Some(k::toggle(look, bt.powered, Message::BluetoothPower).into()))];
            if let Some(q) = &panel.question {
                use bluetooth::Ask;
                let (name, it) = if q.name.is_empty() { ("a device", "the device") } else { (q.name.as_str(), q.name.as_str()) };
                let (words, answer) = match &q.ask {
                    Ask::Confirm(code) => (format!("Pair with {name}? Check that it shows {code:06}."), true),
                    Ask::Allow => (format!("Pair with {name}? It is asking to pair."), true),
                    Ask::TypePasskey(code) => (format!("Type {code:06} on {it}, then press Enter."), false),
                    Ask::TypePin(pin) => (format!("Type {pin} on {it}, then press Enter."), false),
                    Ask::EnterPin => (format!("Enter the PIN for {name}. Older devices often use 0000 or 1234, or the one in their manual."), true),
                    Ask::EnterPasskey => (format!("Enter the code {it} shows."), true),
                };
                items.push(status_label(look, words));
                let typing = matches!(q.ask, Ask::EnterPin | Ask::EnterPasskey);
                if typing {
                    let label = if q.ask == Ask::EnterPin { "PIN" } else { "Code" };
                    let field = k::field(look, label, &panel.pin, Message::BtPin).id(iced::widget::Id::new(PIN_FIELD)).on_submit(Message::PinEnter);
                    items.push(iced::widget::container(field).padding([space::XS, space::SM]).into());
                }
                let pair = if typing { Message::PinEnter } else { Message::Answer(true) };
                let mut buttons = row![Space::new().width(Length::Fill), k::button(look, kindling::ButtonKind::Secondary, "Cancel", Message::Answer(false))].spacing(space::XS);
                if answer {
                    buttons = buttons.push(k::button(look, kindling::ButtonKind::Primary, "Pair", pair));
                }
                items.push(iced::widget::container(buttons).padding([space::XS, space::SM]).into());
                return placed_menu(panel, &status, which, strip, status_menu(look, items).into());
            }
            if !bt.available {
                items.push(status_label(look, "No Bluetooth adapter"));
            } else if !bt.powered {
                items.push(status_label(look, "Bluetooth is off"));
            } else {
                if !bt.devices.is_empty() {
                    items.push(status_label(look, "Devices"));
                }
                for (i, d) in bt.devices.iter().enumerate() {
                    let detail = match (d.connected, d.battery) {
                        (true, Some(b)) => Some(format!("Connected · {b}%")),
                        (true, None) => Some("Connected".to_string()),
                        _ => None,
                    };
                    let glyph = if d.connected { Icon::BluetoothConnected } else { Icon::Bluetooth };
                    items.push(status_choice(look, glyph, d.name.as_str(), detail, d.connected, Message::BluetoothDevice(i)));
                }
                items.push(status_label(look, "Nearby"));
                if bt.nearby.is_empty() {
                    items.push(status_label(look, if bt.discovering { "Looking for devices…" } else { "No devices found" }));
                }
                for (i, d) in bt.nearby.iter().enumerate() {
                    let detail = (panel.pairing.as_deref() == Some(d.path.as_str())).then_some("Pairing…");
                    items.push(status_choice(look, Icon::Bluetooth, d.name.as_str(), detail, false, Message::Pair(i)));
                }
                if let Some(name) = &panel.pair_failed {
                    items.push(status_label(look, format!("Couldn't pair with {name}.")));
                }
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("Bluetooth settings", BLUETOOTH_SETTINGS));
            status_menu(look, items).into()
        }
        Dropdown::Notifications => {
            use kindling::shell::{notice, notification_entry, Notice, NOTIFICATION_ICON};
            let notes = &panel.notes.items;
            let mut items = vec![status_header(look, "Do not disturb", Some(k::toggle(look, panel.quiet, Message::Quiet).into()))];
            if notes.is_empty() {
                items.push(status_label(look, "No notifications"));
            }
            for (i, item) in notes.iter().take(NOTES_SHOWN).enumerate() {
                let picture = match panel.note_icons.get(i) {
                    Some(icon) => icon.view(panel.mode, NOTIFICATION_ICON, Icon::Notifications),
                    None => apps::AppIcon::Missing.view(panel.mode, NOTIFICATION_ICON, Icon::Notifications),
                };
                let content = notice(
                    look,
                    Notice {
                        icon: picture,
                        app: if item.app.is_empty() { "Notification" } else { &item.app },
                        when: popups::when(item.received, panel.now),
                        summary: &item.summary,
                        body: popups::clip_lines(&item.body, 30, 2),
                        actions: Vec::new(),
                        on_close: Message::NoteDismiss(item.id),
                    },
                );
                items.push(notification_entry(look, content, Message::NoteOpen(i)).into());
            }
            if notes.len() > NOTES_SHOWN {
                items.push(status_label(look, format!("{} more", notes.len() - NOTES_SHOWN)));
            }
            if !notes.is_empty() {
                items.push(k::menu_item(look, "Clear all", None, false, false, Message::NotesClear).into());
            }
            items.push(k::menu_separator(look));
            items.push(settings_item("Notification settings", NOTIFICATION_SETTINGS));
            status_menu(look, items).into()
        }
    };

    placed_menu(panel, &status, which, strip, menu)
}

/// The bar with `menu` dropped under its own icon. Distance from the screen's
/// right edge to the icon's right edge: bar padding, the clock, search, then
/// 36 px per icon. The Brasa menu and About hang from the left; the clock's
/// menu from the right edge.
fn placed_menu<'a>(panel: &'a Panel, status: &[(Dropdown, Icon)], which: Dropdown, strip: impl Into<Element<'a, Message>>, menu: Element<'a, Message>) -> Element<'a, Message> {
    // It drops in from its icon (Kindling's menu motion).
    let p = panel.menu_entrance.map_or(1.0, |e| e.progress());
    let menu: Element<'a, Message> = kindling::transform::transform(menu).scale(0.96 + 0.04 * p).offset(0.0, -6.0 * (1.0 - p)).into();
    let placed = match which {
        Dropdown::System | Dropdown::About => iced::widget::container(menu).padding([space::XS, space::XS]).align_left(Length::Fill),
        Dropdown::Clock => iced::widget::container(menu)
            .padding(iced::Padding { top: space::XS, right: space::XS, bottom: 0.0, left: 0.0 })
            .align_right(Length::Fill),
        other => {
            let (shown, _) = tray::split(&panel.tray.items, &panel.tray_drawer);
            let arrow = status.len() + shown.len() + 1;
            let icons_after = match other {
                // Under its icon in the bar, else under the drawer's arrow.
                Dropdown::Tray => {
                    let key = panel.tray_menu.as_ref().map(|m| m.key.as_str());
                    shown.iter().position(|&i| Some(panel.tray.items[i].key().as_str()) == key).map_or(arrow, |p| status.len() + shown.len() - p)
                }
                Dropdown::TrayDrawer => arrow,
                _ => status.len() - status.iter().position(|(d, _)| *d == other).unwrap_or(0),
            } as f32; // this icon's right side onwards, plus search
            let from_right = space::SM + 140.0 + space::XS + icons_after * 36.0;
            iced::widget::container(menu)
                .padding(iced::Padding { top: space::XS, right: from_right, bottom: 0.0, left: 0.0 })
                .align_right(Length::Fill)
        }
    };
    // Clicking anywhere outside the menu closes it.
    let below = iced::widget::mouse_area(iced::widget::container(placed).width(Length::Fill).height(Length::Fill)).on_press(Message::Close);
    iced::widget::column![strip.into(), below].into()
}

/// A tray icon's picture at `size`.
fn tray_picture(panel: &Panel, i: usize, size: f32) -> Element<'_, Message> {
    match panel.tray_icons.get(i) {
        Some(icon) => icon.view(panel.mode, size, Icon::Apps),
        None => apps::AppIcon::Missing.view(panel.mode, size, Icon::Apps),
    }
}

/// Look the tray's pictures up again (new icons, or the mode changed).
fn refresh_tray_icons(panel: &mut Panel) {
    let dark = panel.mode == Mode::Dark;
    panel.tray_icons = panel.tray.items.iter().map(|i| tray::icon(i, dark)).collect();
}

/// A row in the tray drawer: the app's icon and name, lit like a menu row.
fn tray_row<'a>(look: Look, picture: Element<'a, Message>, name: &'a str, on_press: Message) -> Element<'a, Message> {
    use iced::widget::button as btn;
    let mode = look.theme;
    let content = row![picture, kindling::styled(name, type_scale::BODY), Space::new().width(Length::Fill)].spacing(space::SM).align_y(Alignment::Center);
    btn::Button::new(iced::widget::container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(look.row())
        .padding([0.0, space::SM])
        .on_press(on_press)
        .style(move |_theme, status| {
            let p = mode.palette();
            let hot = matches!(status, btn::Status::Hovered | btn::Status::Pressed);
            btn::Style {
                background: Some(iced::Background::Color(if hot { p.accent.fill } else { Color::TRANSPARENT })),
                text_color: if hot { p.accent.on_fill } else { p.text.primary },
                border: iced::border::rounded(kindling::metrics::radius::concentric(kindling::metrics::radius::LG, space::SM)),
                ..btn::Style::default()
            }
        })
        .into()
}

/// A tray icon's menu: the app's own entries, then Brasa's choice of where
/// the icon sits.
fn tray_menu<'a>(panel: &'a Panel, look: Look) -> Element<'a, Message> {
    use kindling::components as k;
    use kindling::shell::status_label;
    use services::tray::{EntryKind, Status};
    let Some(menu) = &panel.tray_menu else { return Space::new().into() };
    let Some(item) = panel.tray.items.iter().find(|i| i.key() == menu.key) else { return Space::new().into() };
    let mut items: Vec<Element<'a, Message>> = vec![status_label(look, item.name())];
    // Sized to its longest label (they don't wrap), and scrolled when
    // taller than the room under the bar.
    let mut longest = item.name().chars().count().max("Move to tray drawer".len());
    let mut rows = 3.0;
    match menu.level() {
        None => items.push(k::menu_item_disabled(look, "Loading…", None)),
        Some((entries, title)) => {
            if let Some(title) = title {
                items.push(k::menu_item(look, "Back", None, false, false, Message::TrayBack).into());
                items.push(status_label(look, title));
            }
            for (i, e) in tray::tidy(entries) {
                let label = e.label.as_str();
                longest = longest.max(label.chars().count());
                rows += if e.kind == EntryKind::Separator { 0.4 } else { 1.0 };
                items.push(match e.kind {
                    EntryKind::Separator => k::menu_separator(look),
                    _ if !e.enabled => k::menu_item_disabled(look, label, None),
                    EntryKind::Submenu => k::menu_item(look, label, None, false, true, Message::TraySub(i)).into(),
                    EntryKind::Check(on) | EntryKind::Radio(on) => k::menu_item(look, label, None, on, false, Message::TrayPick(e.id)).into(),
                    EntryKind::Normal => k::menu_item(look, label, None, false, false, Message::TrayPick(e.id)).into(),
                });
            }
        }
    }
    let key = item.key();
    if panel.tray_drawer.contains(&key) {
        items.push(k::menu_separator(look));
        items.push(k::menu_item(look, "Show in bar", None, false, false, Message::TrayDrawer(key, false)).into());
    } else if item.status == Status::Active {
        items.push(k::menu_separator(look));
        items.push(k::menu_item(look, "Move to tray drawer", None, false, false, Message::TrayDrawer(key, true)).into());
    }
    let width = (longest as f32 * 7.6 + 76.0).clamp(200.0, 400.0);
    let room = BAR_OPEN_HEIGHT - kindling::shell::MENU_BAR - 3.0 * space::SM;
    if rows * look.row() + 2.0 * space::SM > room {
        let list = iced::widget::scrollable(iced::widget::column(items)).height(room - 2.0 * space::SM);
        return k::menu(look, vec![list.into()]).width(width).into();
    }
    k::menu(look, items).width(width).into()
}

fn wifi_glyph(strength: u8) -> Icon {
    match strength {
        67.. => Icon::WifiHigh,
        34..=66 => Icon::WifiMedium,
        _ => Icon::WifiLow,
    }
}

fn battery_glyph(b: &services::power::Battery) -> Icon {
    if b.charging {
        return Icon::BatteryCharging;
    }
    match b.percent {
        90.. => Icon::BatteryFull,
        60..=89 => Icon::BatteryHigh,
        30..=59 => Icon::BatteryMedium,
        10..=29 => Icon::BatteryLow,
        _ => Icon::BatteryEmpty,
    }
}

/// "80% · 2 h 10 min left", "Charging · 45 min to full", "Fully charged".
fn battery_words(b: &services::power::Battery) -> String {
    let time = |m: u32| if m >= 60 { format!("{} h {} min", m / 60, m % 60) } else { format!("{m} min") };
    match (b.full, b.charging, b.minutes_left) {
        (true, _, _) => "Fully charged".to_string(),
        (_, true, Some(m)) => format!("{}% · charging, {} to full", b.percent, time(m)),
        (_, true, None) => format!("{}% · charging", b.percent),
        (_, false, Some(m)) => format!("{}% · {} left", b.percent, time(m)),
        (_, false, None) => format!("{}%", b.percent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_reads_naturally() {
        let b = |percent, charging, full, minutes_left| services::power::Battery { percent, charging, full, minutes_left };
        assert_eq!(battery_words(&b(80, false, false, Some(130))), "80% · 2 h 10 min left");
        assert_eq!(battery_words(&b(40, true, false, Some(45))), "40% · charging, 45 min to full");
        assert_eq!(battery_words(&b(100, false, true, None)), "Fully charged");
        assert_eq!(battery_glyph(&b(5, false, false, None)), Icon::BatteryEmpty);
        assert_eq!(battery_glyph(&b(50, true, false, None)), Icon::BatteryCharging);
    }

    #[test]
    fn calendar_months_start_on_monday() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        let (title, weeks, day) = month_grid(today, 0);
        assert_eq!(title, "December 2026");
        assert_eq!(day, Some(12));
        // 1 December 2026 is a Tuesday.
        assert_eq!(weeks[0], [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]);
        assert_eq!(weeks.last().unwrap()[3], Some(31));
        let (title, weeks, day) = month_grid(today, 2);
        assert_eq!((title.as_str(), day), ("February 2027", None));
        assert_eq!(weeks.iter().flatten().flatten().count(), 28);
        assert_eq!(month_grid(today, -12).0, "December 2025");
    }

    #[test]
    fn starting_icons_hop() {
        assert_eq!(bounce(Duration::ZERO), 0.0);
        assert!((bounce(Duration::from_millis(350)) - 14.0).abs() < 0.01);
        assert!(bounce(Duration::from_millis(700)) < 0.01);
        assert!(bounce(Duration::from_millis(6350)) <= 8.0);
    }

    #[test]
    fn wifi_bars_follow_strength() {
        assert_eq!(wifi_glyph(90), Icon::WifiHigh);
        assert_eq!(wifi_glyph(50), Icon::WifiMedium);
        assert_eq!(wifi_glyph(10), Icon::WifiLow);
    }
}
