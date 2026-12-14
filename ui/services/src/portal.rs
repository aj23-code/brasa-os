//! Brasa's settings portal backend (`org.freedesktop.impl.portal.Settings`).
//!
//! Apps ask the desktop for its preferences through xdg-desktop-portal's
//! Settings portal: dark or light, the accent colour, and, for apps that draw
//! their own title bars (Firefox, GTK and GNOME apps), which window buttons to
//! show. This answers from Kindling, so those apps follow Brasa's look:
//!
//! | Namespace | Key | Value |
//! |---|---|---|
//! | `org.freedesktop.appearance` | `color-scheme` | 1 dark, 2 light (the look chosen in Settings) |
//! | `org.freedesktop.appearance` | `accent-color` | the accent colour's brand tone, as RGB 0-1 |
//! | `org.freedesktop.appearance` | `contrast` | 0 (normal) |
//! | `org.gnome.desktop.wm.preferences` | `button-layout` | minimise, maximise, close on the right |
//!
//! The last namespace is GNOME's name for the setting: it is simply where GTK
//! (and Firefox through it) looks for the button layout; nothing GNOME runs.
//!
//! When the look changes in Settings, the portal sends `SettingChanged` for
//! the colour scheme and accent, so open apps switch without restarting.

use std::collections::HashMap;

use zbus::{interface, zvariant::OwnedValue};

pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.brasa";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

/// Same order as Brasa's own title bars.
pub const BUTTON_LAYOUT: &str = "appmenu:minimize,maximize,close";

/// The settings, by namespace and key.
pub fn settings(mode: kindling::Mode) -> HashMap<&'static str, HashMap<&'static str, OwnedValue>> {
    let accent = mode.palette().accent.brand;
    let scheme: u32 = match mode {
        kindling::Mode::Dark => 1,
        kindling::Mode::Light => 2,
    };
    let value = |v: zbus::zvariant::Value<'_>| OwnedValue::try_from(v).expect("plain values convert");
    HashMap::from([
        (
            "org.freedesktop.appearance",
            HashMap::from([
                ("color-scheme", value(scheme.into())),
                ("accent-color", value((accent.r as f64, accent.g as f64, accent.b as f64).into())),
                ("contrast", value(0u32.into())),
            ]),
        ),
        ("org.gnome.desktop.wm.preferences", HashMap::from([("button-layout", value(BUTTON_LAYOUT.into()))])),
    ])
}


/// Does a namespace match one of the patterns an app asked for? Patterns are
/// names, or prefixes ending in `*`; none means all.
fn wanted(namespace: &str, patterns: &[String]) -> bool {
    patterns.is_empty()
        || patterns.iter().any(|p| p.is_empty() || p == namespace || p.strip_suffix('*').is_some_and(|prefix| namespace.starts_with(prefix)))
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.portal.Error")]
pub enum PortalError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotFound(String),
}

pub struct Settings {
    pub mode: kindling::Mode,
}

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl Settings {
    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }

    #[zbus(name = "ReadAll")]
    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, HashMap<String, OwnedValue>> {
        settings(self.mode)
            .into_iter()
            .filter(|(ns, _)| wanted(ns, &namespaces))
            .map(|(ns, keys)| (ns.to_string(), keys.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
            .collect()
    }

    fn read(&self, namespace: String, key: String) -> Result<OwnedValue, PortalError> {
        settings(self.mode)
            .remove(namespace.as_str())
            .and_then(|mut keys| keys.remove(key.as_str()))
            .ok_or_else(|| PortalError::NotFound(format!("{namespace} {key}")))
    }

    #[zbus(signal)]
    pub async fn setting_changed(emitter: &zbus::object_server::SignalEmitter<'_>, namespace: &str, key: &str, value: zbus::zvariant::Value<'_>) -> zbus::Result<()>;
}

/// The look changed: answer with it from now on and tell the apps listening.
pub async fn look_changed(conn: &zbus::Connection, mode: kindling::Mode) -> zbus::Result<()> {
    let iface = conn.object_server().interface::<_, Settings>(PATH).await?;
    iface.get_mut().await.mode = mode;
    let mut all = settings(mode);
    let appearance = all.remove("org.freedesktop.appearance").unwrap_or_default();
    for key in ["color-scheme", "accent-color"] {
        if let Some(v) = appearance.get(key) {
            Settings::setting_changed(iface.signal_emitter(), "org.freedesktop.appearance", key, v.try_clone()?.into()).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_from_kindling() {
        let dark = settings(kindling::Mode::Dark);
        assert_eq!(u32::try_from(&dark["org.freedesktop.appearance"]["color-scheme"]).unwrap(), 1);
        let light = settings(kindling::Mode::Light);
        assert_eq!(u32::try_from(&light["org.freedesktop.appearance"]["color-scheme"]).unwrap(), 2);
        let layout = String::try_from(dark["org.gnome.desktop.wm.preferences"]["button-layout"].try_clone().unwrap()).unwrap();
        assert_eq!(layout, "appmenu:minimize,maximize,close");
    }

    #[test]
    fn namespace_patterns() {
        assert!(wanted("org.freedesktop.appearance", &[]));
        assert!(wanted("org.freedesktop.appearance", &["org.freedesktop.appearance".into()]));
        assert!(wanted("org.gnome.desktop.wm.preferences", &["org.gnome.*".into()]));
        assert!(!wanted("org.gnome.desktop.wm.preferences", &["org.freedesktop.appearance".into()]));
    }
}
