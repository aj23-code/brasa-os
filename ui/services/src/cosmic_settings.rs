//! The part of COSMIC's settings daemon that COSMIC apps need to follow
//! changes: `com.system76.CosmicSettingsDaemon`'s `WatchConfig` and
//! `WatchState`. COSMIC apps (Brasa's core apps) don't watch their settings
//! files themselves; they ask this service, then listen for `Changed(id, key)`
//! on the object it names. Brasa's look reaches them this way: brasa-portal
//! writes COSMIC's theme files and this tells the open apps. Their own
//! settings too (one window's change reaches the others).
//!
//! brasa-portal serves it and calls [`poll`] once a second: each watched
//! folder (`~/.config/cosmic/<id>/v<version>`, or under `~/.local/state` for
//! state) is checked for files that changed, like Brasa's own settings file.
//! Nothing else of COSMIC's daemon (brightness keys, shortcuts) is here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedObjectPath;
use zbus::{fdo, interface};

pub const BUS_NAME: &str = "com.system76.CosmicSettingsDaemon";
pub const PATH: &str = "/com/system76/CosmicSettingsDaemon";

/// One watched settings folder.
#[derive(Debug)]
struct Watched {
    id: String,
    path: OwnedObjectPath,
    dir: PathBuf,
    /// Each file's last change, as last seen.
    seen: HashMap<String, SystemTime>,
}

/// The watched folders, shared by the service and [`poll`].
#[derive(Clone, Debug, Default)]
pub struct Watches(Arc<Mutex<Vec<Watched>>>);

/// The service at [`PATH`].
pub struct Daemon {
    pub watches: Watches,
}

/// The object a watcher listens on; it only sends `Changed`.
pub struct ConfigObject;

#[interface(name = "com.system76.CosmicSettingsDaemon.Config")]
impl ConfigObject {
    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>, id: &str, key: &str) -> zbus::Result<()>;
}

fn base(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(fallback))
}

/// The folder COSMIC keeps an id's settings (or state) in.
fn folder(state: bool, id: &str, version: u64) -> PathBuf {
    let root = if state { base("XDG_STATE_HOME", ".local/state") } else { base("XDG_CONFIG_HOME", ".config") };
    root.join("cosmic").join(id).join(format!("v{version}"))
}

/// An object path for an id: letters and digits kept, the rest `_`.
fn object_path(state: bool, id: &str, version: u64) -> String {
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    format!("{PATH}/{}/{safe}/v{version}", if state { "State" } else { "Config" })
}

/// Each file's last change in a folder (none if it doesn't exist yet).
fn scan(dir: &PathBuf) -> HashMap<String, SystemTime> {
    let Ok(entries) = std::fs::read_dir(dir) else { return HashMap::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            // COSMIC writes through temporary ".atomicwrite" files first.
            if name.starts_with('.') {
                return None;
            }
            Some((name, e.metadata().ok()?.modified().ok()?))
        })
        .collect()
}

impl Daemon {
    async fn watch(&self, server: &zbus::ObjectServer, state: bool, id: String, version: u64) -> fdo::Result<(OwnedObjectPath, String)> {
        let path = OwnedObjectPath::try_from(object_path(state, &id, version)).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let new = {
            let mut watches = self.watches.0.lock().unwrap_or_else(|p| p.into_inner());
            if watches.iter().any(|w| w.path == path) {
                false
            } else {
                let dir = folder(state, &id, version);
                let seen = scan(&dir);
                watches.push(Watched { id, path: path.clone(), dir, seen });
                true
            }
        };
        if new {
            server.at(&path, ConfigObject).await?;
        }
        Ok((path, BUS_NAME.to_string()))
    }
}

#[interface(name = "com.system76.CosmicSettingsDaemon")]
impl Daemon {
    /// Where to listen for changes to an id's settings, and from whom.
    async fn watch_config(&self, #[zbus(object_server)] server: &zbus::ObjectServer, id: String, version: u64) -> fdo::Result<(OwnedObjectPath, String)> {
        self.watch(server, false, id, version).await
    }

    /// The same for an id's state (what an app remembers, like window sizes).
    async fn watch_state(&self, #[zbus(object_server)] server: &zbus::ObjectServer, id: String, version: u64) -> fdo::Result<(OwnedObjectPath, String)> {
        self.watch(server, true, id, version).await
    }
}

/// Look for changed files in every watched folder and tell the watchers.
pub async fn poll(conn: &zbus::Connection, watches: &Watches) {
    // Work out the changes first, then send them without holding the lock.
    let mut changes: Vec<(OwnedObjectPath, String, String)> = Vec::new();
    {
        let mut list = watches.0.lock().unwrap_or_else(|p| p.into_inner());
        for w in list.iter_mut() {
            let now = scan(&w.dir);
            for (key, time) in &now {
                if w.seen.get(key) != Some(time) {
                    changes.push((w.path.clone(), w.id.clone(), key.clone()));
                }
            }
            w.seen = now;
        }
    }
    for (path, id, key) in changes {
        if let Ok(emitter) = SignalEmitter::new(conn, path.as_str()) {
            if let Err(e) = ConfigObject::changed(&emitter, &id, &key).await {
                eprintln!("brasa-portal: could not announce a COSMIC setting change ({id} {key}): {e}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_valid_and_distinct() {
        let a = object_path(false, "com.system76.CosmicTheme.Dark", 2);
        assert_eq!(a, "/com/system76/CosmicSettingsDaemon/Config/com_system76_CosmicTheme_Dark/v2");
        assert!(OwnedObjectPath::try_from(a.clone()).is_ok());
        assert_ne!(a, object_path(true, "com.system76.CosmicTheme.Dark", 2));
        assert!(folder(false, "com.system76.CosmicTheme.Mode", 1).ends_with("cosmic/com.system76.CosmicTheme.Mode/v1"));
    }

    #[test]
    fn scan_sees_files_not_temporaries() {
        let dir = std::env::temp_dir().join(format!("brasa-cosmic-scan-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("is_dark"), "true").unwrap();
        std::fs::write(dir.join(".atomicwriteXYZ"), "x").unwrap();
        let seen = scan(&dir);
        assert_eq!(seen.keys().collect::<Vec<_>>(), vec!["is_dark"]);
        assert!(scan(&dir.join("missing")).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
