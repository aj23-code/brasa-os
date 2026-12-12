//! Bluetooth through BlueZ: the adapter's power switch and the paired devices.

use std::{collections::HashMap, time::Duration};

use futures::channel::mpsc;
use zbus::{
    zvariant::{OwnedObjectPath, Value},
    MatchRule,
};

use crate::util::{self, get_bool, get_string, get_u8, Props};

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// An adapter exists (and BlueZ is running).
    pub available: bool,
    pub powered: bool,
    pub adapter: String,
    /// Paired devices, connected ones first.
    pub devices: Vec<Device>,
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
            state.adapter = path.to_string();
        }
        if let Some(d) = ifaces.get(DEVICE) {
            if !get_bool(d, "Paired") {
                continue;
            }
            let name = Some(get_string(d, "Alias")).filter(|s| !s.is_empty()).unwrap_or_else(|| get_string(d, "Name"));
            state.devices.push(Device {
                path: path.to_string(),
                name,
                kind: get_string(d, "Icon"),
                connected: get_bool(d, "Connected"),
                battery: ifaces.get(BATTERY).map(|b| get_u8(b, "Percentage")),
            });
        }
    }
    state.devices.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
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

/// Connect a paired device, or disconnect it if it is connected.
pub async fn toggle(device: Device) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let method = if device.connected { "Disconnect" } else { "Connect" };
    conn.call_method(Some(BLUEZ), device.path.as_str(), Some(DEVICE), method, &()).await?;
    Ok(())
}
