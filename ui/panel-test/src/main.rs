//! Throwaway test panel for Kindling: a glass status pill (top) and dock (bottom)
//! as layer-shell surfaces. It runs on any compositor with wlr-layer-shell,
//! including KDE Plasma, so iced can be tried before Brasa's compositor exists.
//!
//! Usage: kindling-panel-test bar | dock | pill
//!        bar: the Blaze/Forge menu bar; pill: the Spark/couch status pill
//! Env:   KINDLING_FONT   path to a .ttf/.otf to use as the UI font (optional)
//!        KINDLING_FONT_FAMILY  its family name (default "Inter")
//!        KINDLING_DOCK_MARGIN  gap under the dock in px (default 12)
//!        KINDLING_MODE  "dark" (default) or "light"
//!        KINDLING_SIZE  "desk" (default), "handheld" or "couch"
//!        KINDLING_DISPLAY_FONT  path to Space Grotesk, for titles (optional)
//!        KINDLING_BAR_DEMO  seconds per menu: the bar opens each of its menus in
//!                           turn and shows every status icon, for screenshots.
//!                           Also read from the kernel command line as
//!                           kindling.demo=N, so the test VM can turn it on.

use std::process::Command;
use std::time::Duration;

use chrono::{DateTime, Local};
use iced::widget::{row, Space};
use iced::{Alignment, Color, Element, Font, Length, Task, Theme};
use iced_layershell::application;
use iced_layershell::reexport::{Anchor, KeyboardInteractivity, Layer};
use iced_layershell::settings::{LayerShellSettings, Settings, StartMode};
use iced_layershell::to_layer_message;
use kindling::metrics::{text as type_scale, UI_FAMILY};
use kindling::icons::{self, Weight};
use kindling::{icon, space, Icon, Mode, SizeMode};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Bar,
    Pill,
    Dock,
}

/// Which dropdown hangs off the menu bar.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Dropdown {
    System,
    Bluetooth,
    Wired,
    Network,
    Sound,
    Notifications,
}

/// Height of the bar surface while a dropdown is open (bar plus dropdown room).
const BAR_OPEN_HEIGHT: f32 = 340.0;

mod apps;
mod hardware;
mod toplevels;

use apps::App;

struct Panel {
    part: Part,
    mode: Mode,
    size_mode: SizeMode,
    now: DateTime<Local>,
    /// The pinned apps; `apps` adds the unpinned ones that have windows.
    pinned: Vec<App>,
    apps: Vec<App>,
    running: Vec<bool>,
    /// The compositor's window list, when it has one (Brasa's does).
    toplevels: Option<std::sync::Arc<toplevels::Toplevels>>,
    hovered: Option<usize>,
    dropdown: Option<Dropdown>,
    wifi: bool,
    bluetooth: bool,
    quiet: bool,
    volume: f32,
    network: usize,
    output: usize,
    hw: hardware::Hardware,
    /// Menu demo: seconds per menu, and seconds counted so far.
    demo: Option<u32>,
    demo_clock: u32,
}

#[to_layer_message]
#[derive(Debug, Clone)]
enum Message {
    Tick,
    Launch(usize),
    Hover(usize),
    Unhover(usize),
    Open(Dropdown),
    Close,
    Run(&'static str),
    Wifi(bool),
    Bluetooth(bool),
    Quiet(bool),
    Volume(f32),
    Network(usize),
    Output(usize),
}

fn main() -> Result<(), iced_layershell::Error> {
    let part = match std::env::args().nth(1).as_deref() {
        Some("bar") => Part::Bar,
        Some("pill") => Part::Pill,
        Some("dock") => Part::Dock,
        _ => {
            eprintln!("usage: kindling-panel-test bar | dock | pill");
            std::process::exit(2);
        }
    };

    let mode = match std::env::var("KINDLING_MODE").as_deref() {
        Ok("light") => Mode::Light,
        _ => Mode::Dark,
    };

    let size_mode = match std::env::var("KINDLING_SIZE").as_deref() {
        Ok("handheld") => SizeMode::Handheld,
        Ok("couch") => SizeMode::Couch,
        _ => SizeMode::Desk,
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
            size: Some((px(dock_width), px(100.0))),
            margin: (0, 0, dock_margin, 0),
            exclusive_zone: 0,
            keyboard_interactivity: KeyboardInteractivity::None,
            start_mode: StartMode::Active,
            ..LayerShellSettings::default()
        },
    };

    let mut settings = Settings {
        layer_settings,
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

    application(
        move || {
            let running = apps::running(&dock_apps);
            let toplevels = if part == Part::Dock { toplevels::Toplevels::connect().map(std::sync::Arc::new) } else { None };
            Panel {
                part,
                mode,
                size_mode,
                now: Local::now(),
                pinned: dock_apps.clone(),
                apps: dock_apps.clone(),
                running,
                toplevels,
                hovered: None,
                dropdown: None,
                wifi: true,
                bluetooth: true,
                quiet: false,
                volume: 0.6,
                network: 0,
                output: 0,
                hw: hardware::detect(),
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
        let every = if state.part == Part::Dock && state.toplevels.is_some() { Duration::from_millis(300) } else { Duration::from_secs(1) };
        iced::time::every(every).map(|_| Message::Tick)
    })
    .settings(settings)
    .run()
}

/// Width of the dock surface for a number of apps (desk px).
fn dock_width(n: usize) -> f32 {
    let n = n.max(1) as f32;
    n * kindling::dock_icon::HOVER + (n - 1.0) * space::XS + 2.0 * space::MD + 2.0 + 2.0 * space::XL
}

/// Layer-shell namespace: `kindling-*` asks Brasa's compositor for the glass blur.
fn namespace() -> String {
    let part = std::env::args().nth(1).unwrap_or_default();
    format!("kindling-{part}")
}

fn update(panel: &mut Panel, message: Message) -> Task<Message> {
    match message {
        Message::Tick => {
            panel.now = Local::now();
            if panel.part == Part::Bar {
                panel.hw = hardware::detect();
                if let Some(every) = panel.demo {
                    // Show every status icon, whatever the hardware.
                    panel.hw = hardware::Hardware { wifi: true, bluetooth: true, ethernet: true, ethernet_linked: true };
                    panel.demo_clock += 1;
                    if panel.demo_clock % every.max(1) == 0 {
                        const ORDER: [Option<Dropdown>; 7] = [
                            None,
                            Some(Dropdown::System),
                            Some(Dropdown::Bluetooth),
                            Some(Dropdown::Wired),
                            Some(Dropdown::Network),
                            Some(Dropdown::Sound),
                            Some(Dropdown::Notifications),
                        ];
                        let at = ORDER.iter().position(|d| *d == panel.dropdown).unwrap_or(0);
                        panel.dropdown = ORDER[(at + 1) % ORDER.len()];
                        return resize_bar(panel);
                    }
                }
            }
            if panel.part == Part::Dock {
                match &panel.toplevels {
                    Some(t) => {
                        let (apps, running) = apps::with_windows(&panel.pinned, &t.list());
                        let resize = apps.len() != panel.apps.len();
                        panel.apps = apps;
                        panel.running = running;
                        if resize {
                            let scale = panel.size_mode.scale();
                            let w = (dock_width(panel.apps.len()) * scale).round() as u32;
                            return Task::done(Message::SizeChange((w, (100.0 * scale).round() as u32)));
                        }
                    }
                    None => panel.running = apps::running(&panel.apps),
                }
            }
        }
        Message::Launch(i) => {
            if let Some(app) = panel.apps.get(i) {
                // A running app comes to the front (or back from minimised);
                // otherwise it starts.
                if panel.toplevels.as_ref().is_some_and(|t| t.activate(|id| app.matches(id))) {
                    return Task::none();
                }
                if let Some((cmd, args)) = app.exec.split_first() {
                    if let Err(e) = Command::new(cmd).args(args).spawn() {
                        eprintln!("kindling: could not start {cmd}: {e}");
                    }
                }
            }
        }
        Message::Open(which) => {
            let opening = panel.dropdown != Some(which);
            panel.dropdown = if opening { Some(which) } else { None };
            return resize_bar(panel);
        }
        Message::Close => {
            panel.dropdown = None;
            return resize_bar(panel);
        }
        Message::Run(cmd) => {
            panel.dropdown = None;
            if let Err(e) = Command::new(cmd).spawn() {
                eprintln!("kindling: could not start {cmd}: {e}");
            }
            return resize_bar(panel);
        }
        Message::Wifi(v) => panel.wifi = v,
        Message::Bluetooth(v) => panel.bluetooth = v,
        Message::Quiet(v) => panel.quiet = v,
        Message::Volume(v) => panel.volume = v,
        Message::Network(i) => panel.network = i,
        Message::Output(i) => panel.output = i,
        Message::Hover(i) => panel.hovered = Some(i),
        Message::Unhover(i) => {
            if panel.hovered == Some(i) {
                panel.hovered = None;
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

fn view(panel: &Panel) -> Element<'_, Message> {
    match panel.part {
        Part::Bar => bar(panel),
        Part::Pill => pill(panel),
        Part::Dock => dock(panel),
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
    let items = panel.apps.iter().enumerate().fold(row![].spacing(space::XS).align_y(Alignment::End), |r, (i, app)| {
        let size = if panel.hovered == Some(i) { kindling::dock_icon::HOVER } else { kindling::dock_icon::REST };
        let running = panel.running.get(i).copied().unwrap_or(false);
        r.push(kindling::dock_item(mode, app.icon(mode, size), running, Message::Launch(i), Message::Hover(i), Message::Unhover(i)))
    });

    iced::widget::container(kindling::dock_shelf(mode, items))
        .center(Length::Fill)
        .into()
}

fn bar(panel: &Panel) -> Element<'_, Message> {
    use kindling::components as k;
    use kindling::shell::{self, bar_app_name, bar_icon, bar_item, status_choice, status_header, status_label, status_menu};
    use kindling::Look;

    let look = Look::new(panel.mode, panel.size_mode);
    let open = panel.dropdown;
    let hw = panel.hw;

    let left = row![
        bar_item(look, kindling::mark(16.0), open == Some(Dropdown::System), Message::Open(Dropdown::System)),
        bar_item(look, bar_app_name("Desktop"), false, Message::Close),
    ]
    .spacing(space::XS)
    .align_y(Alignment::Center);

    let wifi_icon = if panel.wifi { Icon::WifiHigh } else { Icon::WifiOff };
    let bt_icon = if panel.bluetooth { Icon::Bluetooth } else { Icon::BluetoothOff };
    let wired_icon = if hw.ethernet_linked { Icon::Wired } else { Icon::WiredOff };
    let speaker = if panel.volume < 0.01 { Icon::SpeakerMuted } else if panel.volume < 0.5 { Icon::SpeakerLow } else { Icon::SpeakerHigh };

    // Status icons, left to right. Bluetooth, wired and Wi-Fi only appear when
    // the machine has that hardware.
    let mut status: Vec<(Dropdown, Icon)> = Vec::new();
    if hw.bluetooth {
        status.push((Dropdown::Bluetooth, bt_icon));
    }
    if hw.ethernet {
        status.push((Dropdown::Wired, wired_icon));
    }
    if hw.wifi {
        status.push((Dropdown::Network, wifi_icon));
    }
    status.push((Dropdown::Sound, speaker));
    status.push((Dropdown::Notifications, Icon::Notifications));

    let mut right = row![].spacing(space::XS).align_y(Alignment::Center);
    for (which, glyph) in &status {
        right = right.push(bar_icon(look, *glyph, open == Some(*which), Message::Open(*which)));
    }
    right = right
        .push(bar_icon(look, Icon::Search, false, Message::Close))
        .push(bar_item(look, kindling::styled(panel.now.format("%a %-d %b  %H:%M").to_string(), type_scale::LABEL), false, Message::Close));

    let strip = shell::menu_bar(look, left, right);
    let Some(which) = open else {
        return strip.into();
    };

    // Placeholder data: the test panel shows the menus' layout, not live
    // NetworkManager, PipeWire or BlueZ state (the wired link state is real).
    let menu: Element<'_, Message> = match which {
        Dropdown::System => k::menu(
            look,
            vec![
                k::menu_item(look, "About Brasa", None, false, false, Message::Close).into(),
                k::menu_separator(look),
                k::menu_item(look, "Settings", Some("Super ,"), false, false, Message::Run("systemsettings")).into(),
                k::menu_separator(look),
                k::menu_item(look, "Sleep", None, false, false, Message::Close).into(),
                k::menu_item(look, "Restart", None, false, false, Message::Close).into(),
                k::menu_item(look, "Shut down", None, false, false, Message::Close).into(),
                k::menu_separator(look),
                k::menu_item(look, "Lock screen", Some("Super L"), false, false, Message::Close).into(),
                k::menu_item(look, "Log out", None, false, false, Message::Close).into(),
            ],
        )
        .width(220)
        .into(),
        Dropdown::Wired => status_menu(
            look,
            vec![
                status_header(look, "Wired network", None),
                status_choice(
                    look,
                    wired_icon,
                    "Wired connection",
                    Some(if hw.ethernet_linked { "Connected" } else { "Cable unplugged" }),
                    hw.ethernet_linked,
                    Message::Close,
                )
                .into(),
                k::menu_separator(look),
                k::menu_item(look, "Network settings", None, false, false, Message::Run("systemsettings")).into(),
            ],
        )
        .into(),
        Dropdown::Network => status_menu(
            look,
            vec![
                status_header(look, "Wi-Fi", Some(k::toggle(look, panel.wifi, Message::Wifi).into())),
                status_choice(look, Icon::WifiHigh, "Home network", None, panel.network == 0, Message::Network(0)).into(),
                status_choice(look, Icon::WifiMedium, "Home network 5G", None, panel.network == 1, Message::Network(1)).into(),
                status_choice(look, Icon::WifiLow, "Guest", None, panel.network == 2, Message::Network(2)).into(),
                k::menu_separator(look),
                k::menu_item(look, "Network settings", None, false, false, Message::Run("systemsettings")).into(),
            ],
        )
        .into(),
        Dropdown::Sound => status_menu(
            look,
            vec![
                status_header(look, "Sound", None),
                iced::widget::container(k::control_slider(look, speaker, panel.volume, Message::Volume)).padding([0.0, space::SM]).into(),
                status_label(look, "Output"),
                status_choice(look, Icon::SpeakerHigh, "Speakers", None, panel.output == 0, Message::Output(0)).into(),
                status_choice(look, Icon::SpeakerHigh, "Headphones", None, panel.output == 1, Message::Output(1)).into(),
                status_choice(look, Icon::SpeakerHigh, "Monitor (HDMI)", None, panel.output == 2, Message::Output(2)).into(),
                k::menu_separator(look),
                k::menu_item(look, "Sound settings", None, false, false, Message::Run("systemsettings")).into(),
            ],
        )
        .into(),
        Dropdown::Bluetooth => status_menu(
            look,
            vec![
                status_header(look, "Bluetooth", Some(k::toggle(look, panel.bluetooth, Message::Bluetooth).into())),
                status_label(look, "Devices"),
                status_choice(look, Icon::Bluetooth, "Headphones", Some("Connected"), true, Message::Close).into(),
                status_choice(look, Icon::Bluetooth, "Keyboard", None, false, Message::Close).into(),
                k::menu_separator(look),
                k::menu_item(look, "Bluetooth settings", None, false, false, Message::Run("systemsettings")).into(),
            ],
        )
        .into(),
        Dropdown::Notifications => status_menu(
            look,
            vec![
                status_header(look, "Do not disturb", Some(k::toggle(look, panel.quiet, Message::Quiet).into())),
                status_label(look, "No new notifications"),
                k::menu_separator(look),
                k::menu_item(look, "Notification settings", None, false, false, Message::Run("systemsettings")).into(),
            ],
        )
        .into(),
    };

    // Drop each menu under its own icon. Distance from the screen's right edge to
    // the icon's right edge: bar padding, the clock, search, then 36 px per icon.
    let placed = match which {
        Dropdown::System => iced::widget::container(menu).padding([space::XS, space::XS]).align_left(Length::Fill),
        other => {
            let index = status.iter().position(|(d, _)| *d == other).unwrap_or(0);
            let icons_after = (status.len() - index) as f32; // this icon's right side onwards, plus search
            let from_right = space::SM + 140.0 + space::XS + icons_after * 36.0;
            iced::widget::container(menu)
                .padding(iced::Padding { top: space::XS, right: from_right, bottom: 0.0, left: 0.0 })
                .align_right(Length::Fill)
        }
    };
    // Clicking anywhere outside the menu closes it.
    let below = iced::widget::mouse_area(iced::widget::container(placed).width(Length::Fill).height(Length::Fill)).on_press(Message::Close);
    iced::widget::column![strip, below].into()
}
