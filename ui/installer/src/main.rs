//! The Brasa installer. One installer for every edition: pick Blaze, Forge or
//! both, a disk, an account and a time zone, review, install.
//!
//! On the installer ISO it really installs. Anywhere else it runs in practice
//! mode (see run.rs). For automated VM tests, `brasa.autoinstall=1` on the kernel
//! command line installs straight away, but only onto a disk whose serial is
//! `brasa-test-disk`, which only the test VM has.

mod net;
mod plan;
mod probe;
mod run;
mod shrink;

use iced::widget::{column, container, progress_bar, row, scrollable, Space};
use iced::{border, Alignment, Background, Color, Element, Font, Length, Task, Theme};
use kindling::components::{self as k};
use kindling::metrics::{text as ts, UI_FAMILY};
use kindling::{space, ButtonKind, Look, Mode, SizeMode};

use plan::{Choices, Target};
use probe::{human, Disk, GIB, MIN_INSTALL};

const TEST_DISK_SERIAL: &str = "brasa-test-disk";

const LANGUAGES: [(&str, &str); 10] = [
    ("English (United States)", "en_US.UTF-8"),
    ("English (United Kingdom)", "en_GB.UTF-8"),
    ("Deutsch", "de_DE.UTF-8"),
    ("Español", "es_ES.UTF-8"),
    ("Français", "fr_FR.UTF-8"),
    ("Italiano", "it_IT.UTF-8"),
    ("Nederlands", "nl_NL.UTF-8"),
    ("Polski", "pl_PL.UTF-8"),
    ("Português (Brasil)", "pt_BR.UTF-8"),
    ("Svenska", "sv_SE.UTF-8"),
];

const KEYBOARDS: [(&str, &str); 12] = [
    ("English (US)", "us"),
    ("English (UK)", "gb"),
    ("German", "de"),
    ("Spanish", "es"),
    ("French", "fr"),
    ("Italian", "it"),
    ("Dutch", "nl"),
    ("Polish", "pl"),
    ("Portuguese (Brazil)", "br"),
    ("Swedish", "se"),
    ("Swiss", "ch"),
    ("Canadian French", "ca"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Screen {
    Welcome,
    Network,
    Edition,
    Disk,
    Account,
    TimeZone,
    Review,
    Install,
}

const SCREENS: [(Screen, &str); 8] = [
    (Screen::Welcome, "Welcome"),
    (Screen::Network, "Network"),
    (Screen::Edition, "Edition"),
    (Screen::Disk, "Disk"),
    (Screen::Account, "Account"),
    (Screen::TimeZone, "Time zone"),
    (Screen::Review, "Review"),
    (Screen::Install, "Install"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Erase,
    FreeSpace(usize),
    Alongside(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Progress {
    NotStarted,
    Running,
    Done,
    Failed,
}

struct Installer {
    look: Look,
    practice: bool,
    /// Automated VM test: restart by itself when done.
    auto: bool,
    screen: Screen,
    language: usize,
    keyboard: usize,
    gaming: bool,
    dev: bool,
    hardware: probe::Hardware,
    disks: Result<Vec<Disk>, String>,
    disk: Option<usize>,
    method: Option<Method>,
    /// Smallest size the chosen partition may shrink to, or why it can't.
    shrink_limit: Option<Result<u64, String>>,
    /// Space given to Brasa when installing alongside.
    brasa_size: f32,
    encrypt: bool,
    passphrase: String,
    passphrase_again: String,
    username: String,
    password: String,
    password_again: String,
    hostname: String,
    zones: Vec<String>,
    zone_filter: String,
    zone: String,
    confirmed: bool,
    error: Option<String>,
    online: bool,
    wifi_hw: bool,
    networks: Vec<net::Network>,
    scanning: bool,
    net_pick: Option<usize>,
    wifi_password: String,
    connecting: bool,
    wifi_used: bool,
    progress: Progress,
    step: usize,
    steps_total: usize,
    step_label: String,
    log: Vec<String>,
}

#[derive(Debug, Clone)]
enum Message {
    Go(Screen),
    Next,
    Back,
    Language(usize),
    Keyboard(usize),
    Edition(bool, bool),
    Gaming(bool),
    Dev(bool),
    PickDisk(usize),
    PickMethod(Method),
    ShrinkLimit(Result<u64, String>),
    BrasaSize(f32),
    Encrypt(bool),
    Passphrase(String),
    PassphraseAgain(String),
    Username(String),
    Password(String),
    PasswordAgain(String),
    Hostname(String),
    ZoneFilter(String),
    Zone(String),
    Confirm(bool),
    CheckedOnline(bool, bool),
    Recheck,
    Rescan,
    Scanned(Result<Vec<net::Network>, String>),
    PickNetwork(usize),
    WifiPassword(String),
    Connect,
    Connected(Result<(), String>),
    Install,
    Run(run::Event),
    Restart,
}

fn main() -> iced::Result {
    let mut app = iced::application(Installer::new, Installer::update, Installer::view)
        .title("Install Brasa")
        .window_size((1100.0, 720.0))
        .theme(|_: &Installer| Theme::Dark)
        .default_font(Font::with_name(UI_FAMILY));
    for var in ["KINDLING_FONT", "KINDLING_DISPLAY_FONT"] {
        if let Ok(path) = std::env::var(var) {
            if let Ok(bytes) = std::fs::read(&path) {
                app = app.font(bytes);
            }
        }
    }
    app.run()
}

fn time_zones() -> Vec<String> {
    let mut zones = vec!["UTC".to_string()];
    for root in ["/etc/zoneinfo", "/usr/share/zoneinfo"] {
        let Ok(regions) = std::fs::read_dir(root) else { continue };
        for region in regions.flatten() {
            let name = region.file_name().to_string_lossy().to_string();
            if !["Africa", "America", "Antarctica", "Asia", "Atlantic", "Australia", "Europe", "Indian", "Pacific"].contains(&name.as_str()) {
                continue;
            }
            if let Ok(cities) = std::fs::read_dir(region.path()) {
                for city in cities.flatten() {
                    if city.path().is_file() {
                        zones.push(format!("{name}/{}", city.file_name().to_string_lossy()));
                    }
                }
            }
        }
        if zones.len() > 1 {
            break;
        }
    }
    zones.sort();
    zones.dedup();
    zones
}

/// `brasa.autoinstall=1` (plain) or `brasa.autoinstall=encrypt` on the kernel command line.
fn autoinstall_requested() -> Option<&'static str> {
    let cmdline = std::fs::read_to_string("/proc/cmdline").unwrap_or_default();
    cmdline.split_whitespace().find_map(|w| match w {
        "brasa.autoinstall=1" => Some("plain"),
        "brasa.autoinstall=encrypt" => Some("encrypt"),
        _ => None,
    })
}

/// The test passphrase for encrypted VM installs (typed at boot by the test).
const TEST_PASSPHRASE: &str = "brasa-test-pass";

impl Installer {
    fn new() -> (Self, Task<Message>) {
        let disks = probe::disks();
        let mut me = Installer {
            look: Look::new(Mode::Dark, SizeMode::Desk),
            practice: !run::on_installer_iso(),
            auto: false,
            screen: Screen::Welcome,
            language: 0,
            keyboard: 0,
            gaming: true,
            dev: false,
            hardware: probe::hardware(),
            disks,
            disk: None,
            method: None,
            shrink_limit: None,
            brasa_size: 0.0,
            encrypt: false,
            passphrase: String::new(),
            passphrase_again: String::new(),
            username: String::new(),
            password: String::new(),
            password_again: String::new(),
            hostname: "brasa".into(),
            zones: time_zones(),
            zone_filter: String::new(),
            zone: "UTC".into(),
            confirmed: false,
            error: None,
            online: false,
            wifi_hw: false,
            networks: Vec::new(),
            scanning: false,
            net_pick: None,
            wifi_password: String::new(),
            connecting: false,
            wifi_used: false,
            progress: Progress::NotStarted,
            step: 0,
            steps_total: 0,
            step_label: String::new(),
            log: Vec::new(),
        };
        // Automated VM test: install the plain desktop onto the test disk only.
        if let Some(mode) = autoinstall_requested() {
            let test = me.targets().iter().position(|d| d.serial == TEST_DISK_SERIAL);
            if let Some(i) = test {
                me.disk = Some(i);
                me.method = Some(Method::Erase);
                me.gaming = false;
                me.username = "brasa".into();
                me.password = "brasa".into();
                me.password_again = "brasa".into();
                me.confirmed = true;
                me.auto = true;
                if mode == "encrypt" {
                    me.encrypt = true;
                    me.passphrase = TEST_PASSPHRASE.into();
                    me.passphrase_again = TEST_PASSPHRASE.into();
                }
                return (me, Task::done(Message::Install));
            }
        }
        (me, Task::none())
    }

    /// Disks offered as targets (never the installer's own USB stick).
    fn targets(&self) -> Vec<Disk> {
        self.disks.as_ref().map(|d| d.iter().filter(|d| !d.is_boot_medium).cloned().collect()).unwrap_or_default()
    }

    fn chosen_disk(&self) -> Option<Disk> {
        self.disk.and_then(|i| self.targets().get(i).cloned())
    }

    fn target(&self) -> Result<Target, String> {
        let disk = self.chosen_disk().ok_or("Choose a disk.")?;
        match self.method.ok_or("Choose how to install on this disk.")? {
            Method::Erase => Ok(Target::Erase { disk }),
            Method::FreeSpace(g) => {
                let gap = disk.free_space().get(g).cloned().ok_or("That free space is no longer there.")?;
                Ok(Target::FreeSpace { disk, gap })
            }
            Method::Alongside(p) => {
                let partition = disk.partitions.get(p).cloned().ok_or("That partition is no longer there.")?;
                match &self.shrink_limit {
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(e.clone()),
                    None => return Err("Still checking that partition…".into()),
                }
                let new_size = partition.size.saturating_sub(self.brasa_size as u64);
                Ok(Target::Alongside { disk, partition, new_size })
            }
        }
    }

    fn choices(&self) -> Result<Choices, String> {
        Ok(Choices {
            gaming: self.gaming,
            dev: self.dev,
            target: self.target()?,
            encrypt: self.encrypt.then(|| self.passphrase.clone()),
            username: self.username.trim().to_string(),
            password: self.password.clone(),
            hostname: self.hostname.trim().to_string(),
            timezone: self.zone.clone(),
            locale: LANGUAGES[self.language].1.to_string(),
            keyboard: KEYBOARDS[self.keyboard].1.to_string(),
            gpus: self.hardware.gpus.clone(),
            cpu_maker: self.hardware.cpu_maker,
            wifi: self.wifi_used,
            // The automated VM tests install the ISO's own Brasa (it may not be
            // released yet); everyone else gets the newest release.
            source: if autoinstall_requested().is_some() { plan::Source::Local } else { plan::Source::Release },
        })
    }

    /// Checks the current screen before moving on; returns the problem, if any.
    fn check(&self) -> Option<String> {
        match self.screen {
            Screen::Network if !self.online => {
                Some("Connect to the internet first: Brasa downloads the system as it installs.".into())
            }
            Screen::Edition if self.hardware.gpus.iter().any(|g| !g.supported()) => {
                Some("Brasa doesn't include drivers for this graphics card yet, so it can't be installed on this PC.".into())
            }
            Screen::Disk => {
                if let Err(e) = self.target() {
                    return Some(e);
                }
                if self.encrypt {
                    if self.passphrase.len() < 8 {
                        return Some("Use at least 8 characters for the encryption passphrase.".into());
                    }
                    if self.passphrase != self.passphrase_again {
                        return Some("The encryption passphrases don't match.".into());
                    }
                }
                None
            }
            Screen::Account => {
                if let Err(e) = plan::validate_username(self.username.trim()) {
                    return Some(e);
                }
                if self.password.is_empty() {
                    return Some("Enter a password.".into());
                }
                if self.password != self.password_again {
                    return Some("The passwords don't match.".into());
                }
                let host = self.hostname.trim();
                if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    return Some("Use letters, digits and - for the computer's name.".into());
                }
                None
            }
            _ => None,
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Go(s) => {
                if s < self.screen {
                    self.screen = s;
                    self.error = None;
                }
            }
            Message::Next if self.screen == Screen::Welcome => {
                return Task::perform(async { (net::online(), net::has_wifi()) }, |(o, w)| Message::CheckedOnline(o, w));
            }
            Message::Next => {
                self.error = self.check();
                if self.error.is_none() {
                    if let Some(i) = SCREENS.iter().position(|(s, _)| *s == self.screen) {
                        if let Some((next, _)) = SCREENS.get(i + 1) {
                            if *next != Screen::Install {
                                self.screen = *next;
                            }
                        }
                    }
                }
            }
            Message::Back => {
                self.error = None;
                if let Some(i) = SCREENS.iter().position(|(s, _)| *s == self.screen) {
                    if i > 0 {
                        self.screen = SCREENS[i - 1].0;
                    }
                }
            }
            Message::Language(i) => self.language = i,
            Message::Keyboard(i) => self.keyboard = i,
            Message::Edition(gaming, dev) => {
                self.gaming = gaming;
                self.dev = dev;
            }
            Message::Gaming(v) => self.gaming = v,
            Message::Dev(v) => self.dev = v,
            Message::PickDisk(i) => {
                self.disk = Some(i);
                self.method = None;
                self.shrink_limit = None;
                self.confirmed = false;
            }
            Message::PickMethod(m) => {
                self.method = Some(m);
                self.confirmed = false;
                self.shrink_limit = None;
                if let (Method::Alongside(p), Some(disk)) = (m, self.chosen_disk()) {
                    if let Some(part) = disk.partitions.get(p).cloned() {
                        return Task::perform(async move { shrink::smallest_size(&part) }, Message::ShrinkLimit);
                    }
                }
            }
            Message::ShrinkLimit(r) => {
                if let (Ok(keep), Some(Method::Alongside(p)), Some(disk)) = (&r, self.method, self.chosen_disk()) {
                    if let Some(part) = disk.partitions.get(p) {
                        let most = part.size.saturating_sub(*keep);
                        if most < MIN_INSTALL {
                            self.shrink_limit = Some(Err(format!(
                                "Only {} could be freed here; Brasa needs at least {}.",
                                human(most),
                                human(MIN_INSTALL)
                            )));
                            return Task::none();
                        }
                        // Start halfway between the minimum and the most Brasa can have.
                        self.brasa_size = ((MIN_INSTALL + most) / 2) as f32;
                    }
                }
                self.shrink_limit = Some(r);
            }
            Message::BrasaSize(v) => self.brasa_size = v,
            Message::Encrypt(v) => self.encrypt = v,
            Message::Passphrase(v) => self.passphrase = v,
            Message::PassphraseAgain(v) => self.passphrase_again = v,
            Message::Username(v) => self.username = v,
            Message::Password(v) => self.password = v,
            Message::PasswordAgain(v) => self.password_again = v,
            Message::Hostname(v) => self.hostname = v,
            Message::ZoneFilter(v) => self.zone_filter = v,
            Message::Zone(z) => self.zone = z,
            Message::Confirm(v) => self.confirmed = v,
            Message::CheckedOnline(online, wifi) => {
                self.online = online;
                self.wifi_hw = wifi;
                if self.screen == Screen::Welcome {
                    // Wired and online: nothing to set up, go straight on.
                    self.screen = if online { Screen::Edition } else { Screen::Network };
                }
                if !online && wifi && self.networks.is_empty() {
                    return Task::done(Message::Rescan);
                }
            }
            Message::Recheck => {
                return Task::perform(async { (net::online(), net::has_wifi()) }, |(o, w)| Message::CheckedOnline(o, w));
            }
            Message::Rescan => {
                self.scanning = true;
                return Task::perform(async { net::scan() }, Message::Scanned);
            }
            Message::Scanned(r) => {
                self.scanning = false;
                match r {
                    Ok(list) => {
                        self.networks = list;
                        self.net_pick = None;
                    }
                    Err(e) => self.error = Some(format!("Couldn't look for Wi-Fi networks: {e}")),
                }
            }
            Message::PickNetwork(i) => {
                self.net_pick = Some(i);
                self.wifi_password.clear();
                self.error = None;
            }
            Message::WifiPassword(v) => self.wifi_password = v,
            Message::Connect => {
                let Some(net) = self.net_pick.and_then(|i| self.networks.get(i)).cloned() else {
                    self.error = Some("Choose a network.".into());
                    return Task::none();
                };
                if net.secure() && self.wifi_password.len() < 8 {
                    self.error = Some("Wi-Fi passwords are at least 8 characters.".into());
                    return Task::none();
                }
                self.error = None;
                self.connecting = true;
                let practice = self.practice;
                let password = self.wifi_password.clone();
                return Task::perform(
                    async move {
                        if practice {
                            // Practice mode never changes this machine's network settings.
                            std::thread::sleep(std::time::Duration::from_millis(800));
                            Ok(())
                        } else {
                            net::connect(&net, net.secure().then_some(password.as_str()))
                        }
                    },
                    Message::Connected,
                );
            }
            Message::Connected(r) => {
                self.connecting = false;
                match r {
                    Ok(()) => {
                        self.wifi_used = true;
                        self.online = true;
                        self.wifi_password.clear();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            Message::Install => {
                let needs_confirm = !matches!(self.method, Some(Method::FreeSpace(_)));
                if needs_confirm && !self.confirmed {
                    self.error = Some("Tick the box to confirm, then install.".into());
                    return Task::none();
                }
                let plan = match self.choices().and_then(|c| plan::plan(&c)) {
                    Ok(p) => p,
                    Err(e) => {
                        self.error = Some(e);
                        return Task::none();
                    }
                };
                self.error = None;
                self.screen = Screen::Install;
                self.progress = Progress::Running;
                self.steps_total = plan.steps.len();
                return Task::run(run::run(plan, self.practice), Message::Run);
            }
            Message::Run(event) => match event {
                run::Event::Step(i, label) => {
                    self.step = i;
                    self.step_label = label;
                }
                run::Event::Log(line) => {
                    self.log.push(line);
                    if self.log.len() > 400 {
                        self.log.drain(..100);
                    }
                }
                run::Event::Done => {
                    self.progress = Progress::Done;
                    self.step = self.steps_total;
                    if self.auto {
                        return Task::perform(async { std::thread::sleep(std::time::Duration::from_secs(5)) }, |_| Message::Restart);
                    }
                }
                run::Event::Failed(e) => {
                    self.progress = Progress::Failed;
                    self.error = Some(e);
                }
            },
            Message::Restart => {
                if self.practice {
                    return iced::exit();
                }
                let _ = std::process::Command::new("systemctl").arg("reboot").spawn();
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let p = self.look.theme.palette();
        let body = match self.screen {
            Screen::Welcome => self.welcome(),
            Screen::Network => self.network(),
            Screen::Edition => self.edition(),
            Screen::Disk => self.disk_screen(),
            Screen::Account => self.account(),
            Screen::TimeZone => self.time_zone(),
            Screen::Review => self.review(),
            Screen::Install => self.install(),
        };
        let page: Element<'_, Message> = if self.screen == Screen::Welcome {
            body
        } else {
            row![self.sidebar(), container(body).padding([28.0, 36.0]).width(Length::Fill).height(Length::Fill)].into()
        };
        let mut frame = column![];
        if self.practice {
            frame = frame.push(
                container(kindling::styled("Practice mode: nothing will be written to any disk.", ts::FOOTNOTE).color(p.accent.on_fill))
                    .width(Length::Fill)
                    .padding([4.0, space::LG])
                    .style(move |_| container::Style { background: Some(Background::Color(p.accent.fill)), ..Default::default() }),
            );
        }
        let bg = p.surface[0];
        let fg = p.text.primary;
        container(frame.push(page))
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| container::Style { background: Some(Background::Color(bg)), text_color: Some(fg), ..Default::default() })
            .into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let p = self.look.theme.palette();
        let mut steps = column![row![kindling::mark(22.0), kindling::styled("Brasa", ts::TITLE_3)].spacing(space::SM).align_y(Alignment::Center)]
            .spacing(space::XS)
            .padding([space::LG, space::MD]);
        steps = steps.push(Space::new().height(space::SM));
        for (n, (screen, name)) in SCREENS.iter().enumerate() {
            let done = *screen < self.screen;
            let current = *screen == self.screen;
            let badge_bg = if current { p.accent.fill } else if done { p.control_hover } else { p.control };
            let badge_fg = if current { p.accent.on_fill } else { p.text.primary };
            let label = if done { "✓".to_string() } else { (n + 1).to_string() };
            let badge = container(kindling::styled(label, ts::CAPTION).color(badge_fg))
                .width(22)
                .height(22)
                .center(22)
                .style(move |_| container::Style { background: Some(Background::Color(badge_bg)), border: border::rounded(11), ..Default::default() });
            let words = kindling::styled(*name, ts::BODY).color(if current || done { p.text.primary } else { p.text.muted });
            let line = row![badge, words].spacing(space::SM).align_y(Alignment::Center);
            let item = container(line).padding([6.0, space::SM]).width(Length::Fill).style(move |_| container::Style {
                background: Some(Background::Color(if current { p.control } else { Color::TRANSPARENT })),
                border: border::rounded(8),
                ..Default::default()
            });
            steps = steps.push(if done { Element::from(iced::widget::mouse_area(item).on_press(Message::Go(*screen))) } else { item.into() });
        }
        let side = p.surface[1];
        container(steps).width(200).height(Length::Fill).style(move |_| container::Style { background: Some(Background::Color(side)), ..Default::default() }).into()
    }

    fn heading<'a>(&self, title: &'a str, sub: &'a str) -> Element<'a, Message> {
        let p = self.look.theme.palette();
        column![kindling::styled(title, ts::TITLE_2), kindling::styled(sub, ts::BODY).color(p.text.secondary)].spacing(space::XS).into()
    }

    fn footer(&self, next: Element<'static, Message>) -> Element<'_, Message> {
        let p = self.look.theme.palette();
        let mut bar = row![].spacing(space::SM).align_y(Alignment::Center);
        if let Some(e) = &self.error {
            bar = bar.push(container(kindling::styled(e.clone(), ts::FOOTNOTE).color(p.status.danger)).width(Length::Fill));
        } else {
            bar = bar.push(Space::new().width(Length::Fill));
        }
        bar = bar.push(k::button(self.look, ButtonKind::Secondary, "Back", Message::Back));
        bar.push(next).into()
    }

    fn continue_button(&self) -> Element<'static, Message> {
        k::button(self.look, ButtonKind::Primary, "Continue", Message::Next).into()
    }

    fn welcome(&self) -> Element<'_, Message> {
        let p = self.look.theme.palette();
        let pick = |names: Vec<(&'static str, usize)>, chosen: usize, on: fn(usize) -> Message| {
            let rows = names.into_iter().fold(column![].spacing(2), |c, (name, i)| c.push(k::list_row(self.look, None, name, i == chosen, on(i))));
            container(scrollable(rows).height(150)).width(320)
        };
        let languages = pick(LANGUAGES.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect(), self.language, Message::Language);
        let keyboards = pick(KEYBOARDS.iter().enumerate().map(|(i, (n, _))| (*n, i)).collect(), self.keyboard, Message::Keyboard);
        let content = column![
            kindling::mark(112.0),
            kindling::styled("Brasa", ts::DISPLAY),
            kindling::styled("Let's get you set up.", ts::BODY).color(p.text.secondary),
            Space::new().height(space::LG),
            row![
                column![kindling::styled("Language", ts::FOOTNOTE).color(p.text.muted), languages].spacing(space::XS),
                column![kindling::styled("Keyboard", ts::FOOTNOTE).color(p.text.muted), keyboards].spacing(space::XS),
            ]
            .spacing(space::XL),
            Space::new().height(space::LG),
            k::button(self.look, ButtonKind::Primary, "Get started", Message::Next),
        ]
        .spacing(space::SM)
        .align_x(Alignment::Center);
        container(content).center(Length::Fill).into()
    }

    fn network(&self) -> Element<'_, Message> {
        use kindling::shell::status_choice;
        use kindling::Icon;
        let look = self.look;
        let p = look.theme.palette();
        let mut body = column![self.heading("Connect to the internet", "Brasa downloads the system as it installs.")].spacing(space::MD);
        if self.online {
            let how = if self.wifi_used {
                self.net_pick.and_then(|i| self.networks.get(i)).map(|n| format!("You're online through {}.", n.ssid)).unwrap_or("You're online.".into())
            } else {
                "You're online through a network cable.".into()
            };
            body = body.push(row![kindling::icon(Icon::Synced, kindling::icons::Weight::Regular, 20.0, p.status.success), kindling::styled(how, ts::BODY)].spacing(space::SM).align_y(Alignment::Center));
        } else if !self.wifi_hw {
            body = body.push(kindling::styled("No internet connection, and no Wi-Fi card was found. Plug in a network cable, then try again.", ts::BODY));
            body = body.push(row![k::button(look, ButtonKind::Secondary, "Try again", Message::Recheck)]);
        } else {
            let mut list = column![].spacing(2);
            for (i, n) in self.networks.iter().enumerate() {
                let glyph = match n.signal {
                    70.. => Icon::WifiHigh,
                    40..=69 => Icon::WifiMedium,
                    _ => Icon::WifiLow,
                };
                let detail = if n.secure() { Some("Secured") } else { Some("Open") };
                list = list.push(status_choice(look, glyph, &n.ssid, detail, self.net_pick == Some(i), Message::PickNetwork(i)));
            }
            if self.networks.is_empty() && !self.scanning {
                list = list.push(kindling::styled("No networks found.", ts::BODY).color(p.text.secondary));
            }
            body = body.push(row![
                kindling::styled(if self.scanning { "Looking for networks…" } else { "Wi-Fi networks" }, ts::FOOTNOTE).color(p.text.muted),
                Space::new().width(Length::Fill),
                k::button(look, ButtonKind::Ghost, "Refresh", Message::Rescan),
            ].align_y(Alignment::Center));
            body = body.push(container(scrollable(list).height(260)).width(Length::Fill).max_width(520));
            if let Some(net) = self.net_pick.and_then(|i| self.networks.get(i)) {
                let mut join = row![].spacing(space::SM).align_y(Alignment::Center);
                if net.secure() {
                    join = join.push(k::field(look, "Wi-Fi password", &self.wifi_password, Message::WifiPassword).secure(true).on_submit(Message::Connect).width(280));
                }
                let label = if self.connecting { "Connecting…" } else { "Connect" };
                join = join.push(k::button(look, ButtonKind::Primary, label, Message::Connect));
                body = body.push(join);
            }
        }
        column![body, Space::new().height(Length::Fill), self.footer(self.continue_button())].spacing(space::MD).into()
    }

    fn edition_card(&self, name: &'static str, about: &'static str, selected: bool, soon: bool, on: Option<Message>) -> Element<'static, Message> {
        let look = self.look;
        let p = look.theme.palette();
        let mut inner = column![kindling::styled(name, ts::TITLE_3), kindling::styled(about, ts::FOOTNOTE).color(p.text.secondary)].spacing(space::XS);
        if soon {
            inner = inner.push(kindling::styled("Coming later", ts::CAPTION).color(p.text.muted));
        }
        let mut b = iced::widget::button(inner).width(Length::Fill).padding(space::MD).style(move |_, status| {
            let p = look.theme.palette();
            let hovered = matches!(status, iced::widget::button::Status::Hovered) && !soon;
            let bg = if selected { Color { a: 0.18, ..p.accent.brand } } else if hovered { p.control_hover } else { p.control };
            iced::widget::button::Style { background: Some(Background::Color(bg)), text_color: p.text.primary, border: border::rounded(kindling::radius::LG), ..Default::default() }
        });
        if let Some(m) = on {
            b = b.on_press(m);
        }
        b.into()
    }

    fn edition(&self) -> Element<'_, Message> {
        let p = self.look.theme.palette();
        let cards = row![
            self.edition_card("Blaze", "For playing games. Steam, game mode and HDR set up for you.", self.gaming && !self.dev, false, Some(Message::Edition(true, false))),
            self.edition_card("Forge", "For building things. Compilers and developer tools ready to go.", self.dev && !self.gaming, false, Some(Message::Edition(false, true))),
            self.edition_card("Spark", "For handhelds like the ROG Ally X, with a controller-first interface.", false, true, None),
        ]
        .spacing(space::MD);
        let extras = row![
            kindling::styled("Includes", ts::BODY).color(p.text.secondary),
            k::check(self.look, self.gaming, Some("Gaming"), Message::Gaming),
            k::check(self.look, self.dev, Some("Developer tools"), Message::Dev),
        ]
        .spacing(space::LG)
        .align_y(Alignment::Center);
        let hw = &self.hardware;
        let gpus = if hw.gpus.is_empty() { "graphics not detected".to_string() } else { hw.gpus.iter().map(|g| g.name()).collect::<Vec<_>>().join(", ") };
        let supported = hw.gpus.iter().all(|g| g.supported());
        let detected = format!(
            "Detected: {}{}{}",
            if hw.cpu.is_empty() { "processor" } else { &hw.cpu },
            if gpus.is_empty() { String::new() } else { format!(" · {gpus}") },
            if supported { " · drivers included" } else { " · NVIDIA isn't supported yet" }
        );
        let detected_color = if supported { p.text.muted } else { p.status.danger };
        column![
            self.heading("Choose your Brasa", "Every edition is the same desktop underneath. You can change this later in Settings."),
            Space::new().height(space::MD),
            cards,
            extras,
            kindling::styled(detected, ts::FOOTNOTE).color(detected_color),
            Space::new().height(Length::Fill),
            self.footer(self.continue_button()),
        ]
        .spacing(space::MD)
        .into()
    }

    fn disk_screen(&self) -> Element<'_, Message> {
        let p = self.look.theme.palette();
        let look = self.look;
        let mut body = column![self.heading("Choose where to install", "Pick a disk, then how Brasa should use it.")].spacing(space::MD);
        let targets = self.targets();
        match &self.disks {
            Err(e) => body = body.push(kindling::styled(format!("Couldn't list disks: {e}"), ts::BODY).color(p.status.danger)),
            Ok(_) if targets.is_empty() => body = body.push(kindling::styled("No disks found to install on.", ts::BODY).color(p.status.danger)),
            Ok(_) => {
                let list = targets.iter().enumerate().fold(column![].spacing(2), |c, (i, d)| {
                    c.push(k::list_row(look, Some(kindling::Icon::Folder), d.name(), self.disk == Some(i), Message::PickDisk(i)))
                });
                body = body.push(list);
            }
        }
        if let Some(disk) = self.chosen_disk() {
            let mut methods = column![kindling::styled("How to use it", ts::FOOTNOTE).color(p.text.muted)].spacing(2);
            let pick = |label: String, m: Method| k::list_row(look, None, label, self.method == Some(m), Message::PickMethod(m));
            methods = methods.push(pick(format!("Erase the whole disk and install Brasa ({})", human(disk.size)), Method::Erase));
            for (g, gap) in disk.free_space().iter().enumerate() {
                methods = methods.push(pick(format!("Use {} of free space (nothing else changes)", human(gap.size)), Method::FreeSpace(g)));
            }
            for (i, part) in disk.partitions.iter().enumerate() {
                if part.is_esp() || part.size < MIN_INSTALL + 10 * GIB {
                    continue;
                }
                methods = methods.push(pick(format!("Install alongside {} on {} ({})", part.describe(), part.path, human(part.size)), Method::Alongside(i)));
            }
            body = body.push(methods);

            if let Some(Method::Alongside(i)) = self.method {
                let part = &disk.partitions[i];
                match &self.shrink_limit {
                    None => body = body.push(kindling::styled("Checking that partition…", ts::BODY).color(p.text.secondary)),
                    Some(Err(e)) => body = body.push(kindling::styled(e.clone(), ts::BODY).color(p.status.danger)),
                    Some(Ok(keep)) => {
                        let most = part.size.saturating_sub(*keep) as f32;
                        let share = column![
                            row![
                                kindling::styled(format!("{} keeps {}", part.describe(), human(part.size - self.brasa_size as u64)), ts::BODY),
                                Space::new().width(Length::Fill),
                                kindling::styled(format!("Brasa gets {}", human(self.brasa_size as u64)), ts::BODY),
                            ],
                            iced::widget::slider(MIN_INSTALL as f32..=most, self.brasa_size, Message::BrasaSize).step(GIB as f32),
                        ]
                        .spacing(space::SM);
                        body = body.push(share);
                    }
                }
            }
        }
        let mut enc = column![k::check(look, self.encrypt, Some("Encrypt the disk (you'll type a passphrase every time the PC starts)"), Message::Encrypt)].spacing(space::SM);
        if self.encrypt {
            enc = enc.push(
                row![
                    k::field(look, "Passphrase", &self.passphrase, Message::Passphrase).secure(true),
                    k::field(look, "Passphrase again", &self.passphrase_again, Message::PassphraseAgain).secure(true),
                ]
                .spacing(space::SM),
            );
        }
        body = body.push(enc);
        column![scrollable(body).height(Length::Fill), self.footer(self.continue_button())].spacing(space::MD).into()
    }

    fn account(&self) -> Element<'_, Message> {
        let look = self.look;
        let p = look.theme.palette();
        let labelled = |label: &'static str, field: Element<'static, Message>| column![kindling::styled(label, ts::FOOTNOTE).color(p.text.muted), field].spacing(space::XS);
        let form = column![
            labelled("User name", k::field(look, "alex", &self.username, Message::Username).width(320).into()),
            labelled("Password", k::field(look, "Password", &self.password, Message::Password).secure(true).width(320).into()),
            labelled("Password again", k::field(look, "Password again", &self.password_again, Message::PasswordAgain).secure(true).width(320).into()),
            labelled("Computer name", k::field(look, "brasa", &self.hostname, Message::Hostname).width(320).into()),
        ]
        .spacing(space::MD);
        column![
            self.heading("Create your account", "This is who you'll log in as. You can add more people later."),
            Space::new().height(space::SM),
            form,
            Space::new().height(Length::Fill),
            self.footer(self.continue_button()),
        ]
        .spacing(space::MD)
        .into()
    }

    fn time_zone(&self) -> Element<'_, Message> {
        let look = self.look;
        let filter = self.zone_filter.to_lowercase().replace(' ', "_");
        let matches: Vec<&String> = self.zones.iter().filter(|z| filter.is_empty() || z.to_lowercase().contains(&filter)).take(60).collect();
        let list = matches.into_iter().fold(column![].spacing(2), |c, z| {
            c.push(k::list_row(look, None, z.replace('_', " "), *z == self.zone, Message::Zone(z.clone())))
        });
        column![
            self.heading("Choose your time zone", &"Search for your city or region."),
            k::field(look, "Search, for example London or New York", &self.zone_filter, Message::ZoneFilter).width(420),
            scrollable(list).height(Length::Fill),
            self.footer(self.continue_button()),
        ]
        .spacing(space::MD)
        .into()
    }

    fn review(&self) -> Element<'_, Message> {
        let look = self.look;
        let p = look.theme.palette();
        let plan = self.choices().and_then(|c| plan::plan(&c));
        let mut body = column![self.heading("Review", "Nothing has changed yet. Check everything, then install.")].spacing(space::MD);
        match &plan {
            Err(e) => body = body.push(kindling::styled(e.clone(), ts::BODY).color(p.status.danger)),
            Ok(plan) => {
                let lines = plan.summary.iter().fold(column![].spacing(space::XS), |c, l| c.push(kindling::styled(l.clone(), ts::BODY)));
                body = body.push(lines);
                if !plan.warnings.is_empty() {
                    let warn = plan.warnings.iter().fold(column![].spacing(space::XS), |c, w| c.push(kindling::styled(w.clone(), ts::HEADLINE).color(p.status.danger)));
                    body = body.push(warn);
                    body = body.push(kindling::styled("Back up anything you want to keep before continuing.", ts::FOOTNOTE).color(p.text.secondary));
                    body = body.push(k::check(look, self.confirmed, Some("I understand, and want to continue"), Message::Confirm));
                }
            }
        }
        let install = k::button(look, if self.confirmed || matches!(self.method, Some(Method::FreeSpace(_))) { ButtonKind::Primary } else { ButtonKind::Secondary }, "Install", Message::Install);
        column![body, Space::new().height(Length::Fill), self.footer(install.into())].spacing(space::MD).into()
    }

    fn install(&self) -> Element<'_, Message> {
        let look = self.look;
        let p = look.theme.palette();
        let (title, sub) = match self.progress {
            Progress::Done => ("Brasa is installed", "Remove the USB stick, then restart."),
            Progress::Failed => ("The install stopped", "Your disk may be partly changed. Details are below."),
            _ => ("Installing Brasa", "This takes a while: packages download as it goes."),
        };
        let fraction = if self.steps_total == 0 { 0.0 } else { self.step as f32 / self.steps_total as f32 };
        let bar = progress_bar(0.0..=1.0, fraction).girth(8).style(move |_| iced::widget::progress_bar::Style {
            background: Background::Color(p.control_hover),
            bar: Background::Color(p.accent.brand),
            border: border::rounded(4),
        });
        let log = self.log.iter().rev().take(16).rev().fold(column![].spacing(2), |c, l| c.push(kindling::styled(l.clone(), ts::CAPTION).color(p.text.secondary)));
        let mut body = column![self.heading(title, sub), bar, kindling::styled(self.step_label.clone(), ts::BODY)].spacing(space::MD);
        if let Some(e) = &self.error {
            body = body.push(kindling::styled(e.clone(), ts::BODY).color(p.status.danger));
        }
        let log_box = container(log).padding(space::MD).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
            background: Some(Background::Color(p.surface[1])),
            border: border::rounded(kindling::radius::MD),
            ..Default::default()
        });
        body = body.push(log_box);
        if self.progress == Progress::Done {
            body = body.push(row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Primary, if self.practice { "Close" } else { "Restart" }, Message::Restart)]);
        }
        body.into()
    }
}
