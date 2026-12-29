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
//! | `org.gnome.desktop.interface` | `gtk-theme` | Brasa's GTK theme for the look (`Brasa-dark-ember`; see `app_themes`) |
//! | `org.gnome.desktop.interface` | `color-scheme` | `prefer-dark` or `prefer-light` |
//! | `org.gnome.desktop.interface` | `icon-theme`, `cursor-theme`, `cursor-size`, `font-name` | Papirus icons (dark or light), the session's pointer, Inter 10.5 |
//!
//! The `org.gnome` namespaces are GNOME's names for these settings: they are
//! simply where GTK (and Firefox through it) looks; nothing GNOME runs.
//!
//! When the look changes in Settings, the portal writes the GTK, Qt and KDE
//! theme files again and sends `SettingChanged` for the colour scheme, accent
//! and GTK theme, so open apps switch without restarting (KDE apps once
//! restarted).

use std::collections::HashMap;

use kindling::appearance::Appearance;
use zbus::{interface, zvariant::OwnedValue};

use crate::app_themes;

pub const BUS_NAME: &str = "org.freedesktop.impl.portal.desktop.brasa";
pub const PATH: &str = "/org/freedesktop/portal/desktop";

/// Same order as Brasa's own title bars.
pub const BUTTON_LAYOUT: &str = "appmenu:minimize,maximize,close";

/// The settings, by namespace and key.
pub fn settings(look: Appearance) -> HashMap<&'static str, HashMap<&'static str, OwnedValue>> {
    let accent = look.mode.palette_in(look.accent).accent.brand;
    let (scheme, gnome_scheme): (u32, &str) = match look.mode {
        kindling::Mode::Dark => (1, "prefer-dark"),
        kindling::Mode::Light => (2, "prefer-light"),
    };
    let cursor = std::env::var("XCURSOR_THEME").ok().filter(|c| !c.is_empty()).unwrap_or_else(|| "Bibata-Modern-Classic".into());
    let cursor_size = std::env::var("XCURSOR_SIZE").ok().and_then(|s| s.parse::<i32>().ok()).unwrap_or(24);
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
        (
            "org.gnome.desktop.interface",
            HashMap::from([
                ("gtk-theme", value(app_themes::gtk_theme(look).into())),
                ("color-scheme", value(gnome_scheme.into())),
                ("icon-theme", value(app_themes::icon_theme(look.mode).into())),
                ("cursor-theme", value(cursor.into())),
                ("cursor-size", value(cursor_size.into())),
                ("font-name", value(app_themes::FONT.into())),
            ]),
        ),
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
    pub look: Appearance,
}

#[interface(name = "org.freedesktop.impl.portal.Settings")]
impl Settings {
    #[zbus(property)]
    fn version(&self) -> u32 {
        2
    }

    #[zbus(name = "ReadAll")]
    fn read_all(&self, namespaces: Vec<String>) -> HashMap<String, HashMap<String, OwnedValue>> {
        settings(self.look)
            .into_iter()
            .filter(|(ns, _)| wanted(ns, &namespaces))
            .map(|(ns, keys)| (ns.to_string(), keys.into_iter().map(|(k, v)| (k.to_string(), v)).collect()))
            .collect()
    }

    fn read(&self, namespace: String, key: String) -> Result<OwnedValue, PortalError> {
        settings(self.look)
            .remove(namespace.as_str())
            .and_then(|mut keys| keys.remove(key.as_str()))
            .ok_or_else(|| PortalError::NotFound(format!("{namespace} {key}")))
    }

    #[zbus(signal)]
    pub async fn setting_changed(emitter: &zbus::object_server::SignalEmitter<'_>, namespace: &str, key: &str, value: zbus::zvariant::Value<'_>) -> zbus::Result<()>;
}

/// Write the GTK and Qt theme files for a look, logging what failed.
pub fn write_themes(look: Appearance) {
    for problem in app_themes::write_all(look) {
        eprintln!("brasa-portal: {problem}");
    }
}

/// The look changed: write the theme files, answer with it from now on and
/// tell the apps listening.
pub async fn look_changed(conn: &zbus::Connection, look: Appearance) -> zbus::Result<()> {
    // First the files, so apps told of the new theme find it.
    write_themes(look);
    let iface = conn.object_server().interface::<_, Settings>(PATH).await?;
    iface.get_mut().await.look = look;
    let all = settings(look);
    let changed = [
        ("org.freedesktop.appearance", "color-scheme"),
        ("org.freedesktop.appearance", "accent-color"),
        ("org.gnome.desktop.interface", "color-scheme"),
        ("org.gnome.desktop.interface", "gtk-theme"),
    ];
    for (namespace, key) in changed {
        if let Some(v) = all.get(namespace).and_then(|keys| keys.get(key)) {
            Settings::setting_changed(iface.signal_emitter(), namespace, key, v.try_clone()?.into()).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_from_kindling() {
        let dark = settings(Appearance { mode: kindling::Mode::Dark, accent: kindling::AccentColor::Ember });
        assert_eq!(u32::try_from(&dark["org.freedesktop.appearance"]["color-scheme"]).unwrap(), 1);
        let light = settings(Appearance { mode: kindling::Mode::Light, accent: kindling::AccentColor::Blue });
        assert_eq!(u32::try_from(&light["org.freedesktop.appearance"]["color-scheme"]).unwrap(), 2);
        let theme = String::try_from(light["org.gnome.desktop.interface"]["gtk-theme"].try_clone().unwrap()).unwrap();
        assert_eq!(theme, "Brasa-light-blue");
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
