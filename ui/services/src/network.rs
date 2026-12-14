//! Networking through NetworkManager: wired links, Wi-Fi radios and the
//! networks they can see, and connecting to them.

use std::{collections::HashMap, time::Duration};

use futures::{channel::mpsc, StreamExt};
use zbus::{
    zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value},
    Connection, MatchRule, MessageStream,
};

use crate::util::{self, get_bool, get_bytes, get_path, get_paths, get_string, get_u32, get_u8};

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const DEVICE: &str = "org.freedesktop.NetworkManager.Device";
const WIRED: &str = "org.freedesktop.NetworkManager.Device.Wired";
const WIRELESS: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";
const CONNECTION: &str = "org.freedesktop.NetworkManager.Settings.Connection";

/// NetworkManager device types and states we use.
const TYPE_ETHERNET: u32 = 1;
const TYPE_WIFI: u32 = 2;
const STATE_ACTIVATED: u32 = 100;
const STATE_CONNECTING: std::ops::RangeInclusive<u32> = 40..=90;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// NetworkManager is running.
    pub available: bool,
    /// Wi-Fi switched on (in software).
    pub wifi_enabled: bool,
    pub wired: Vec<Wired>,
    pub wifi: Vec<WifiDevice>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wired {
    pub device: String,
    pub interface: String,
    pub link: Link,
    /// Cable plugged in.
    pub carrier: bool,
    /// Link speed in Mb/s (0 when unknown).
    pub speed: u32,
}

/// How a Wi-Fi network is secured, as far as joining it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Security {
    #[default]
    Open,
    /// WPA/WPA2 personal: a password.
    Wpa,
    /// WPA3 personal only (SAE): a password.
    Wpa3,
    /// Needs more than a password (WPA enterprise, WEP): network settings.
    Other,
}

impl Security {
    /// Joining takes just a password, which the bar can ask for.
    pub fn takes_password(self) -> bool {
        matches!(self, Security::Wpa | Security::Wpa3)
    }
}

/// NetworkManager access point flags (NM80211ApFlags, NM80211ApSecurityFlags).
fn security(flags: u32, wpa: u32, rsn: u32) -> Security {
    const PRIVACY: u32 = 0x1;
    const PSK: u32 = 0x100;
    const EAP: u32 = 0x200;
    const SAE: u32 = 0x400;
    const OWE: u32 = 0x800;
    let both = wpa | rsn;
    if both & EAP != 0 {
        Security::Other
    } else if both & PSK != 0 {
        Security::Wpa
    } else if rsn & SAE != 0 {
        Security::Wpa3
    } else if both & OWE != 0 || (both == 0 && flags & PRIVACY == 0) {
        // OWE ("enhanced open") joins like an open network.
        Security::Open
    } else {
        Security::Other
    }
}

/// A password NetworkManager will take for WPA: 8 to 63 characters, or 64 hex digits.
pub fn password_fits(password: &str) -> bool {
    let n = password.chars().count();
    (8..=63).contains(&n) || (n == 64 && password.chars().all(|c| c.is_ascii_hexdigit()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    Down,
    Connecting,
    Up,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiDevice {
    pub device: String,
    pub interface: String,
    pub link: Link,
    /// Networks in range, the connected one first, then saved, then strongest.
    pub networks: Vec<Network>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// Signal 0-100.
    pub strength: u8,
    /// Needs a password (or more) to join.
    pub secured: bool,
    /// What joining asks for.
    pub security: Security,
    /// This radio is connected to it now.
    pub active: bool,
    /// A saved connection exists, so joining needs no questions.
    pub saved: bool,
    /// The access point to join through (the strongest with this name).
    pub access_point: String,
}

impl State {
    /// The connected Wi-Fi network's strength, if any radio is connected.
    pub fn wifi_strength(&self) -> Option<u8> {
        self.wifi.iter().flat_map(|d| &d.networks).find(|n| n.active).map(|n| n.strength)
    }

    pub fn wired_up(&self) -> bool {
        self.wired.iter().any(|w| w.link == Link::Up)
    }
}

fn link(state: u32) -> Link {
    if state == STATE_ACTIVATED {
        Link::Up
    } else if STATE_CONNECTING.contains(&state) {
        Link::Connecting
    } else {
        Link::Down
    }
}

/// Saved Wi-Fi connections, by network name.
async fn saved_wifi(conn: &Connection) -> HashMap<Vec<u8>, String> {
    let mut out = HashMap::new();
    let Ok(reply) = conn.call_method(Some(NM), SETTINGS_PATH, Some("org.freedesktop.NetworkManager.Settings"), "ListConnections", &()).await else {
        return out;
    };
    let paths: Vec<OwnedObjectPath> = reply.body().deserialize().unwrap_or_default();
    for path in paths {
        let Ok(reply) = conn
            .call_method(Some(NM), path.as_str(), Some("org.freedesktop.NetworkManager.Settings.Connection"), "GetSettings", &())
            .await
        else {
            continue;
        };
        let settings: HashMap<String, HashMap<String, OwnedValue>> = reply.body().deserialize().unwrap_or_default();
        let is_wifi = settings.get("connection").map(|c| util::get_string(c, "type") == "802-11-wireless").unwrap_or(false);
        if let (true, Some(w)) = (is_wifi, settings.get("802-11-wireless")) {
            let ssid = get_bytes(w, "ssid");
            if !ssid.is_empty() {
                out.insert(ssid, path.to_string());
            }
        }
    }
    out
}

pub async fn snapshot() -> State {
    let Some(conn) = util::system().await else { return State::default() };
    let manager = util::props(&conn, NM, NM_PATH, NM).await;
    if manager.is_empty() {
        return State::default();
    }
    let mut state = State { available: true, wifi_enabled: get_bool(&manager, "WirelessEnabled"), ..State::default() };
    let saved = saved_wifi(&conn).await;
    for path in get_paths(&manager, "Devices") {
        let dev = util::props(&conn, NM, &path, DEVICE).await;
        // Devices NetworkManager leaves alone (an access point, a VM bridge)
        // aren't the user's to pick.
        if !get_bool(&dev, "Managed") {
            continue;
        }
        let interface = get_string(&dev, "Interface");
        let link = link(get_u32(&dev, "State"));
        match get_u32(&dev, "DeviceType") {
            TYPE_ETHERNET => {
                let wired = util::props(&conn, NM, &path, WIRED).await;
                state.wired.push(Wired {
                    device: path,
                    interface,
                    link,
                    carrier: get_bool(&wired, "Carrier"),
                    speed: get_u32(&wired, "Speed"),
                });
            }
            TYPE_WIFI => {
                let radio = util::props(&conn, NM, &path, WIRELESS).await;
                let active_ap = get_path(&radio, "ActiveAccessPoint");
                let mut by_name: HashMap<Vec<u8>, Network> = HashMap::new();
                for ap_path in get_paths(&radio, "AccessPoints") {
                    let ap = util::props(&conn, NM, &ap_path, AP).await;
                    let ssid = get_bytes(&ap, "Ssid");
                    if ssid.is_empty() {
                        continue; // hidden networks
                    }
                    let strength = get_u8(&ap, "Strength");
                    let sec = security(get_u32(&ap, "Flags"), get_u32(&ap, "WpaFlags"), get_u32(&ap, "RsnFlags"));
                    let secured = sec != Security::Open;
                    let active = active_ap.as_deref() == Some(ap_path.as_str()) && link == Link::Up;
                    let entry = by_name.entry(ssid.clone()).or_insert_with(|| Network {
                        ssid: String::from_utf8_lossy(&ssid).into_owned(),
                        saved: saved.contains_key(&ssid),
                        ..Network::default()
                    });
                    entry.secured |= secured;
                    if entry.security == Security::Open || sec == Security::Wpa {
                        entry.security = sec;
                    }
                    entry.active |= active;
                    if strength >= entry.strength || active {
                        entry.strength = entry.strength.max(strength);
                        entry.access_point = ap_path;
                    }
                }
                let mut networks: Vec<Network> = by_name.into_values().collect();
                sort_networks(&mut networks);
                state.wifi.push(WifiDevice { device: path, interface, link, networks });
            }
            _ => {}
        }
    }
    state
}

/// Connected first, then saved, then by signal, then by name.
fn sort_networks(networks: &mut [Network]) {
    networks.sort_by(|a, b| {
        b.active
            .cmp(&a.active)
            .then(b.saved.cmp(&a.saved))
            .then(b.strength.cmp(&a.strength))
            .then(a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()))
    });
}

pub(crate) async fn watch(mut tx: mpsc::Sender<crate::Update>) {
    let conn = util::system().await;
    let mut stream = match &conn {
        Some(c) => util::signals(c, MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(NM).unwrap().build().to_owned()).await,
        None => None,
    };
    let mut last = None;
    loop {
        if !util::send_if_changed(&mut tx, &mut last, snapshot().await, crate::Update::Network).await {
            return;
        }
        util::changed(stream.as_mut(), Duration::from_secs(10)).await;
    }
}

/// Switch Wi-Fi on or off.
pub async fn set_wifi_enabled(on: bool) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    util::set_prop(&conn, NM, NM_PATH, NM, "WirelessEnabled", Value::from(on)).await
}

/// Ask a radio to look for networks again.
pub async fn scan(device: String) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let options: HashMap<&str, Value> = HashMap::new();
    conn.call_method(Some(NM), device.as_str(), Some(WIRELESS), "RequestScan", &(options,)).await?;
    Ok(())
}

/// How joining a network went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Connected,
    /// A secured network that isn't saved: ask for its password.
    NeedsPassword,
    /// It needs more than a password (enterprise, WEP): network settings.
    NeedsSettings,
    /// The network turned the password down (a new one is not kept).
    WrongPassword,
    /// It failed for another reason, or took too long.
    Failed,
}

/// Join a network with its saved connection, or a new one for open networks,
/// and wait until it connects or fails. Secured networks that aren't saved
/// need [`join_with_password`].
pub async fn join(device: String, network: Network) -> zbus::Result<Join> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let saved = saved_wifi(&conn).await;
    let dev = ObjectPath::try_from(device.as_str())?;
    let ap = ObjectPath::try_from(network.access_point.as_str())?;
    if let Some(connection) = saved.get(network.ssid.as_bytes()) {
        let c = ObjectPath::try_from(connection.as_str())?;
        let changes = device_changes(&conn, &device).await;
        let reply = conn.call_method(Some(NM), NM_PATH, Some(NM), "ActivateConnection", &(c, dev, ap)).await?;
        let active: OwnedObjectPath = reply.body().deserialize()?;
        // A saved password that stopped working: the bar asks for a new one.
        return Ok(wait_for(changes, &conn, active.as_str()).await);
    }
    if network.security.takes_password() {
        return Ok(Join::NeedsPassword);
    }
    if network.secured {
        return Ok(Join::NeedsSettings);
    }
    let settings: HashMap<&str, HashMap<&str, Value>> = HashMap::new();
    let changes = device_changes(&conn, &device).await;
    let reply = conn.call_method(Some(NM), NM_PATH, Some(NM), "AddAndActivateConnection", &(settings, dev, ap)).await?;
    let (new, active): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize()?;
    let outcome = wait_for(changes, &conn, active.as_str()).await;
    if outcome != Join::Connected {
        let _ = conn.call_method(Some(NM), new.as_str(), Some(CONNECTION), "Delete", &()).await;
    }
    Ok(outcome)
}

/// Join a WPA network with its password and wait until it connects or fails.
/// A connection that works is saved for next time (replacing an older saved
/// one for the same network); one that fails is removed, so the next try asks
/// again.
pub async fn join_with_password(device: String, network: Network, password: String) -> zbus::Result<Join> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    // Like nmcli: give the password and let NetworkManager fill in WPA or
    // WPA2 from the access point; WPA3-only networks need SAE named.
    let mut security: HashMap<&str, Value> = HashMap::from([("psk", Value::from(password))]);
    if network.security == Security::Wpa3 {
        security.insert("key-mgmt", Value::from("sae"));
    }
    let settings: HashMap<&str, HashMap<&str, Value>> = HashMap::from([("802-11-wireless-security", security)]);
    add_and_wait(&conn, settings, &device, &network.access_point, network.ssid.as_bytes()).await
}

/// Add a connection, activate it, and wait: kept if it connects (replacing
/// an older saved one for the same network), removed if it doesn't.
async fn add_and_wait(conn: &Connection, settings: HashMap<&str, HashMap<&str, Value<'_>>>, device: &str, access_point: &str, ssid: &[u8]) -> zbus::Result<Join> {
    let dev = ObjectPath::try_from(device)?;
    let ap = ObjectPath::try_from(access_point)?;
    let old = saved_wifi(conn).await.remove(ssid);
    let changes = device_changes(conn, device).await;
    let reply = conn.call_method(Some(NM), NM_PATH, Some(NM), "AddAndActivateConnection", &(settings, dev, ap)).await?;
    let (new, active): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize()?;
    let outcome = wait_for(changes, conn, active.as_str()).await;
    let stale = if outcome == Join::Connected { old } else { Some(new.to_string()) };
    if let Some(path) = stale {
        let _ = conn.call_method(Some(NM), path.as_str(), Some(CONNECTION), "Delete", &()).await;
    }
    Ok(outcome)
}

/// The inner method of WPA Enterprise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eap {
    /// PEAP with MSCHAPv2 inside (the most common at work and school).
    #[default]
    Peap,
    /// TTLS with MSCHAPv2 inside.
    Ttls,
}

/// What joining a network by name takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Credentials {
    /// An open network.
    None,
    /// WPA/WPA2 (or WPA3 with `wpa3`) personal.
    Password { password: String, wpa3: bool },
    /// WPA/WPA2 Enterprise: a username and password. With a domain, the
    /// network's certificate is checked against the system's certificate
    /// authorities and must belong to that domain; without one it isn't
    /// checked.
    Enterprise { eap: Eap, identity: String, password: String, domain: String },
}

/// The settings NetworkManager needs to join a network by name.
fn settings_for<'a>(ssid: &'a str, hidden: bool, credentials: &'a Credentials) -> HashMap<&'static str, HashMap<&'static str, Value<'a>>> {
    let mut wireless: HashMap<&str, Value> = HashMap::from([("ssid", Value::from(ssid.as_bytes().to_vec()))]);
    if hidden {
        wireless.insert("hidden", Value::from(true));
    }
    let mut settings = HashMap::from([("802-11-wireless", wireless)]);
    match credentials {
        Credentials::None => {}
        Credentials::Password { password, wpa3 } => {
            settings.insert(
                "802-11-wireless-security",
                HashMap::from([("key-mgmt", Value::from(if *wpa3 { "sae" } else { "wpa-psk" })), ("psk", Value::from(password.as_str()))]),
            );
        }
        Credentials::Enterprise { eap, identity, password, domain } => {
            settings.insert("802-11-wireless-security", HashMap::from([("key-mgmt", Value::from("wpa-eap"))]));
            let method = match eap {
                Eap::Peap => "peap",
                Eap::Ttls => "ttls",
            };
            let mut x = HashMap::from([
                ("eap", Value::from(vec![method])),
                ("identity", Value::from(identity.as_str())),
                ("password", Value::from(password.as_str())),
                ("phase2-auth", Value::from("mschapv2")),
            ]);
            if !domain.trim().is_empty() {
                x.insert("domain-suffix-match", Value::from(domain.trim()));
                x.insert("system-ca-certs", Value::from(true));
            }
            settings.insert("802-1x", x);
        }
    }
    settings
}

/// Join a network by name (a hidden one, or one that needs more than a
/// password) and wait until it connects or fails; kept only if it works.
pub async fn join_by_name(device: String, ssid: String, hidden: bool, credentials: Credentials) -> zbus::Result<Join> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let settings = settings_for(&ssid, hidden, &credentials);
    add_and_wait(&conn, settings, &device, "/", ssid.as_bytes()).await
}

/// A saved Wi-Fi network, in range or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub ssid: String,
    /// Its NetworkManager connection.
    pub path: String,
}

/// Every saved Wi-Fi network, by name.
pub async fn saved_networks() -> Vec<Saved> {
    let Some(conn) = util::system().await else { return Vec::new() };
    let mut out: Vec<Saved> = saved_wifi(&conn).await.into_iter().map(|(ssid, path)| Saved { ssid: String::from_utf8_lossy(&ssid).into_owned(), path }).collect();
    out.sort_by(|a, b| a.ssid.to_lowercase().cmp(&b.ssid.to_lowercase()));
    out
}

/// Forget a saved network by its connection.
pub async fn forget_saved(path: String) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    conn.call_method(Some(NM), path.as_str(), Some(CONNECTION), "Delete", &()).await?;
    Ok(())
}

/// A connected device's addresses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    /// Hardware (MAC) address.
    pub mac: String,
    /// IPv4 addresses with their prefix, "192.168.1.20/24".
    pub ipv4: Vec<String>,
    pub gateway: String,
    pub dns: Vec<String>,
    /// IPv6 addresses with their prefix.
    pub ipv6: Vec<String>,
}

fn dicts(p: &util::Props, key: &str) -> Vec<util::Props> {
    p.get(key).and_then(|v| Vec::<util::Props>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default()
}

fn addresses(p: &util::Props) -> Vec<String> {
    dicts(p, "AddressData").iter().map(|a| format!("{}/{}", get_string(a, "address"), get_u32(a, "prefix"))).collect()
}

/// The addresses a device has now (empty while it isn't connected).
pub async fn details(device: String) -> Details {
    let Some(conn) = util::system().await else { return Details::default() };
    let dev = util::props(&conn, NM, &device, DEVICE).await;
    let mut d = Details { mac: get_string(&dev, "HwAddress"), ..Details::default() };
    if let Some(ip4) = get_path(&dev, "Ip4Config").filter(|p| p != "/") {
        let c = util::props(&conn, NM, &ip4, "org.freedesktop.NetworkManager.IP4Config").await;
        d.ipv4 = addresses(&c);
        d.gateway = get_string(&c, "Gateway");
        d.dns = dicts(&c, "NameserverData").iter().map(|n| get_string(n, "address")).collect();
    }
    if let Some(ip6) = get_path(&dev, "Ip6Config").filter(|p| p != "/") {
        let c = util::props(&conn, NM, &ip6, "org.freedesktop.NetworkManager.IP6Config").await;
        // Link-local addresses aren't worth showing.
        d.ipv6 = addresses(&c).into_iter().filter(|a| !a.to_lowercase().starts_with("fe80")).collect();
    }
    d
}

/// How a connection gets its IPv4 address.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IpSettings {
    /// Set by hand rather than from the network (DHCP).
    pub manual: bool,
    pub address: String,
    pub prefix: u32,
    pub gateway: String,
    pub dns: Vec<String>,
}

impl IpSettings {
    /// What is wrong with manual settings, if anything.
    pub fn problem(&self) -> Option<String> {
        if !self.manual {
            return self.dns.iter().find(|d| d.parse::<std::net::Ipv4Addr>().is_err()).map(|d| format!("{d} isn't an IPv4 address"));
        }
        if self.address.parse::<std::net::Ipv4Addr>().is_err() {
            return Some("The address should look like 192.168.1.20".into());
        }
        if !(1..=32).contains(&self.prefix) {
            return Some("The prefix should be 1 to 32 (24 is usual)".into());
        }
        if !self.gateway.is_empty() && self.gateway.parse::<std::net::Ipv4Addr>().is_err() {
            return Some("The gateway should look like 192.168.1.1".into());
        }
        self.dns.iter().find(|d| d.parse::<std::net::Ipv4Addr>().is_err()).map(|d| format!("{d} isn't an IPv4 address"))
    }
}

/// The saved connection a device is using now.
async fn connection_of(conn: &Connection, device: &str) -> Option<String> {
    let dev = util::props(conn, NM, device, DEVICE).await;
    let active = get_path(&dev, "ActiveConnection").filter(|p| p != "/")?;
    get_path(&util::props(conn, NM, &active, ACTIVE).await, "Connection").filter(|p| p != "/")
}

type ConnSettings = HashMap<String, HashMap<String, OwnedValue>>;

async fn get_settings(conn: &Connection, path: &str) -> zbus::Result<ConnSettings> {
    let reply = conn.call_method(Some(NM), path, Some(CONNECTION), "GetSettings", &()).await?;
    Ok(reply.body().deserialize()?)
}

/// IPv4 addresses are stored as u32s in network byte order.
fn dns_from(values: &[u32]) -> Vec<String> {
    values.iter().map(|v| std::net::Ipv4Addr::from(v.to_ne_bytes()).to_string()).collect()
}

fn dns_to(addresses: &[String]) -> Vec<u32> {
    addresses.iter().filter_map(|a| a.parse::<std::net::Ipv4Addr>().ok()).map(|ip| u32::from_ne_bytes(ip.octets())).collect()
}

/// The IPv4 settings of the connection a device is using (None: not connected).
pub async fn ip_settings(device: String) -> Option<IpSettings> {
    let conn = util::system().await?;
    let path = connection_of(&conn, &device).await?;
    let settings = get_settings(&conn, &path).await.ok()?;
    let ipv4 = settings.get("ipv4").cloned().unwrap_or_default();
    let address = dicts(&ipv4, "address-data").into_iter().next();
    let dns = ipv4.get("dns").and_then(|v| Vec::<u32>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default();
    Some(IpSettings {
        manual: get_string(&ipv4, "method") == "manual",
        address: address.as_ref().map(|a| get_string(a, "address")).unwrap_or_default(),
        prefix: address.as_ref().map(|a| get_u32(a, "prefix")).unwrap_or(24),
        gateway: get_string(&ipv4, "gateway"),
        dns: dns_from(&dns),
    })
}

fn owned(v: Value<'_>) -> zbus::Result<OwnedValue> {
    Ok(OwnedValue::try_from(v)?)
}

/// Change how the connection a device is using gets its IPv4 address, save
/// it, and connect again with it. Saved passwords are kept.
pub async fn set_ip_settings(device: String, ip: IpSettings) -> zbus::Result<()> {
    if let Some(problem) = ip.problem() {
        return Err(zbus::Error::Failure(problem));
    }
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let path = connection_of(&conn, &device).await.ok_or(zbus::Error::Failure("not connected".into()))?;
    let mut settings = get_settings(&conn, &path).await?;
    // Update replaces the whole connection, secrets too: carry them over.
    for section in ["802-11-wireless-security", "802-1x"] {
        if settings.contains_key(section) {
            if let Ok(reply) = conn.call_method(Some(NM), path.as_str(), Some(CONNECTION), "GetSecrets", &(section,)).await {
                let secrets: ConnSettings = reply.body().deserialize().unwrap_or_default();
                for (name, values) in secrets {
                    settings.entry(name).or_default().extend(values);
                }
            }
        }
    }
    let ipv4 = settings.entry("ipv4".into()).or_default();
    for key in ["method", "address-data", "addresses", "gateway", "dns", "dns-data", "ignore-auto-dns"] {
        ipv4.remove(key);
    }
    if ip.manual {
        ipv4.insert("method".into(), owned(Value::from("manual"))?);
        let address: HashMap<String, Value> = HashMap::from([("address".to_string(), Value::from(ip.address.clone())), ("prefix".to_string(), Value::from(ip.prefix))]);
        ipv4.insert("address-data".into(), owned(Value::from(vec![address]))?);
        if !ip.gateway.is_empty() {
            ipv4.insert("gateway".into(), owned(Value::from(ip.gateway.clone()))?);
        }
    } else {
        ipv4.insert("method".into(), owned(Value::from("auto"))?);
    }
    if !ip.dns.is_empty() {
        ipv4.insert("dns".into(), owned(Value::from(dns_to(&ip.dns)))?);
        // Your own DNS servers instead of the network's.
        ipv4.insert("ignore-auto-dns".into(), owned(Value::from(true))?);
    }
    conn.call_method(Some(NM), path.as_str(), Some(CONNECTION), "Update", &(settings,)).await?;
    let c = ObjectPath::try_from(path.as_str())?;
    let dev = ObjectPath::try_from(device.as_str())?;
    let none = ObjectPath::try_from("/")?;
    conn.call_method(Some(NM), NM_PATH, Some(NM), "ActivateConnection", &(c, dev, none)).await?;
    Ok(())
}

/// The device's state changes (new state, old state, reason), so a failure
/// comes with its reason. Start listening before activating.
async fn device_changes(conn: &Connection, device: &str) -> Option<MessageStream> {
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(NM)
        .and_then(|r| r.path(device.to_string()))
        .and_then(|r| r.interface(DEVICE))
        .and_then(|r| r.member("StateChanged"))
        .ok()?
        .build();
    util::signals(conn, rule.to_owned()).await
}

/// What a device state change means for joining, if anything.
fn verdict(msg: &zbus::Message) -> Option<Join> {
    const ACTIVATED: u32 = 100;
    const FAILED: u32 = 120;
    let (new, _old, reason): (u32, u32, u32) = msg.body().deserialize().ok()?;
    match new {
        ACTIVATED => Some(Join::Connected),
        FAILED => Some(failure(reason)),
        _ => None,
    }
}

/// Watch an activation until it connects, fails, or 45 seconds pass: from the
/// device's signals, and the activation's own state as a fallback.
async fn wait_for(mut changes: Option<MessageStream>, conn: &Connection, active: &str) -> Join {
    const ACTIVATED: u32 = 2;
    const DEACTIVATED: u32 = 4;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    loop {
        let next = async {
            match changes.as_mut() {
                Some(s) => s.next().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            msg = next => {
                if let Some(v) = msg.and_then(|m| m.ok()).and_then(|m| verdict(&m)) {
                    return v;
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(500)) => {
                let a = util::props(conn, NM, active, ACTIVE).await;
                let state = get_u32(&a, "State");
                if state == ACTIVATED {
                    return Join::Connected;
                }
                if a.is_empty() || state == DEACTIVATED {
                    // Gone: the device's signal says why, if it is still queued.
                    if let Some(s) = changes.as_mut() {
                        while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_millis(200), s.next()).await {
                            if let Some(v) = verdict(&m) {
                                return v;
                            }
                        }
                    }
                    return Join::Failed;
                }
            }
            _ = tokio::time::sleep_until(deadline) => return Join::Failed,
        }
    }
}

/// NetworkManager device state reasons that mean the password was wrong: no
/// (more) secrets, or the supplicant gave up on the handshake.
fn failure(reason: u32) -> Join {
    match reason {
        7..=11 => Join::WrongPassword,
        _ => Join::Failed,
    }
}

/// Forget a saved network (it asks for its password again next time).
pub async fn forget(network: Network) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    if let Some(path) = saved_wifi(&conn).await.get(network.ssid.as_bytes()) {
        conn.call_method(Some(NM), path.as_str(), Some(CONNECTION), "Delete", &()).await?;
    }
    Ok(())
}

/// Disconnect a device (wired or Wi-Fi) until it is connected again.
pub async fn disconnect(device: String) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    conn.call_method(Some(NM), device.as_str(), Some(DEVICE), "Disconnect", &()).await?;
    Ok(())
}

/// Bring a wired link back up with its usual connection.
pub async fn connect_wired(device: String) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let dev = ObjectPath::try_from(device.as_str())?;
    let none = ObjectPath::try_from("/")?;
    conn.call_method(Some(NM), NM_PATH, Some(NM), "ActivateConnection", &(none.clone(), dev, none)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(ssid: &str, strength: u8, active: bool, saved: bool) -> Network {
        Network { ssid: ssid.into(), strength, active, saved, ..Network::default() }
    }

    #[test]
    fn connected_then_saved_then_strongest() {
        let mut v = vec![net("cafe", 90, false, false), net("home", 40, false, true), net("work", 60, true, true), net("Attic", 90, false, false)];
        sort_networks(&mut v);
        let order: Vec<&str> = v.iter().map(|n| n.ssid.as_str()).collect();
        assert_eq!(order, ["work", "home", "Attic", "cafe"]);
    }

    #[test]
    fn security_from_access_point_flags() {
        assert_eq!(security(0, 0, 0), Security::Open);
        assert_eq!(security(1, 0, 0), Security::Other); // WEP
        assert_eq!(security(1, 0, 0x100 | 0x8), Security::Wpa);
        assert_eq!(security(1, 0, 0x100 | 0x400), Security::Wpa); // WPA2/WPA3 mixed
        assert_eq!(security(1, 0, 0x400), Security::Wpa3);
        assert_eq!(security(1, 0, 0x200), Security::Other); // enterprise
        assert_eq!(security(0, 0, 0x800), Security::Open); // OWE
    }

    #[test]
    fn passwords_that_fit_wpa() {
        assert!(!password_fits("short"));
        assert!(password_fits("brasa-test-wifi"));
        assert!(!password_fits(&"x".repeat(64)));
        assert!(password_fits(&"ab12".repeat(16)));
        assert_eq!(failure(7), Join::WrongPassword);
        assert_eq!(failure(53), Join::Failed);
    }

    #[test]
    fn join_by_name_settings() {
        let personal = Credentials::Password { password: "brasa-test-wifi".into(), wpa3: false };
        let hidden = settings_for("Attic", true, &personal);
        assert_eq!(hidden["802-11-wireless"]["hidden"], Value::from(true));
        assert_eq!(hidden["802-11-wireless-security"]["key-mgmt"], Value::from("wpa-psk"));
        let work = Credentials::Enterprise { eap: Eap::Ttls, identity: "me".into(), password: "pw".into(), domain: "radius.example.org".into() };
        let s = settings_for("Work", false, &work);
        assert_eq!(s["802-1x"]["eap"], Value::from(vec!["ttls"]));
        assert_eq!(s["802-1x"]["system-ca-certs"], Value::from(true));
        assert!(!s["802-11-wireless"].contains_key("hidden"));
        let open = settings_for("Cafe", false, &Credentials::None);
        assert!(!open.contains_key("802-11-wireless-security"));
    }

    #[test]
    fn ip_settings_are_checked_and_dns_round_trips() {
        let mut ip = IpSettings { manual: true, address: "10.0.2.15".into(), prefix: 24, gateway: "10.0.2.2".into(), dns: vec!["10.0.2.3".into()] };
        assert_eq!(ip.problem(), None);
        assert_eq!(dns_from(&dns_to(&ip.dns)), ip.dns);
        ip.prefix = 40;
        assert!(ip.problem().is_some());
        ip.prefix = 24;
        ip.address = "10.0.2".into();
        assert!(ip.problem().is_some());
        assert_eq!(IpSettings::default().problem(), None);
    }

    #[test]
    fn device_states_map_to_links() {
        assert_eq!(link(100), Link::Up);
        assert_eq!(link(70), Link::Connecting);
        assert_eq!(link(30), Link::Down);
        assert_eq!(link(20), Link::Down);
    }
}
