//! Battery (UPower's combined display device) and power profiles
//! (power-profiles-daemon). Machines without a battery report none, and the
//! bar shows no battery icon.

use std::time::Duration;

use futures::channel::mpsc;
use zbus::{
    zvariant::{OwnedValue, Value},
    MatchRule,
};

use crate::util::{self, get_bool, get_f64, get_i64, get_string, get_u32};

const UPOWER: &str = "org.freedesktop.UPower";
const DISPLAY: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const UPOWER_DEVICE: &str = "org.freedesktop.UPower.Device";
const PROFILES: &str = "net.hadess.PowerProfiles";
const PROFILES_PATH: &str = "/net/hadess/PowerProfiles";

/// UPower device type for batteries.
const TYPE_BATTERY: u32 = 2;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub battery: Option<Battery>,
    /// The power profile in use ("power-saver", "balanced", "performance"),
    /// if power-profiles-daemon runs.
    pub profile: Option<String>,
    /// The profiles this machine offers.
    pub profiles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Battery {
    /// Charge 0-100.
    pub percent: u8,
    pub charging: bool,
    /// On mains power and full.
    pub full: bool,
    /// Minutes until empty (discharging) or full (charging), when known.
    pub minutes_left: Option<u32>,
}

pub async fn snapshot() -> State {
    let Some(conn) = util::system().await else { return State::default() };
    let mut state = State::default();
    let d = util::props(&conn, UPOWER, DISPLAY, UPOWER_DEVICE).await;
    if get_bool(&d, "IsPresent") && get_u32(&d, "Type") == TYPE_BATTERY {
        // UPower states: 1 charging, 2 discharging, 4 fully charged.
        let s = get_u32(&d, "State");
        let secs = if s == 1 { get_i64(&d, "TimeToFull") } else { get_i64(&d, "TimeToEmpty") };
        state.battery = Some(Battery {
            percent: get_f64(&d, "Percentage").round().clamp(0.0, 100.0) as u8,
            charging: s == 1,
            full: s == 4,
            minutes_left: (secs > 0).then_some((secs / 60) as u32),
        });
    }
    let p = util::props(&conn, PROFILES, PROFILES_PATH, PROFILES).await;
    if !p.is_empty() {
        state.profile = Some(get_string(&p, "ActiveProfile"));
        let list: Vec<std::collections::HashMap<String, OwnedValue>> =
            p.get("Profiles").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
        state.profiles = list.iter().map(|m| get_string(m, "Profile")).filter(|s| !s.is_empty()).collect();
    }
    state
}

pub(crate) async fn watch(mut tx: mpsc::Sender<crate::Update>) {
    let conn = util::system().await;
    let mut stream = match &conn {
        Some(c) => {
            util::signals(
                c,
                MatchRule::builder()
                    .msg_type(zbus::message::Type::Signal)
                    .path_namespace("/org/freedesktop/UPower")
                    .unwrap()
                    .build()
                    .to_owned(),
            )
            .await
        }
        None => None,
    };
    let mut last = None;
    loop {
        if !util::send_if_changed(&mut tx, &mut last, snapshot().await, crate::Update::Power).await {
            return;
        }
        util::changed(stream.as_mut(), Duration::from_secs(30)).await;
    }
}

pub async fn set_profile(profile: String) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    util::set_prop(&conn, PROFILES, PROFILES_PATH, PROFILES, "ActiveProfile", Value::from(profile)).await
}
