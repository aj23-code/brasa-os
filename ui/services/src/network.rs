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
    let dev = ObjectPath::try_from(device.as_str())?;
    let ap = ObjectPath::try_from(network.access_point.as_str())?;
    // Like nmcli: give the password and let NetworkManager fill in WPA or
    // WPA2 from the access point; WPA3-only networks need SAE named.
    let mut security: HashMap<&str, Value> = HashMap::from([("psk", Value::from(password))]);
    if network.security == Security::Wpa3 {
        security.insert("key-mgmt", Value::from("sae"));
    }
    let settings: HashMap<&str, HashMap<&str, Value>> = HashMap::from([("802-11-wireless-security", security)]);
    let old = saved_wifi(&conn).await.remove(network.ssid.as_bytes());
    let changes = device_changes(&conn, &device).await;
    let reply = conn.call_method(Some(NM), NM_PATH, Some(NM), "AddAndActivateConnection", &(settings, dev, ap)).await?;
    let (new, active): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize()?;
    let outcome = wait_for(changes, &conn, active.as_str()).await;
    let stale = if outcome == Join::Connected { old } else { Some(new.to_string()) };
    if let Some(path) = stale {
        let _ = conn.call_method(Some(NM), path.as_str(), Some(CONNECTION), "Delete", &()).await;
    }
    Ok(outcome)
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
    fn device_states_map_to_links() {
        assert_eq!(link(100), Link::Up);
        assert_eq!(link(70), Link::Connecting);
        assert_eq!(link(30), Link::Down);
        assert_eq!(link(20), Link::Down);
    }
}
