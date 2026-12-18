//! The time zone, through systemd's timedated (org.freedesktop.timedate1):
//! which zone is set, every zone there is, and changing it (polkit may ask
//! for an administrator's password, through Brasa's admin prompt).

use crate::util;

const DEST: &str = "org.freedesktop.timedate1";
const PATH: &str = "/org/freedesktop/timedate1";
const IFACE: &str = "org.freedesktop.timedate1";

async fn proxy() -> Result<zbus::Proxy<'static>, String> {
    let conn = util::system().await.ok_or("No system bus")?;
    zbus::Proxy::new(&conn, DEST, PATH, IFACE).await.map_err(|e| e.to_string())
}

/// The zone set now ("Europe/London"), or None when there is none (UTC).
pub async fn zone() -> Option<String> {
    let zone: String = proxy().await.ok()?.get_property("Timezone").await.ok()?;
    (!zone.is_empty()).then_some(zone)
}

/// Every zone timedated knows, sorted.
pub async fn zones() -> Vec<String> {
    let Ok(p) = proxy().await else { return Vec::new() };
    let mut zones: Vec<String> = p.call("ListTimezones", &()).await.unwrap_or_default();
    zones.sort();
    zones
}

/// Change the zone (`true`: polkit may ask for a password).
pub async fn set_zone(zone: String) -> Result<(), String> {
    proxy().await?.call::<_, _, ()>("SetTimezone", &(zone.as_str(), true)).await.map_err(|e| match e {
        zbus::Error::MethodError(name, _, _) if name.as_str().ends_with("NotAuthorized") || name.as_str().ends_with("AuthenticationFailed") => {
            "Not changed: an administrator's password is needed.".to_string()
        }
        e => format!("Not changed: {e}"),
    })
}

/// "Europe/London" read as "London, Europe" for lists ("America/Argentina/
/// Buenos_Aires" as "Buenos Aires, Argentina, America").
pub fn readable(zone: &str) -> String {
    let mut parts: Vec<String> = zone.split('/').map(|p| p.replace('_', " ")).collect();
    parts.reverse();
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_read_city_first() {
        assert_eq!(readable("Europe/London"), "London, Europe");
        assert_eq!(readable("America/Argentina/Buenos_Aires"), "Buenos Aires, Argentina, America");
        assert_eq!(readable("UTC"), "UTC");
    }
}
