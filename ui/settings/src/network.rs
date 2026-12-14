//! Network: wired connections, Wi-Fi, and saved networks, through
//! NetworkManager (`brasa_services::network`).
//!
//! - Wired: whether a cable is in and the link is up, connect or disconnect.
//! - Wi-Fi: on or off; the networks in range, joined from here (the password
//!   is asked for right in the list); networks that need a username and
//!   password (WPA Enterprise, PEAP or TTLS); and hidden networks by name.
//! - For a connected network or cable: its addresses (IP, gateway, DNS,
//!   hardware address) and how it gets them: automatically, or set by hand.
//! - Saved networks, in range or not, to forget.
//!
//! WEP networks aren't offered (the security is long broken).

use std::collections::HashMap;

use iced::widget::{column, row, Space};
use iced::{Alignment, Element, Length, Task};
use kindling::components::{self as k};
use kindling::icons::Weight;
use kindling::{icon, space, ButtonKind, Icon, Look};
use services::network::{self, Credentials, Details, Eap, IpSettings, Join, Link, Network, Saved, Security};

use crate::ui;

/// What is open (only one at a time).
#[derive(Clone, Debug, PartialEq)]
pub enum Open {
    /// A Wi-Fi network in range, by name.
    Network(String),
    /// Joining a network by name.
    Other,
    /// A wired device.
    Wired(String),
}

/// How a network typed by name is secured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Open,
    Personal,
    Wpa3,
    Enterprise,
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Kind::Open => "None (open)",
            Kind::Personal => "WPA/WPA2 password",
            Kind::Wpa3 => "WPA3 password",
            Kind::Enterprise => "WPA/WPA2 Enterprise",
        })
    }
}

const KINDS: [Kind; 4] = [Kind::Open, Kind::Personal, Kind::Wpa3, Kind::Enterprise];

#[derive(Clone, Debug)]
pub enum Message {
    State(network::State),
    Saved(Vec<Saved>),
    Details(String, Details),
    Toggle(Open),
    WifiOn(bool),
    Password(String),
    Identity(String),
    Domain(String),
    Eap(usize),
    Name(String),
    Kind(Kind),
    Join,
    Joined(String, Result<Join, String>),
    Disconnect(String),
    ConnectWired(String),
    Forget(String),
    Done(Result<(), String>),
    EditIp(String),
    IpLoaded(String, Option<IpSettings>),
    IpManual(usize),
    IpAddress(String),
    IpPrefix(String),
    IpGateway(String),
    IpDns(String),
    ApplyIp,
    IpApplied(Result<(), String>),
    CancelIp,
}

/// The IP settings being edited.
struct IpEdit {
    device: String,
    settings: IpSettings,
    prefix: String,
    dns: String,
}

#[derive(Default)]
pub struct Page {
    state: network::State,
    saved: Vec<Saved>,
    details: HashMap<String, Details>,
    open: Option<Open>,
    // The join form.
    password: String,
    identity: String,
    domain: String,
    eap: Eap,
    name: String,
    kind: Option<Kind>,
    /// Joining this network now.
    joining: Option<String>,
    ip: Option<IpEdit>,
    note: Option<String>,
    problem: Option<String>,
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn wifi_glyph(strength: u8) -> Icon {
    match strength {
        67.. => Icon::WifiHigh,
        34..=66 => Icon::WifiMedium,
        1..=33 => Icon::WifiLow,
        0 => Icon::WifiNone,
    }
}

fn joined_words(join: Join) -> Option<&'static str> {
    match join {
        Join::Connected => None,
        Join::NeedsPassword => Some("This network needs a password."),
        Join::NeedsSettings => Some("This network needs a username and password: choose WPA/WPA2 Enterprise."),
        Join::WrongPassword => Some("Wrong password. Try again."),
        Join::Failed => Some("Couldn't connect to the network."),
    }
}

impl Page {
    /// The page was opened: look for networks and list the saved ones.
    pub fn shown(&self) -> Task<Message> {
        let scans: Vec<Task<Message>> = self.state.wifi.iter().map(|d| Task::perform(network::scan(d.device.clone()), |_| Message::Done(Ok(())))).collect();
        Task::batch(scans.into_iter().chain([self.reload_saved()]))
    }

    fn reload_saved(&self) -> Task<Message> {
        Task::perform(network::saved_networks(), Message::Saved)
    }

    /// The device to show details of, for what is open.
    fn open_device(&self) -> Option<String> {
        match &self.open {
            Some(Open::Wired(d)) => Some(d.clone()),
            Some(Open::Network(ssid)) => self.state.wifi.iter().find(|d| d.networks.iter().any(|n| &n.ssid == ssid && n.active)).map(|d| d.device.clone()),
            _ => None,
        }
    }

    fn load_details(&self) -> Task<Message> {
        match self.open_device() {
            Some(device) => Task::perform(network::details(device.clone()), move |d| Message::Details(device.clone(), d)),
            None => Task::none(),
        }
    }

    fn wifi_device(&self) -> Option<String> {
        self.state.wifi.first().map(|d| d.device.clone())
    }

    fn network(&self, ssid: &str) -> Option<Network> {
        self.state.wifi.iter().flat_map(|d| &d.networks).find(|n| n.ssid == ssid).cloned()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::State(state) => {
                let saved_changed = state.wifi.iter().flat_map(|d| &d.networks).filter(|n| n.saved).count()
                    != self.state.wifi.iter().flat_map(|d| &d.networks).filter(|n| n.saved).count();
                self.state = state;
                let mut tasks = vec![self.load_details()];
                if saved_changed {
                    tasks.push(self.reload_saved());
                }
                return Task::batch(tasks);
            }
            Message::Saved(saved) => self.saved = saved,
            Message::Details(device, d) => {
                self.details.insert(device, d);
            }
            Message::Toggle(target) => {
                let closing = self.open.as_ref() == Some(&target);
                self.open = if closing { None } else { Some(target.clone()) };
                self.password.clear();
                self.problem = None;
                self.note = None;
                self.ip = None;
                if let Open::Network(ssid) = &target {
                    // A network that needs a username starts as Enterprise.
                    self.kind = self.network(ssid).map(|n| if n.security == Security::Other { Kind::Enterprise } else { Kind::Personal });
                } else if target == Open::Other {
                    self.name.clear();
                    self.kind = Some(Kind::Personal);
                }
                return self.load_details();
            }
            Message::WifiOn(on) => return Task::perform(network::set_wifi_enabled(on), |r| Message::Done(r.map_err(err))),
            Message::Password(p) => self.password = p,
            Message::Identity(i) => self.identity = i,
            Message::Domain(d) => self.domain = d,
            Message::Eap(i) => self.eap = if i == 1 { Eap::Ttls } else { Eap::Peap },
            Message::Name(n) => self.name = n,
            Message::Kind(kind) => self.kind = Some(kind),
            Message::Join => return self.join(),
            Message::Joined(ssid, result) => {
                self.joining = None;
                match result {
                    Ok(Join::Connected) => {
                        self.password.clear();
                        self.note = Some(format!("Connected to {ssid}."));
                        self.open = Some(Open::Network(ssid));
                        return Task::batch([self.reload_saved(), self.load_details()]);
                    }
                    Ok(other) => {
                        if other == Join::WrongPassword {
                            self.password.clear();
                        }
                        if other == Join::NeedsSettings {
                            self.kind = Some(Kind::Enterprise);
                        }
                        self.problem = joined_words(other).map(str::to_string);
                    }
                    Err(e) => self.problem = Some(format!("Couldn't connect: {e}")),
                }
            }
            Message::Disconnect(device) => return Task::perform(network::disconnect(device), |r| Message::Done(r.map_err(err))),
            Message::ConnectWired(device) => return Task::perform(network::connect_wired(device), |r| Message::Done(r.map_err(err))),
            Message::Forget(path) => {
                self.note = None;
                return Task::perform(network::forget_saved(path), |r| Message::Done(r.map_err(err))).chain(self.reload_saved());
            }
            Message::Done(Ok(())) => {}
            Message::Done(Err(e)) => self.problem = Some(e),
            Message::EditIp(device) => {
                return Task::perform(network::ip_settings(device.clone()), move |s| Message::IpLoaded(device.clone(), s));
            }
            Message::IpLoaded(device, settings) => match settings {
                Some(settings) => {
                    self.ip = Some(IpEdit { prefix: settings.prefix.to_string(), dns: settings.dns.join(", "), device, settings });
                }
                None => self.problem = Some("Not connected, so there are no settings to change.".into()),
            },
            Message::IpManual(i) => {
                let current = self.ip.as_ref().and_then(|ip| self.details.get(&ip.device)).cloned();
                if let Some(ip) = &mut self.ip {
                    ip.settings.manual = i == 1;
                    // Start from the address the network gave, to change from there.
                    if let (true, true, Some(d)) = (ip.settings.manual, ip.settings.address.is_empty(), current) {
                        if let Some((address, prefix)) = d.ipv4.first().and_then(|a| a.split_once('/')) {
                            ip.settings.address = address.to_string();
                            ip.prefix = prefix.to_string();
                        }
                        ip.settings.gateway = d.gateway.clone();
                    }
                }
            }
            Message::IpAddress(v) => {
                if let Some(ip) = &mut self.ip {
                    ip.settings.address = v.trim().to_string();
                }
            }
            Message::IpPrefix(v) => {
                if let Some(ip) = &mut self.ip {
                    ip.prefix = v;
                }
            }
            Message::IpGateway(v) => {
                if let Some(ip) = &mut self.ip {
                    ip.settings.gateway = v.trim().to_string();
                }
            }
            Message::IpDns(v) => {
                if let Some(ip) = &mut self.ip {
                    ip.dns = v;
                }
            }
            Message::CancelIp => self.ip = None,
            Message::ApplyIp => {
                let Some(ip) = &self.ip else { return Task::none() };
                let mut settings = ip.settings.clone();
                settings.prefix = ip.prefix.trim().parse().unwrap_or(0);
                settings.dns = ip.dns.split([',', ' ']).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
                if let Some(p) = settings.problem() {
                    self.problem = Some(p);
                    return Task::none();
                }
                let device = ip.device.clone();
                self.problem = None;
                self.ip = None;
                self.note = Some("Connecting again with the new settings…".into());
                return Task::perform(network::set_ip_settings(device, settings), |r| Message::IpApplied(r.map_err(err)));
            }
            Message::IpApplied(Ok(())) => {
                self.note = Some("Saved. Connected again with the new settings.".into());
                return self.load_details();
            }
            Message::IpApplied(Err(e)) => {
                self.note = None;
                self.problem = Some(format!("Couldn't change the settings: {e}"));
            }
        }
        Task::none()
    }

    fn join(&mut self) -> Task<Message> {
        let Some(device) = self.wifi_device() else { return Task::none() };
        self.problem = None;
        self.note = None;
        let kind = self.kind.unwrap_or(Kind::Personal);
        let credentials = match kind {
            Kind::Open => Credentials::None,
            Kind::Personal | Kind::Wpa3 => {
                if !network::password_fits(&self.password) {
                    self.problem = Some("Wi-Fi passwords are 8 to 63 characters.".into());
                    return Task::none();
                }
                Credentials::Password { password: self.password.clone(), wpa3: kind == Kind::Wpa3 }
            }
            Kind::Enterprise => {
                if self.identity.trim().is_empty() || self.password.is_empty() {
                    self.problem = Some("Enter your username and password.".into());
                    return Task::none();
                }
                Credentials::Enterprise { eap: self.eap, identity: self.identity.trim().into(), password: self.password.clone(), domain: self.domain.clone() }
            }
        };
        match self.open.clone() {
            Some(Open::Network(ssid)) => {
                let Some(network) = self.network(&ssid) else { return Task::none() };
                self.joining = Some(ssid.clone());
                let done = move |r: Result<Join, _>| Message::Joined(ssid.clone(), r.map_err(err));
                if network.saved || !network.secured {
                    // Saved or open: no questions.
                    Task::perform(network::join(device, network), done)
                } else if let (true, Credentials::Password { password, .. }) = (network.security.takes_password(), &credentials) {
                    Task::perform(network::join_with_password(device, network, password.clone()), done)
                } else {
                    Task::perform(network::join_by_name(device, network.ssid.clone(), false, credentials), done)
                }
            }
            Some(Open::Other) => {
                let ssid = self.name.trim().to_string();
                if ssid.is_empty() {
                    self.problem = Some("Enter the network's name.".into());
                    return Task::none();
                }
                self.joining = Some(ssid.clone());
                Task::perform(network::join_by_name(device, ssid.clone(), true, credentials), move |r| Message::Joined(ssid.clone(), r.map_err(err)))
            }
            _ => Task::none(),
        }
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let mut page = column![ui::title("Network")].spacing(space::LG);
        if !self.state.available {
            return page.push(ui::card(look, ui::note(look, "NetworkManager isn't running, so there is nothing to show."))).into();
        }
        if let Some(problem) = &self.problem {
            page = page.push(ui::problem(look, problem.clone()));
        } else if let Some(note) = &self.note {
            page = page.push(ui::note(look, note.clone()));
        }
        for wired in &self.state.wired {
            page = page.push(ui::card(look, self.wired(look, wired)));
        }
        if !self.state.wifi.is_empty() {
            page = page.push(ui::card(look, self.wifi(look)));
        }
        if !self.saved.is_empty() {
            let rows = self.saved.iter().fold(column![ui::heading("Saved networks")].spacing(space::XS), |c, s| {
                c.push(ui::list_item(look, None, s.ssid.clone(), None, Some(k::button(look, ButtonKind::Ghost, "Forget", Message::Forget(s.path.clone())).into()), false, None))
            });
            page = page.push(ui::card(look, rows));
        }
        page.into()
    }

    fn wired<'a>(&'a self, look: Look, w: &'a network::Wired) -> Element<'a, Message> {
        let status = match (w.carrier, w.link) {
            (false, _) => "Cable unplugged".to_string(),
            (true, Link::Up) if w.speed > 0 => format!("Connected · {}", speed(w.speed)),
            (true, Link::Up) => "Connected".to_string(),
            (true, Link::Connecting) => "Connecting…".to_string(),
            (true, Link::Down) => "Not connected".to_string(),
        };
        let open = self.open == Some(Open::Wired(w.device.clone()));
        let action: Element<'a, Message> = match (w.carrier, w.link) {
            (true, Link::Up | Link::Connecting) => k::button(look, ButtonKind::Secondary, "Disconnect", Message::Disconnect(w.device.clone())).into(),
            (true, Link::Down) => k::button(look, ButtonKind::Secondary, "Connect", Message::ConnectWired(w.device.clone())).into(),
            (false, _) => Space::new().into(),
        };
        let mut body = column![
            row![ui::heading("Wired"), Space::new().width(Length::Fill), action].align_y(Alignment::Center),
            ui::list_item(look, Some(if w.link == Link::Up { Icon::Wired } else { Icon::WiredOff }), w.interface.clone(), Some(status), Some(chevron(look, open)), open, Some(Message::Toggle(Open::Wired(w.device.clone())))),
        ]
        .spacing(space::SM);
        if open {
            body = body.push(self.connection_details(look, &w.device, w.link == Link::Up));
        }
        body.into()
    }

    fn wifi(&self, look: Look) -> Element<'_, Message> {
        let mut body = column![row![ui::heading("Wi-Fi"), Space::new().width(Length::Fill), k::toggle(look, self.state.wifi_enabled, Message::WifiOn)].align_y(Alignment::Center)].spacing(space::XS);
        if !self.state.wifi_enabled {
            return body.push(ui::note(look, "Wi-Fi is off.")).into();
        }
        let p = look.theme.palette();
        for n in self.state.wifi.iter().flat_map(|d| &d.networks) {
            let open = self.open == Some(Open::Network(n.ssid.clone()));
            let status = if self.joining.as_deref() == Some(&n.ssid) {
                Some("Connecting…".to_string())
            } else if n.active {
                Some("Connected".to_string())
            } else if n.saved {
                Some("Saved".to_string())
            } else {
                None
            };
            let lock: Element<'_, Message> = if n.secured { icon(Icon::Lock, Weight::Regular, 14.0, p.text.secondary).into() } else { Space::new().into() };
            body = body.push(ui::list_item(look, Some(wifi_glyph(n.strength)), n.ssid.clone(), status, Some(lock), open, Some(Message::Toggle(Open::Network(n.ssid.clone())))));
            if open {
                body = body.push(self.network_panel(look, n));
            }
        }
        let other_open = self.open == Some(Open::Other);
        body = body.push(ui::list_item(look, None, "Other network…".into(), Some("A hidden network, by its name".into()), Some(chevron(look, other_open)), other_open, Some(Message::Toggle(Open::Other))));
        if other_open {
            body = body.push(self.other_panel(look));
        }
        body.into()
    }

    /// Under an open network: join it, or what it is connected with.
    fn network_panel<'a>(&'a self, look: Look, n: &'a Network) -> Element<'a, Message> {
        let mut panel = column![].spacing(space::SM);
        if n.active {
            let device = self.state.wifi.iter().find(|d| d.networks.iter().any(|x| x.active && x.ssid == n.ssid)).map(|d| d.device.clone()).unwrap_or_default();
            panel = panel.push(self.connection_details(look, &device, true));
            let mut buttons = row![Space::new().width(Length::Fill)].spacing(space::SM);
            if let Some(s) = self.saved.iter().find(|s| s.ssid == n.ssid) {
                buttons = buttons.push(k::button(look, ButtonKind::Ghost, "Forget", Message::Forget(s.path.clone())));
            }
            buttons = buttons.push(k::button(look, ButtonKind::Secondary, "Disconnect", Message::Disconnect(device)));
            panel = panel.push(buttons);
        } else if n.saved || !n.secured {
            panel = panel.push(row![Space::new().width(Length::Fill), self.join_button(look)]);
        } else {
            panel = panel.push(self.credentials(look, self.kind.unwrap_or(Kind::Personal)));
            panel = panel.push(row![Space::new().width(Length::Fill), self.join_button(look)]);
        }
        iced::widget::container(panel).padding([space::SM, space::MD]).into()
    }

    fn join_button(&self, look: Look) -> Element<'_, Message> {
        if self.joining.is_some() {
            k::button(look, ButtonKind::Primary, "Connecting…", Message::Done(Ok(()))).on_press_maybe(None).into()
        } else {
            k::button(look, ButtonKind::Primary, "Connect", Message::Join).into()
        }
    }

    /// The fields a kind of security asks for.
    fn credentials(&self, look: Look, kind: Kind) -> Element<'_, Message> {
        let password = k::field(look, "Password", &self.password, Message::Password).secure(true).on_submit(Message::Join);
        match kind {
            Kind::Open => Space::new().into(),
            Kind::Personal | Kind::Wpa3 => ui::labelled(look, "Password", password),
            Kind::Enterprise => column![
                ui::setting(look, "Method", k::segmented(look, &["PEAP", "TTLS"], if self.eap == Eap::Ttls { 1 } else { 0 }, Message::Eap)),
                ui::labelled(look, "Username", k::field(look, "Username", &self.identity, Message::Identity)),
                ui::labelled(look, "Password", password),
                ui::labelled(look, "Domain (to check it's the real network)", k::field(look, "e.g. radius.example.org", &self.domain, Message::Domain)),
                ui::note(look, "Without a domain the network's certificate isn't checked, so a fake network could ask for your password."),
            ]
            .spacing(space::SM)
            .into(),
        }
    }

    fn other_panel(&self, look: Look) -> Element<'_, Message> {
        let kind = self.kind.unwrap_or(Kind::Personal);
        let panel = column![
            ui::labelled(look, "Network name", k::field(look, "Name", &self.name, Message::Name)),
            ui::setting(look, "Security", k::dropdown(look, KINDS, Some(kind), Message::Kind).width(240)),
            self.credentials(look, kind),
            row![Space::new().width(Length::Fill), self.join_button(look)],
        ]
        .spacing(space::SM);
        iced::widget::container(panel).padding([space::SM, space::MD]).into()
    }

    /// A connection's addresses, and changing how it gets them.
    fn connection_details<'a>(&'a self, look: Look, device: &str, connected: bool) -> Element<'a, Message> {
        if !connected {
            return ui::note(look, "Not connected.");
        }
        if let Some(ip) = self.ip.as_ref().filter(|ip| ip.device == device) {
            return self.ip_editor(look, ip);
        }
        let d = self.details.get(device).cloned().unwrap_or_default();
        column![
            ui::facts(look, vec![
                ("IP address", d.ipv4.join(", ")),
                ("Gateway", d.gateway.clone()),
                ("DNS", d.dns.join(", ")),
                ("IPv6", d.ipv6.join(", ")),
                ("Hardware address", d.mac.clone()),
            ]),
            row![Space::new().width(Length::Fill), k::button(look, ButtonKind::Secondary, "IP settings…", Message::EditIp(device.to_string()))],
        ]
        .spacing(space::SM)
        .into()
    }

    fn ip_editor<'a>(&'a self, look: Look, ip: &'a IpEdit) -> Element<'a, Message> {
        let mut form = column![ui::setting(look, "IPv4", k::segmented(look, &["Automatic", "Manual"], ip.settings.manual as usize, Message::IpManual))].spacing(space::SM);
        if ip.settings.manual {
            form = form
                .push(row![
                    iced::widget::container(ui::labelled(look, "Address", k::field(look, "192.168.1.20", &ip.settings.address, Message::IpAddress))).width(Length::FillPortion(3)),
                    iced::widget::container(ui::labelled(look, "Prefix", k::field(look, "24", &ip.prefix, Message::IpPrefix))).width(Length::FillPortion(1)),
                ].spacing(space::SM))
                .push(ui::labelled(look, "Gateway", k::field(look, "192.168.1.1", &ip.settings.gateway, Message::IpGateway)));
        }
        form = form
            .push(ui::labelled(look, "DNS servers (leave empty for the network's)", k::field(look, "e.g. 9.9.9.9, 1.1.1.1", &ip.dns, Message::IpDns)))
            .push(row![
                Space::new().width(Length::Fill),
                k::button(look, ButtonKind::Secondary, "Cancel", Message::CancelIp),
                k::button(look, ButtonKind::Primary, "Apply", Message::ApplyIp),
            ].spacing(space::SM));
        form.into()
    }
}

/// Points right when closed, down when open.
fn chevron<'a>(look: Look, open: bool) -> Element<'a, Message> {
    let p = look.theme.palette();
    let turn = if open { std::f32::consts::FRAC_PI_2 } else { 0.0 };
    icon(Icon::ChevronRight, Weight::Regular, 14.0, p.text.secondary).rotation(iced::Radians(turn)).into()
}

/// "1 Gb/s", "100 Mb/s".
fn speed(mbps: u32) -> String {
    if mbps >= 1000 && mbps % 1000 == 0 {
        format!("{} Gb/s", mbps / 1000)
    } else {
        format!("{mbps} Mb/s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speeds_and_strengths() {
        assert_eq!(speed(1000), "1 Gb/s");
        assert_eq!(speed(2500), "2500 Mb/s");
        assert_eq!(speed(100), "100 Mb/s");
        assert_eq!(wifi_glyph(90), Icon::WifiHigh);
        assert_eq!(wifi_glyph(0), Icon::WifiNone);
    }

    #[test]
    fn opening_an_enterprise_network_asks_for_a_username() {
        let mut page = Page::default();
        page.state.available = true;
        page.state.wifi_enabled = true;
        page.state.wifi.push(network::WifiDevice {
            device: "/dev/1".into(),
            networks: vec![Network { ssid: "Work".into(), secured: true, security: Security::Other, ..Network::default() }],
            ..network::WifiDevice::default()
        });
        let _ = page.update(Message::Toggle(Open::Network("Work".into())));
        assert_eq!(page.kind, Some(Kind::Enterprise));
        // Joining without a username is stopped here, not sent.
        let _ = page.update(Message::Join);
        assert!(page.problem.is_some() && page.joining.is_none());
    }
}
