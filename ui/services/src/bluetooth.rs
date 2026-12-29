//! Bluetooth through BlueZ: the adapter's power switch, paired devices,
//! devices nearby while looking for them, and pairing. [`agent`] is the
//! pairing agent: BlueZ asks it to confirm a code, show a passkey or take a
//! PIN typed here, and the bar shows the question.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures::{
    channel::{mpsc, oneshot},
    Stream, StreamExt,
};
use zbus::{
    interface,
    zvariant::{ObjectPath, OwnedObjectPath, Value},
    Connection, MatchRule,
};

use crate::util::{self, get_bool, get_string, get_u8, Props};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const AGENT_MANAGER: &str = "org.bluez.AgentManager1";
const AGENT_PATH: &str = "/org/brasa/BluetoothAgent";
/// Nearby devices listed while looking.
pub const NEARBY: usize = 8;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// An adapter exists (and BlueZ is running).
    pub available: bool,
    pub powered: bool,
    pub adapter: String,
    /// What other devices see this computer as.
    pub name: String,
    /// The adapter is looking for devices.
    pub discovering: bool,
    /// Paired devices, connected ones first.
    pub devices: Vec<Device>,
    /// Devices in range that aren't paired and have a name, nearest first.
    pub nearby: Vec<Device>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub path: String,
    pub name: String,
    /// BlueZ's icon name (audio-headset, input-keyboard, phone, ...).
    pub kind: String,
    pub connected: bool,
    /// Battery level, when the device reports one.
    pub battery: Option<u8>,
    /// Signal strength in dBm, while looking (higher is nearer).
    pub rssi: Option<i16>,
}

impl State {
    pub fn any_connected(&self) -> bool {
        self.devices.iter().any(|d| d.connected)
    }
}

type Objects = HashMap<OwnedObjectPath, HashMap<String, Props>>;

pub async fn snapshot() -> State {
    let Some(conn) = util::system().await else { return State::default() };
    let Ok(reply) = conn.call_method(Some(BLUEZ), "/", Some("org.freedesktop.DBus.ObjectManager"), "GetManagedObjects", &()).await else {
        return State::default();
    };
    let objects: Objects = reply.body().deserialize().unwrap_or_default();
    let mut state = State::default();
    let mut paths: Vec<&OwnedObjectPath> = objects.keys().collect();
    paths.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    for path in paths {
        let ifaces = &objects[path];
        if let (false, Some(a)) = (state.available, ifaces.get(ADAPTER)) {
            state.available = true;
            state.powered = get_bool(a, "Powered");
            state.discovering = get_bool(a, "Discovering");
            state.adapter = path.to_string();
            state.name = Some(get_string(a, "Alias")).filter(|s| !s.is_empty()).unwrap_or_else(|| get_string(a, "Name"));
        }
        if let Some(d) = ifaces.get(DEVICE) {
            let paired = get_bool(d, "Paired");
            // Unnamed devices nearby (BlueZ calls them by their address) aren't
            // worth listing.
            if !paired && get_string(d, "Name").is_empty() {
                continue;
            }
            let name = Some(get_string(d, "Alias")).filter(|s| !s.is_empty()).unwrap_or_else(|| get_string(d, "Name"));
            let device = Device {
                path: path.to_string(),
                name,
                kind: get_string(d, "Icon"),
                connected: get_bool(d, "Connected"),
                battery: ifaces.get(BATTERY).map(|b| get_u8(b, "Percentage")),
                rssi: d.get("RSSI").and_then(|v| i16::try_from(v).ok()),
            };
            if paired {
                state.devices.push(device);
            } else {
                state.nearby.push(device);
            }
        }
    }
    state.devices.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    sort_nearby(&mut state.nearby);
    state
}

pub(crate) async fn watch(mut tx: mpsc::Sender<crate::Update>) {
    let conn = util::system().await;
    let mut stream = match &conn {
        Some(c) => util::signals(c, MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(BLUEZ).unwrap().build().to_owned()).await,
        None => None,
    };
    let mut last = None;
    loop {
        if !util::send_if_changed(&mut tx, &mut last, snapshot().await, crate::Update::Bluetooth).await {
            return;
        }
        // BlueZ may start later than the shell; the timer notices it.
        util::changed(stream.as_mut(), Duration::from_secs(15)).await;
    }
}

pub async fn set_powered(adapter: String, on: bool) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    util::set_prop(&conn, BLUEZ, &adapter, ADAPTER, "Powered", Value::from(on)).await
}

/// Change what other devices see this computer as.
pub async fn set_name(adapter: String, name: String) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    util::set_prop(&conn, BLUEZ, &adapter, ADAPTER, "Alias", Value::from(name)).await
}

/// Forget a paired device (it has to pair again to connect).
pub async fn remove(adapter: String, device: Device) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let path = ObjectPath::try_from(device.path.as_str())?;
    conn.call_method(Some(BLUEZ), adapter.as_str(), Some(ADAPTER), "RemoveDevice", &(path,)).await?;
    Ok(())
}

/// Nearest first (devices without a signal reading last), then by name.
fn sort_nearby(devices: &mut Vec<Device>) {
    devices.sort_by(|a, b| b.rssi.unwrap_or(i16::MIN).cmp(&a.rssi.unwrap_or(i16::MIN)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    devices.truncate(NEARBY);
}

/// Start or stop looking for devices nearby. BlueZ also stops when this
/// program exits.
pub async fn set_discovering(adapter: String, on: bool) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let method = if on { "StartDiscovery" } else { "StopDiscovery" };
    conn.call_method(Some(BLUEZ), adapter.as_str(), Some(ADAPTER), method, &()).await?;
    Ok(())
}

/// Pair with a nearby device (the agent may be asked to confirm a code),
/// trust it so it can reconnect by itself, then connect.
pub async fn pair(device: Device) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let path = device.path.as_str();
    conn.call_method(Some(BLUEZ), path, Some(DEVICE), "Pair", &()).await?;
    util::set_prop(&conn, BLUEZ, path, DEVICE, "Trusted", Value::from(true)).await?;
    // Some devices (a phone) pair but have nothing to connect to; that's fine.
    if let Err(e) = conn.call_method(Some(BLUEZ), path, Some(DEVICE), "Connect", &()).await {
        tracing::info!("paired {} but could not connect: {e}", device.name);
    }
    Ok(())
}

/// Connect a paired device, or disconnect it if it is connected.
pub async fn toggle(device: Device) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let method = if device.connected { "Disconnect" } else { "Connect" };
    conn.call_method(Some(BLUEZ), device.path.as_str(), Some(DEVICE), method, &()).await?;
    Ok(())
}

/// What the pairing agent needs from the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Does this code match the one on the device? (Answer yes or no.)
    Confirm(u32),
    /// Allow this device to pair? (Answer yes or no.)
    Allow,
    /// Type this passkey on the device (a keyboard); nothing to answer.
    TypePasskey(u32),
    /// Type this PIN on the device; nothing to answer.
    TypePin(String),
    /// Type the device's PIN here (older devices: often 0000 or 1234, or the
    /// one in its manual); answer with [`Agent::enter`].
    EnterPin,
    /// Type the 6-digit passkey the device shows here; answer with
    /// [`Agent::enter`].
    EnterPasskey,
}

/// What the person answered.
#[derive(Debug)]
enum Reply {
    Yes,
    No,
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub device: String,
    pub name: String,
    pub ask: Ask,
}

/// From the pairing agent.
#[derive(Clone, Debug)]
pub enum AgentEvent {
    /// Registered with BlueZ; answer requests through this.
    Ready(Agent),
    Ask(Request),
    /// Pairing ended (done, failed or cancelled): put the question away.
    Done,
}

/// The bar's side of the pairing agent.
#[derive(Clone, Debug)]
pub struct Agent {
    shared: Arc<Shared>,
}

impl Agent {
    /// Answer the open question (`Ask::Confirm` or `Ask::Allow`; no to any).
    pub fn answer(&self, yes: bool) {
        self.reply(if yes { Reply::Yes } else { Reply::No });
    }

    /// Answer `Ask::EnterPin` or `Ask::EnterPasskey` with what was typed.
    pub fn enter(&self, text: String) {
        self.reply(Reply::Text(text));
    }

    fn reply(&self, reply: Reply) {
        if let Some(tx) = self.shared.pending.lock().unwrap().take() {
            let _ = tx.send(reply);
        }
        let _ = self.shared.events.unbounded_send(AgentEvent::Done);
    }
}

/// A PIN as BlueZ takes it: 1 to 16 letters or digits.
pub fn valid_pin(pin: &str) -> bool {
    (1..=16).contains(&pin.len()) && pin.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A passkey: up to six digits.
pub fn parse_passkey(text: &str) -> Option<u32> {
    let t = text.trim();
    (!t.is_empty() && t.len() <= 6 && t.chars().all(|c| c.is_ascii_digit())).then(|| t.parse().ok()).flatten()
}

#[derive(Debug)]
struct Shared {
    pending: Mutex<Option<oneshot::Sender<Reply>>>,
    events: mpsc::UnboundedSender<AgentEvent>,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.bluez.Error")]
enum AgentError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Rejected(String),
    Canceled(String),
}

struct AgentServer(Arc<Shared>);

impl AgentServer {
    fn tell(&self, event: AgentEvent) {
        let _ = self.0.events.unbounded_send(event);
    }

    /// Show a question and wait for the answer (a minute at most).
    async fn ask(&self, device: &ObjectPath<'_>, ask: Ask) -> Result<Reply, AgentError> {
        let (tx, rx) = oneshot::channel();
        // A newer question replaces an unanswered one, which is turned down.
        *self.0.pending.lock().unwrap() = Some(tx);
        self.tell(AgentEvent::Ask(Request { device: device.to_string(), name: device_name(device).await, ask }));
        match tokio::time::timeout(Duration::from_secs(60), rx).await {
            Ok(Ok(Reply::No)) => Err(AgentError::Rejected("turned down".into())),
            Ok(Ok(reply)) => Ok(reply),
            _ => {
                self.tell(AgentEvent::Done);
                Err(AgentError::Canceled("no answer".into()))
            }
        }
    }
}

async fn device_name(device: &ObjectPath<'_>) -> String {
    let Some(conn) = util::system().await else { return String::new() };
    let d = util::props(&conn, BLUEZ, device.as_str(), DEVICE).await;
    Some(get_string(&d, "Alias")).filter(|s| !s.is_empty()).unwrap_or_else(|| get_string(&d, "Name"))
}

#[interface(name = "org.bluez.Agent1")]
impl AgentServer {
    async fn release(&self) {}

    /// Old devices that want a PIN typed here.
    async fn request_pin_code(&self, device: ObjectPath<'_>) -> Result<String, AgentError> {
        match self.ask(&device, Ask::EnterPin).await? {
            Reply::Text(pin) if valid_pin(&pin) => Ok(pin),
            _ => Err(AgentError::Rejected("no PIN".into())),
        }
    }

    async fn display_pin_code(&self, device: ObjectPath<'_>, pincode: String) {
        let name = device_name(&device).await;
        self.tell(AgentEvent::Ask(Request { device: device.to_string(), name, ask: Ask::TypePin(pincode) }));
    }

    /// Devices that show a passkey to type here.
    async fn request_passkey(&self, device: ObjectPath<'_>) -> Result<u32, AgentError> {
        match self.ask(&device, Ask::EnterPasskey).await? {
            Reply::Text(text) => parse_passkey(&text).ok_or_else(|| AgentError::Rejected("not a passkey".into())),
            _ => Err(AgentError::Rejected("no passkey".into())),
        }
    }

    async fn display_passkey(&self, device: ObjectPath<'_>, passkey: u32, _entered: u16) {
        let name = device_name(&device).await;
        self.tell(AgentEvent::Ask(Request { device: device.to_string(), name, ask: Ask::TypePasskey(passkey) }));
    }

    async fn request_confirmation(&self, device: ObjectPath<'_>, passkey: u32) -> Result<(), AgentError> {
        self.ask(&device, Ask::Confirm(passkey)).await.map(|_| ())
    }

    async fn request_authorization(&self, device: ObjectPath<'_>) -> Result<(), AgentError> {
        self.ask(&device, Ask::Allow).await.map(|_| ())
    }

    /// A device asks to use a service. BlueZ only asks for devices that
    /// aren't trusted; let paired ones through, turn the rest down.
    async fn authorize_service(&self, device: ObjectPath<'_>, _uuid: String) -> Result<(), AgentError> {
        let Some(conn) = util::system().await else { return Err(AgentError::Rejected("no system bus".into())) };
        if get_bool(&util::props(&conn, BLUEZ, device.as_str(), DEVICE).await, "Paired") {
            Ok(())
        } else {
            Err(AgentError::Rejected("not paired".into()))
        }
    }

    async fn cancel(&self) {
        self.0.pending.lock().unwrap().take();
        self.tell(AgentEvent::Done);
    }
}

/// Register the pairing agent with BlueZ (again whenever BlueZ restarts) and
/// pass on its questions. Must be polled on a tokio runtime.
pub fn agent() -> impl Stream<Item = AgentEvent> + Send + 'static {
    futures::stream::once(async {
        let (tx, rx) = mpsc::unbounded();
        let shared = Arc::new(Shared { pending: Mutex::new(None), events: tx });
        tokio::spawn(keep_registered(shared));
        rx
    })
    .flatten()
}

async fn keep_registered(shared: Arc<Shared>) {
    let built = zbus::connection::Builder::system().and_then(|b| b.serve_at(AGENT_PATH, AgentServer(shared.clone())));
    let conn = match built {
        Ok(b) => match b.build().await {
            Ok(c) => c,
            Err(e) => return tracing::warn!("no Bluetooth agent: {e}"),
        },
        Err(e) => return tracing::warn!("no Bluetooth agent: {e}"),
    };
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.DBus")
        .and_then(|r| r.member("NameOwnerChanged"))
        .and_then(|r| r.arg(0, BLUEZ))
        .map(|r| r.build().to_owned());
    let mut owner_changes = match rule {
        Ok(r) => util::signals(&conn, r).await,
        Err(_) => None,
    };
    // The bar can answer as soon as the agent is on the bus, whether or not
    // BlueZ has taken it yet.
    let _ = shared.events.unbounded_send(AgentEvent::Ready(Agent { shared: shared.clone() }));
    loop {
        match register(&conn).await {
            Ok(()) => {
                // Wait for BlueZ to restart, then register again.
                match owner_changes.as_mut() {
                    Some(s) => {
                        s.next().await;
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    None => return,
                }
            }
            // BlueZ isn't running (yet).
            Err(_) => tokio::time::sleep(Duration::from_secs(15)).await,
        }
        if shared.events.is_closed() {
            return;
        }
    }
}

async fn register(conn: &Connection) -> zbus::Result<()> {
    let path = ObjectPath::try_from(AGENT_PATH)?;
    conn.call_method(Some(BLUEZ), "/org/bluez", Some(AGENT_MANAGER), "RegisterAgent", &(&path, "KeyboardDisplay")).await?;
    conn.call_method(Some(BLUEZ), "/org/bluez", Some(AGENT_MANAGER), "RequestDefaultAgent", &(&path,)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, rssi: Option<i16>) -> Device {
        Device { name: name.into(), rssi, ..Device::default() }
    }

    #[test]
    fn nearest_first() {
        let mut v = vec![dev("far", Some(-80)), dev("unknown", None), dev("near", Some(-40)), dev("Also far", Some(-80))];
        sort_nearby(&mut v);
        let names: Vec<&str> = v.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["near", "Also far", "far", "unknown"]);
    }

    #[test]
    fn pins_and_passkeys() {
        assert!(valid_pin("0000") && valid_pin("abc123"));
        assert!(!valid_pin("") && !valid_pin("12 34") && !valid_pin("12345678901234567"));
        assert_eq!(parse_passkey(" 012345 "), Some(12345));
        assert_eq!(parse_passkey("1234567"), None);
        assert_eq!(parse_passkey("12a"), None);
        assert_eq!(parse_passkey(""), None);
    }
}
