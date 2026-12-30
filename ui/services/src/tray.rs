//! The tray: icons that apps running in the background put in the bar
//! (StatusNotifierItem, the standard Plasma, GNOME's AppIndicator extension
//! and most Linux bars use; Electron, Qt and libappindicator apps speak it).
//!
//! The bar is both sides of it: the **watcher** (`org.kde.StatusNotifierWatcher`
//! on the session bus), which apps register their icons with, and the
//! **host**, which shows them. If another watcher already runs (Plasma's,
//! when testing there), the bar is only a host and reads that one's list.
//!
//! Each icon is an object on its app's connection (interface
//! `org.kde.StatusNotifierItem`): its icon (by name or as pixels), title and
//! status, `Activate` for a click and, usually, a menu exported with
//! `com.canonical.dbusmenu`, which [`menu`] reads and [`menu_click`] answers.
//!
//! Old X11 tray icons (XEmbed) aren't shown.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures::{channel::mpsc, SinkExt, Stream, StreamExt};
use zbus::{
    interface,
    message::Header,
    object_server::SignalEmitter,
    zvariant::{OwnedValue, Value},
    Connection, MatchRule, MessageStream,
};

use crate::util::{self, get_bool, get_path, get_string, Props};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM: &str = "org.kde.StatusNotifierItem";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU: &str = "com.canonical.dbusmenu";

/// What the app says about its icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Shown as usual.
    #[default]
    Active,
    /// Not important now: kept in the drawer.
    Passive,
    /// Wants attention: always in the bar.
    NeedsAttention,
}

/// An icon sent as pixels, converted to RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

/// One app's icon.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Its bus name and object path, to call it.
    pub service: String,
    pub path: String,
    /// The app's program name (from its process), and the icon's own id.
    pub program: String,
    pub id: String,
    pub title: String,
    pub status: Status,
    /// The icon by name (from the icon theme, or from `theme_path`) and as pixels.
    pub icon_name: String,
    pub theme_path: String,
    pub pixmap: Option<Pixmap>,
    /// Its menu's object path, if it has one.
    pub menu: Option<String>,
    /// The icon only opens its menu (a click shouldn't call `Activate`).
    pub item_is_menu: bool,
}

impl Item {
    /// What the settings file remembers it by: "program/id". The program
    /// tells apart Electron apps, whose ids are all alike.
    pub fn key(&self) -> String {
        format!("{}/{}", self.program, self.id)
    }

    /// Its name for people: the title, else the id, else the program.
    pub fn name(&self) -> &str {
        [&self.title, &self.id, &self.program].into_iter().find(|s| !s.is_empty()).map_or("App", |s| s.as_str())
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// In the order the apps registered.
    pub items: Vec<Item>,
}

/// The icons, now and whenever they change. Must be polled on a tokio
/// runtime (iced's is one).
pub fn watch() -> impl Stream<Item = State> + Send + 'static {
    futures::stream::once(async {
        let (tx, rx) = mpsc::channel(8);
        tokio::spawn(run(tx));
        rx
    })
    .flatten()
}

#[derive(Default)]
struct Shared {
    /// Registered icons: a bus name, or a bus name followed by an object path.
    items: Mutex<Vec<String>>,
    changed: tokio::sync::Notify,
}

impl Shared {
    fn list(&self) -> Vec<String> {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

struct Watcher(Arc<Shared>);

#[interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    /// `service` is the app's bus name, or an object path on the caller's
    /// connection (libappindicator and Ayatana send a path).
    async fn register_status_notifier_item(
        &self,
        service: String,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) {
        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
        let entry = if service.starts_with('/') { format!("{sender}{service}") } else { service };
        let added = {
            let mut items = self.0.items.lock().unwrap_or_else(|e| e.into_inner());
            let new = !items.contains(&entry);
            if new {
                items.push(entry.clone());
            }
            new
        };
        if added {
            let _ = Self::status_notifier_item_registered(&emitter, &entry).await;
            self.0.changed.notify_one();
        }
    }

    async fn register_status_notifier_host(&self, _service: String, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let _ = Self::status_notifier_host_registered(&emitter).await;
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.0.list()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(emitter: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(emitter: &SignalEmitter<'_>, service: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_registered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_unregistered(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// A registered entry's bus name and object path.
fn locate(entry: &str) -> (String, String) {
    match entry.find('/') {
        Some(i) => (entry[..i].to_string(), entry[i..].to_string()),
        None => (entry.to_string(), ITEM_PATH.to_string()),
    }
}

async fn run(mut tx: mpsc::Sender<State>) {
    let shared = Arc::new(Shared::default());
    let built = async {
        zbus::connection::Builder::session()?
            .serve_at(WATCHER_PATH, Watcher(shared.clone()))?
            .name(WATCHER)?
            .build()
            .await
    };
    let (conn, owned) = match built.await {
        Ok(c) => {
            tracing::info!("serving {WATCHER}");
            (c, true)
        }
        Err(e) => {
            tracing::info!("not serving {WATCHER} (another tray?): {e}; showing its icons");
            match Connection::session().await {
                Ok(c) => (c, false),
                Err(e) => return tracing::warn!("no session bus for the tray: {e}"),
            }
        }
    };
    let host = format!("org.kde.StatusNotifierHost-{}", std::process::id());
    let _ = conn.request_name(host.as_str()).await;
    if !owned {
        let _ = conn.call_method(Some(WATCHER), WATCHER_PATH, Some(WATCHER), "RegisterStatusNotifierHost", &(host.as_str(),)).await;
    }

    let signal = || MatchRule::builder().msg_type(zbus::message::Type::Signal);
    let mut item_signals = util::signals(&conn, signal().interface(ITEM).unwrap().build().to_owned()).await;
    let mut names = util::signals(
        &conn,
        signal().sender("org.freedesktop.DBus").unwrap().member("NameOwnerChanged").unwrap().build().to_owned(),
    )
    .await;
    let mut watcher_signals = if owned { None } else { util::signals(&conn, signal().interface(WATCHER).unwrap().build().to_owned()).await };

    let mut programs: HashMap<String, String> = HashMap::new();
    let mut last: Option<State> = None;
    loop {
        let entries = if owned { shared.list() } else { foreign_list(&conn).await };
        let state = snapshot(&conn, &entries, &mut programs).await;
        if last.as_ref() != Some(&state) {
            if tx.send(state.clone()).await.is_err() {
                return;
            }
            last = Some(state);
        }
        // Wait for a change: a registration, an icon's signal, an app
        // leaving the bus, or (another watcher's) list changing.
        loop {
            tokio::select! {
                _ = shared.changed.notified() => break,
                Some(_) = next(&mut item_signals) => break,
                Some(_) = next(&mut watcher_signals) => break,
                Some(msg) = next(&mut names) => {
                    if let Ok((name, _old, new)) = msg.body().deserialize::<(String, String, String)>() {
                        if new.is_empty() && forget(&shared, &conn, &name, owned).await {
                            programs.remove(&name);
                            break;
                        }
                    }
                }
                // Another watcher's list has no signals we can rely on.
                _ = tokio::time::sleep(Duration::from_secs(if owned { 3600 } else { 3 })) => break,
            }
        }
        // Bursts (an app changing icon and title at once) become one refresh.
        tokio::time::sleep(Duration::from_millis(100)).await;
        for s in [&mut item_signals, &mut watcher_signals] {
            if let Some(s) = s.as_mut() {
                while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(1), s.next()).await {}
            }
        }
    }
}

async fn next(stream: &mut Option<MessageStream>) -> Option<zbus::Message> {
    match stream {
        Some(s) => s.next().await.and_then(|m| m.ok()),
        None => std::future::pending().await,
    }
}

/// An app left the bus: drop its icons. True if any were dropped.
async fn forget(shared: &Shared, conn: &Connection, name: &str, owned: bool) -> bool {
    if !owned {
        return false;
    }
    let gone: Vec<String> = {
        let mut items = shared.items.lock().unwrap_or_else(|e| e.into_inner());
        let (gone, keep) = items.drain(..).partition(|e| locate(e).0 == name);
        *items = keep;
        gone
    };
    if let Ok(emitter) = SignalEmitter::new(conn, WATCHER_PATH) {
        for entry in &gone {
            let _ = Watcher::status_notifier_item_unregistered(&emitter, entry).await;
        }
    }
    !gone.is_empty()
}

/// Another watcher's list.
async fn foreign_list(conn: &Connection) -> Vec<String> {
    let reply = conn
        .call_method(Some(WATCHER), WATCHER_PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(WATCHER, "RegisteredStatusNotifierItems"))
        .await;
    reply
        .ok()
        .and_then(|m| m.body().deserialize::<OwnedValue>().ok())
        .and_then(|v| Vec::<String>::try_from(v).ok())
        .unwrap_or_default()
}

async fn snapshot(conn: &Connection, entries: &[String], programs: &mut HashMap<String, String>) -> State {
    let mut items = Vec::new();
    for entry in entries {
        let (service, path) = locate(entry);
        let p = util::props(conn, &service, &path, ITEM).await;
        if p.is_empty() {
            continue;
        }
        if !programs.contains_key(&service) {
            let program = program_of(conn, &service).await;
            programs.insert(service.clone(), program);
        }
        items.push(read_item(&p, service.clone(), path, programs[&service].clone()));
    }
    State { items }
}

/// The program behind a bus name ("steam", "claude-desktop"), from its process.
async fn program_of(conn: &Connection, service: &str) -> String {
    let pid = conn
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetConnectionUnixProcessID", &(service,))
        .await
        .ok()
        .and_then(|m| m.body().deserialize::<u32>().ok());
    pid.and_then(|pid| std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn read_item(p: &Props, service: String, path: String, program: String) -> Item {
    let status = match get_string(p, "Status").as_str() {
        "Passive" => Status::Passive,
        "NeedsAttention" => Status::NeedsAttention,
        _ => Status::Active,
    };
    let attention = status == Status::NeedsAttention;
    let named = |key: &str| Some(get_string(p, key)).filter(|s| !s.is_empty());
    let icon_name = attention.then(|| named("AttentionIconName")).flatten().or_else(|| named("IconName")).unwrap_or_default();
    let pixmap = attention.then(|| pixmap(p, "AttentionIconPixmap")).flatten().or_else(|| pixmap(p, "IconPixmap"));
    Item {
        service,
        path,
        program,
        id: get_string(p, "Id"),
        title: get_string(p, "Title"),
        status,
        icon_name,
        theme_path: get_string(p, "IconThemePath"),
        pixmap,
        menu: get_path(p, "Menu"),
        item_is_menu: get_bool(p, "ItemIsMenu"),
    }
}

/// The best of the sizes sent: the smallest at least 32 px, else the largest.
fn pixmap(p: &Props, key: &str) -> Option<Pixmap> {
    let v = p.get(key)?.try_clone().ok()?;
    let sizes = Vec::<(i32, i32, Vec<u8>)>::try_from(v).ok()?;
    let usable = sizes.into_iter().filter(|(w, h, data)| *w > 0 && *h > 0 && data.len() >= (*w as usize) * (*h as usize) * 4);
    let mut sizes: Vec<_> = usable.collect();
    sizes.sort_by_key(|(w, _, _)| *w);
    let pick = sizes.iter().position(|(w, _, _)| *w >= 32).unwrap_or(sizes.len().checked_sub(1)?);
    let (w, h, data) = sizes.swap_remove(pick);
    Some(Pixmap { width: w as u32, height: h as u32, rgba: Arc::new(argb_to_rgba(&data, (w * h) as usize)) })
}

/// The spec's pixels are ARGB32 in network byte order: A, R, G, B.
fn argb_to_rgba(data: &[u8], pixels: usize) -> Vec<u8> {
    data.chunks_exact(4).take(pixels).flat_map(|px| [px[1], px[2], px[3], px[0]]).collect()
}

/// A click on the icon. An error usually means the app has no click action
/// (only a menu).
pub async fn activate(service: String, path: String) -> zbus::Result<()> {
    let conn = util::session().await.ok_or(zbus::Error::Failure("no session bus".into()))?;
    conn.call_method(Some(service.as_str()), path.as_str(), Some(ITEM), "Activate", &(0i32, 0i32)).await?;
    Ok(())
}

/// One entry of an app's menu.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuEntry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub kind: EntryKind,
    pub children: Vec<MenuEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Normal,
    Separator,
    /// A check box or a radio choice, and whether it's on.
    Check(bool),
    Radio(bool),
    Submenu,
}

/// An app's menu, read when it opens (`None` if the app doesn't answer).
pub async fn menu(service: String, path: String) -> Option<Vec<MenuEntry>> {
    let conn = util::session().await?;
    // Some apps fill their menu in only when told it's about to show.
    let _ = conn.call_method(Some(service.as_str()), path.as_str(), Some(MENU), "AboutToShow", &(0i32,)).await;
    let reply = conn
        .call_method(Some(service.as_str()), path.as_str(), Some(MENU), "GetLayout", &(0i32, -1i32, Vec::<String>::new()))
        .await
        .map_err(|e| tracing::warn!("tray menu of {service}: {e}"))
        .ok()?;
    let body = reply.body();
    let (_revision, root): (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>)) = body.deserialize().ok()?;
    Some(root.2.iter().filter_map(|v| entry(v)).collect())
}

fn entry(value: &Value<'_>) -> Option<MenuEntry> {
    let s = match value {
        Value::Value(inner) => return entry(inner),
        Value::Structure(s) => s,
        _ => return None,
    };
    let fields = s.fields();
    let id = match fields.first()? {
        Value::I32(i) => *i,
        _ => return None,
    };
    let props: HashMap<String, OwnedValue> = match fields.get(1)? {
        Value::Dict(d) => d.try_clone().ok().and_then(|d| HashMap::try_from(d).ok()).unwrap_or_default(),
        _ => HashMap::new(),
    };
    let children: Vec<MenuEntry> = match fields.get(2) {
        Some(Value::Array(a)) => a.iter().filter_map(entry).collect(),
        _ => Vec::new(),
    };
    if props.get("visible").and_then(|v| bool::try_from(v).ok()) == Some(false) {
        return None;
    }
    let text = |k: &str| props.get(k).and_then(|v| v.try_clone().ok()).and_then(|v| String::try_from(v).ok()).unwrap_or_default();
    let on = props.get("toggle-state").and_then(|v| i32::try_from(v).ok()) == Some(1);
    let kind = if text("type") == "separator" {
        EntryKind::Separator
    } else if text("children-display") == "submenu" || !children.is_empty() {
        EntryKind::Submenu
    } else {
        match text("toggle-type").as_str() {
            "checkmark" => EntryKind::Check(on),
            "radio" => EntryKind::Radio(on),
            _ => EntryKind::Normal,
        }
    };
    Some(MenuEntry {
        id,
        label: plain_label(&text("label")),
        enabled: props.get("enabled").and_then(|v| bool::try_from(v).ok()) != Some(false),
        kind,
        children,
    })
}

/// Labels mark their access key with an underscore ("_Quit"); a doubled one
/// is a real underscore.
fn plain_label(label: &str) -> String {
    let mut out = String::new();
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                out.push('_');
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Choose a menu entry.
pub async fn menu_click(service: String, path: String, id: i32) -> zbus::Result<()> {
    let conn = util::session().await.ok_or(zbus::Error::Failure("no session bus".into()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32);
    conn.call_method(Some(service.as_str()), path.as_str(), Some(MENU), "Event", &(id, "clicked", Value::I32(0), stamp)).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_name_their_object() {
        assert_eq!(locate("org.kde.StatusNotifierItem-12-1"), ("org.kde.StatusNotifierItem-12-1".into(), "/StatusNotifierItem".into()));
        assert_eq!(locate(":1.42/org/ayatana/NotificationItem/nm"), (":1.42".into(), "/org/ayatana/NotificationItem/nm".into()));
    }

    #[test]
    fn labels_lose_access_keys() {
        assert_eq!(plain_label("_Quit"), "Quit");
        assert_eq!(plain_label("Save__as"), "Save_as");
        assert_eq!(plain_label("Plain"), "Plain");
    }

    #[test]
    fn pixels_become_rgba() {
        assert_eq!(argb_to_rgba(&[0xff, 1, 2, 3, 0x80, 4, 5, 6], 2), vec![1, 2, 3, 0xff, 4, 5, 6, 0x80]);
    }

    #[test]
    fn keys_tell_electron_apps_apart() {
        let item = |program: &str| Item {
            service: String::new(),
            path: String::new(),
            program: program.into(),
            id: "chrome_status_icon_1".into(),
            title: String::new(),
            status: Status::Active,
            icon_name: String::new(),
            theme_path: String::new(),
            pixmap: None,
            menu: None,
            item_is_menu: false,
        };
        assert_ne!(item("claude").key(), item("discord").key());
        assert_eq!(item("claude").name(), "chrome_status_icon_1");
    }
}
