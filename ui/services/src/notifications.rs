//! Notifications: Brasa's server for `org.freedesktop.Notifications` (the
//! standard every Linux app and `notify-send` use), and the menu bar's view of it.
//!
//! The server runs inside the popups process (`kindling-panel-test
//! notifications`): [`serve`] takes the bus name and yields [`Event`]s for the
//! popups to show and take down. It keeps every notification that hasn't been
//! dismissed, and serves that list to the menu bar's Notifications menu on
//! `/org/brasa/Notifications` (interface `org.brasa.Notifications1`: `State`,
//! `SetQuiet`, `Invoke`, `Dismiss`, `Clear` and a `Changed` signal). The bar
//! reads it with [`snapshot`] and the shared [`crate::watch`] stream.
//!
//! What a popup does: it stays 6 seconds (or what the app asks; critical ones
//! stay until dismissed), then leaves but the notification stays in the menu.
//! Clicking it runs its default action; its close button dismisses it for good.
//! Do not disturb holds back every popup except critical ones; they still
//! collect in the menu.
//!
//! Each notification plays a sound (`pw-play`, the sound theme's
//! `message-new-instant`, or the sound the app names), except low-priority
//! ones, ones the app asks to keep quiet, ones from apps that play their
//! own sound (Discord, Slack, Steam, ...: `config::plays_own_sound`, until
//! turned on for them in Settings), and while do not disturb is on.
//! The `[notifications]` choices in the settings file turn sounds off, and
//! per app (by desktop-file id, or name) turn off its notifications, its
//! popups or its sound; they are read for each notification, so a change
//! counts straight away. Every app that sends one is remembered in
//! `$XDG_STATE_HOME/brasa/notifying-apps` ([`apps`]), for Settings to list.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures::{channel::mpsc, Stream, StreamExt};
use zbus::{interface, object_server::SignalEmitter, zvariant::OwnedValue, Connection, MatchRule};

use crate::util::{self, get_bool, get_string, get_u8};

pub const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const CENTER_PATH: &str = "/org/brasa/Notifications";
const CENTER: &str = "org.brasa.Notifications1";

/// Notifications kept for the menu.
const KEEP: usize = 50;
/// How long a popup stays when the app doesn't say.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(6);
/// Largest image accepted inline (pixels per side).
const MAX_IMAGE: i32 = 512;

/// Why a notification closed (the spec's reason codes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    Critical,
}

/// An image sent with a notification (a contact's picture, album art), as RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notification {
    pub id: u32,
    /// The sending app's name.
    pub app: String,
    /// The app's icon: a theme icon name or a file path (may be empty).
    pub icon: String,
    /// The app's desktop-file id without ".desktop", when it says.
    pub desktop_entry: String,
    /// A picture to show instead of the app icon: a file, or pixels.
    pub image_path: String,
    pub image: Option<Image>,
    pub summary: String,
    /// Plain text (any markup is removed).
    pub body: String,
    /// (key, label). The "default" action is clicking the notification itself.
    pub actions: Vec<(String, String)>,
    pub urgency: Urgency,
    /// How long the popup stays; `None` until dismissed.
    pub timeout: Option<Duration>,
    /// Not kept in the menu once its popup leaves.
    pub transient: bool,
    /// Stays after an action is chosen.
    pub resident: bool,
    /// When it arrived, in seconds since 1970.
    pub received: u64,
}

impl Notification {
    /// Which app sent it, for the per-app choices: its desktop-file id, or
    /// its name when it gives none.
    pub fn key(&self) -> &str {
        if self.desktop_entry.is_empty() { &self.app } else { &self.desktop_entry }
    }

    pub fn has_default(&self) -> bool {
        self.actions.iter().any(|(k, _)| k == "default")
    }

    /// Actions shown as buttons (all but the default).
    pub fn buttons(&self) -> impl Iterator<Item = &(String, String)> {
        self.actions.iter().filter(|(k, _)| k != "default")
    }
}

/// What the popups should do.
#[derive(Clone, Debug)]
pub enum Event {
    /// The server is up; act on notifications through this.
    Ready(Handle),
    /// Show a popup (new, or replacing the one with the same id).
    Show(Notification),
    /// Take a popup down: its app closed it, or it was dismissed or opened from the bar.
    Close(u32),
}

struct Inner {
    next_id: u32,
    /// Newest first.
    list: Vec<Notification>,
    quiet: bool,
    /// Apps already written to the notifying-apps file.
    known: std::collections::HashSet<String>,
}

struct Shared {
    inner: Mutex<Inner>,
    events: mpsc::UnboundedSender<Event>,
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, id: u32) -> Option<Notification> {
        self.lock().list.iter().find(|n| n.id == id).cloned()
    }

    async fn close(&self, conn: &Connection, id: u32, reason: Reason) {
        let found = {
            let mut inner = self.lock();
            let before = inner.list.len();
            inner.list.retain(|n| n.id != id);
            inner.list.len() != before
        };
        let _ = self.events.unbounded_send(Event::Close(id));
        if found {
            if let Ok(e) = SignalEmitter::new(conn, PATH) {
                let _ = Server::notification_closed(&e, id, reason as u32).await;
            }
            changed(conn).await;
        }
    }

    async fn invoke(&self, conn: &Connection, id: u32, action: &str) {
        let Some(n) = self.get(id) else { return };
        if n.actions.iter().any(|(k, _)| k == action) {
            if let Ok(e) = SignalEmitter::new(conn, PATH) {
                let _ = Server::action_invoked(&e, id, action).await;
            }
        }
        if !n.resident {
            self.close(conn, id, Reason::Dismissed).await;
        }
    }
}

async fn changed(conn: &Connection) {
    if let Ok(e) = SignalEmitter::new(conn, CENTER_PATH) {
        let _ = Center::changed(&e).await;
    }
}

/// The popups' way to act on notifications.
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
    conn: Connection,
}

impl std::fmt::Debug for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("notifications::Handle")
    }
}

impl Handle {
    /// The close button: gone from the popup and the menu.
    pub async fn dismiss(self, id: u32) {
        self.shared.close(&self.conn, id, Reason::Dismissed).await;
    }

    /// An action button, or "default" for a click on the notification.
    pub async fn invoke(self, id: u32, action: String) {
        self.shared.invoke(&self.conn, id, &action).await;
    }

    /// The popup's time ran out. It stays in the menu unless it was transient.
    pub async fn expired(self, id: u32) {
        if self.shared.get(id).is_some_and(|n| n.transient) {
            self.shared.close(&self.conn, id, Reason::Expired).await;
        }
    }
}

struct Server(Arc<Shared>);

#[interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["body", "actions", "persistence", "icon-static", "sound"]
    }

    #[zbus(out_args("name", "vendor", "version", "spec_version"))]
    fn get_server_information(&self) -> (String, String, String, String) {
        ("Brasa".into(), "Brasa".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }

    #[allow(clippy::too_many_arguments)]
    async fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
        #[zbus(connection)] conn: &Connection,
    ) -> u32 {
        let mut n = build(app_name, app_icon, summary, body, actions, &hints, expire_timeout);
        let key = n.key().to_string();
        let choices = config::load_from(&config::path()).0.notifications;
        let app = choices.app(&key);
        let new_app = !key.is_empty() && self.0.lock().known.insert(key.clone());
        if new_app {
            remember(&KnownApp { key, name: n.app.clone(), icon: n.icon.clone() });
        }
        let (show, sound) = {
            let mut inner = self.0.lock();
            n.id = if replaces_id != 0 {
                replaces_id
            } else {
                let id = inner.next_id;
                inner.next_id = inner.next_id.checked_add(1).unwrap_or(1);
                id
            };
            // Turned off for this app: dropped, though the app still gets an id.
            if !app.allowed {
                return n.id;
            }
            let heard = !inner.quiet || n.urgency == Urgency::Critical;
            let show = heard && app.popups;
            let sound = heard && choices.sounds && app.sound && n.urgency != Urgency::Low && !get_bool(&hints, "suppress-sound");
            inner.list.retain(|old| old.id != n.id);
            // A transient one held back by do not disturb is simply dropped.
            if show || !n.transient {
                inner.list.insert(0, n.clone());
                inner.list.truncate(KEEP);
            }
            (show, sound)
        };
        if sound {
            play(&hints);
        }
        let id = n.id;
        if show {
            let _ = self.0.events.unbounded_send(Event::Show(n));
        }
        changed(conn).await;
        id
    }

    async fn close_notification(&self, id: u32, #[zbus(connection)] conn: &Connection) {
        self.0.close(conn, id, Reason::Closed).await;
    }

    #[zbus(signal)]
    async fn notification_closed(emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;
}

/// One notification as the bar receives it:
/// (id, app, icon, summary, body, received, clickable).
type Row = (u32, String, String, String, String, u64, bool);

struct Center(Arc<Shared>);

#[interface(name = "org.brasa.Notifications1")]
impl Center {
    /// (do not disturb, notifications newest first).
    fn state(&self) -> (bool, Vec<Row>) {
        let inner = self.0.lock();
        let rows = inner
            .list
            .iter()
            .map(|n| {
                let icon = if n.icon.is_empty() { n.desktop_entry.clone() } else { n.icon.clone() };
                (n.id, n.app.clone(), icon, n.summary.clone(), n.body.clone(), n.received, n.has_default())
            })
            .collect();
        (inner.quiet, rows)
    }

    async fn set_quiet(&self, quiet: bool, #[zbus(connection)] conn: &Connection) {
        self.0.lock().quiet = quiet;
        changed(conn).await;
    }

    async fn invoke(&self, id: u32, action: String, #[zbus(connection)] conn: &Connection) {
        self.0.invoke(conn, id, &action).await;
    }

    async fn dismiss(&self, id: u32, #[zbus(connection)] conn: &Connection) {
        self.0.close(conn, id, Reason::Dismissed).await;
    }

    async fn clear(&self, #[zbus(connection)] conn: &Connection) {
        let ids: Vec<u32> = self.0.lock().list.iter().map(|n| n.id).collect();
        for id in ids {
            self.0.close(conn, id, Reason::Dismissed).await;
        }
    }

    #[zbus(signal)]
    async fn changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

/// Take the notifications bus name and serve it. Yields [`Event::Ready`] first;
/// ends at once if another notification server already runs (Plasma's, say).
/// Must be polled on a tokio runtime.
pub fn serve() -> impl Stream<Item = Event> + Send + 'static {
    futures::stream::once(async {
        let (tx, rx) = mpsc::unbounded();
        let shared = Arc::new(Shared { inner: Mutex::new(Inner { next_id: 1, list: Vec::new(), quiet: false, known: apps().into_iter().map(|a| a.key).collect() }), events: tx });
        let built = async {
            zbus::connection::Builder::session()?
                .serve_at(PATH, Server(shared.clone()))?
                .serve_at(CENTER_PATH, Center(shared.clone()))?
                .name(NAME)?
                .build()
                .await
        };
        match built.await {
            Ok(conn) => {
                tracing::info!("serving {NAME}");
                let _ = shared.events.unbounded_send(Event::Ready(Handle { shared: shared.clone(), conn }));
            }
            Err(e) => tracing::warn!("could not serve {NAME} (another notification server?): {e}"),
        }
        rx
    })
    .flatten()
}

/// An app that has sent a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnownApp {
    /// Desktop-file id or name, as [`Notification::key`].
    pub key: String,
    pub name: String,
    pub icon: String,
}

fn apps_file() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"));
    base.join("brasa").join("notifying-apps")
}

/// Every app that has sent a notification, oldest first (one line each:
/// key, name and icon, separated by tabs).
pub fn apps() -> Vec<KnownApp> {
    parse_apps(&std::fs::read_to_string(apps_file()).unwrap_or_default())
}

fn parse_apps(text: &str) -> Vec<KnownApp> {
    let mut seen = std::collections::HashSet::new();
    text.lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let key = f.next()?.trim().to_string();
            let name = f.next().unwrap_or("").to_string();
            let icon = f.next().unwrap_or("").to_string();
            (!key.is_empty() && seen.insert(key.clone())).then_some(KnownApp { key, name, icon })
        })
        .collect()
}

fn remember(app: &KnownApp) {
    use std::io::Write;
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    let path = apps_file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let line = format!("{}\t{}\t{}\n", clean(&app.key), clean(&app.name), clean(&app.icon));
    if let Err(e) = std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| f.write_all(line.as_bytes())) {
        tracing::warn!("could not note {}: {e}", path.display());
    }
}

/// The sound for a notification: the file the app gives, the theme sound it
/// names, or the usual one.
fn sound_file(hints: &HashMap<String, OwnedValue>) -> Option<std::path::PathBuf> {
    let file = get_string(hints, "sound-file");
    if !file.is_empty() && std::path::Path::new(&file).is_file() {
        return Some(file.into());
    }
    let named = get_string(hints, "sound-name");
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let find = |name: &str| {
        dirs.split(':').filter(|d| !d.is_empty()).find_map(|d| {
            ["oga", "ogg", "wav"].iter().map(|ext| std::path::Path::new(d).join(format!("sounds/freedesktop/stereo/{name}.{ext}"))).find(|p| p.is_file())
        })
    };
    (!named.is_empty()).then(|| find(&named)).flatten().or_else(|| find("message-new-instant"))
}

fn play(hints: &HashMap<String, OwnedValue>) {
    let Some(file) = sound_file(hints) else { return };
    match tokio::process::Command::new("pw-play").arg(&file).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() {
        Ok(mut child) => {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
        Err(e) => tracing::warn!("could not play {}: {e}", file.display()),
    }
}

fn build(app: String, icon: String, summary: String, body: String, actions: Vec<String>, hints: &HashMap<String, OwnedValue>, expire_timeout: i32) -> Notification {
    let urgency = match get_u8(hints, "urgency") {
        0 if hints.contains_key("urgency") => Urgency::Low,
        2 => Urgency::Critical,
        _ => Urgency::Normal,
    };
    let timeout = match expire_timeout {
        0 => None,
        t if t > 0 => Some(Duration::from_millis(t as u64)),
        _ if urgency == Urgency::Critical => None,
        _ => Some(DEFAULT_TIMEOUT),
    };
    let image = ["image-data", "image_data", "icon_data"].iter().find_map(|k| hints.get(*k).and_then(image));
    let image_path = ["image-path", "image_path"].iter().map(|k| get_string(hints, k)).find(|s| !s.is_empty()).unwrap_or_default();
    Notification {
        id: 0,
        app,
        icon: icon.strip_prefix("file://").map(str::to_string).unwrap_or(icon),
        desktop_entry: get_string(hints, "desktop-entry").trim_end_matches(".desktop").to_string(),
        image_path: image_path.strip_prefix("file://").map(str::to_string).unwrap_or(image_path),
        image,
        summary: plain_text(&summary),
        body: plain_text(&body),
        actions: actions.chunks(2).filter_map(|c| Some((c.first()?.clone(), c.get(1).cloned().unwrap_or_default()))).collect(),
        urgency,
        timeout,
        transient: get_bool(hints, "transient"),
        resident: get_bool(hints, "resident"),
        received: SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    }
}

/// The spec's `(iiibiiay)` raw image: width, height, rowstride, has alpha,
/// bits per sample, channels, data.
fn image(value: &OwnedValue) -> Option<Image> {
    let fields = zbus::zvariant::Structure::try_from(zbus::zvariant::Value::from(value.try_clone().ok()?)).ok()?.into_fields();
    let [w, h, stride, _alpha, bits, channels, data] = <[zbus::zvariant::Value; 7]>::try_from(fields).ok()?;
    let int = |v: zbus::zvariant::Value| i32::try_from(v).ok();
    let (w, h, stride, bits, channels) = (int(w)?, int(h)?, int(stride)?, int(bits)?, int(channels)?);
    let data = Vec::<u8>::try_from(data).ok()?;
    if !(1..=MAX_IMAGE).contains(&w) || !(1..=MAX_IMAGE).contains(&h) || bits != 8 || !(3..=4).contains(&channels) {
        return None;
    }
    let (w, h, stride, channels) = (w as usize, h as usize, stride as usize, channels as usize);
    if stride < w * channels || data.len() < stride * (h - 1) + w * channels {
        return None;
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for px in data[y * stride..y * stride + w * channels].chunks_exact(channels) {
            rgba.extend_from_slice(&[px[0], px[1], px[2], if channels == 4 { px[3] } else { 255 }]);
        }
    }
    Some(Image { width: w as u32, height: h as u32, rgba: Arc::new(rgba) })
}

/// Notification text without markup: tags dropped (`<br>` becomes a line
/// break), entities decoded, runs of blank lines squeezed.
pub fn plain_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => {
                let mut tag = String::new();
                for t in chars.by_ref() {
                    if t == '>' {
                        break;
                    }
                    tag.push(t);
                }
                let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
                if name.eq_ignore_ascii_case("br") || (name.eq_ignore_ascii_case("p") && tag.starts_with('/')) {
                    out.push('\n');
                }
            }
            '&' => {
                let mut entity = String::new();
                while let Some(&t) = chars.peek() {
                    if t == ';' || entity.len() > 8 {
                        break;
                    }
                    entity.push(t);
                    chars.next();
                }
                let decoded = match entity.as_str() {
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    e => e.strip_prefix('#').and_then(|n| match n.strip_prefix('x') {
                        Some(hex) => u32::from_str_radix(hex, 16).ok(),
                        None => n.parse().ok(),
                    })
                    .and_then(char::from_u32),
                };
                match (decoded, chars.peek()) {
                    (Some(d), Some(';')) => {
                        chars.next();
                        out.push(d);
                    }
                    _ => {
                        out.push('&');
                        out.push_str(&entity);
                    }
                }
            }
            c => out.push(c),
        }
    }
    let mut lines: Vec<&str> = out.lines().map(str::trim).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim().to_string()
}

// ---- The bar's side ----

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Brasa's notification server is running.
    pub available: bool,
    /// Do not disturb.
    pub quiet: bool,
    /// Newest first.
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub id: u32,
    pub app: String,
    /// Theme icon name, file path or desktop-file id (may be empty).
    pub icon: String,
    pub summary: String,
    pub body: String,
    /// Seconds since 1970.
    pub received: u64,
    /// Clicking it opens something in its app.
    pub clickable: bool,
}

pub async fn snapshot() -> State {
    let Some(conn) = util::session().await else { return State::default() };
    let Ok(reply) = conn.call_method(Some(NAME), CENTER_PATH, Some(CENTER), "State", &()).await else {
        return State::default();
    };
    let Ok((quiet, rows)) = reply.body().deserialize::<(bool, Vec<Row>)>() else {
        return State::default();
    };
    let items = rows
        .into_iter()
        .map(|(id, app, icon, summary, body, received, clickable)| Item { id, app, icon, summary, body, received, clickable })
        .collect();
    State { available: true, quiet, items }
}

pub(crate) async fn watch(mut tx: mpsc::Sender<crate::Update>) {
    let conn = util::session().await;
    let mut stream = match &conn {
        Some(c) => {
            let rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).path(CENTER_PATH).unwrap().interface(CENTER).unwrap().build().to_owned();
            util::signals(c, rule).await
        }
        None => None,
    };
    let mut last = None;
    loop {
        if !util::send_if_changed(&mut tx, &mut last, snapshot().await, crate::Update::Notifications).await {
            return;
        }
        // The timer notices the server starting (or restarting) after the bar.
        util::changed(stream.as_mut(), Duration::from_secs(10)).await;
    }
}

async fn call<B>(method: &str, body: &B) -> zbus::Result<()>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let conn = util::session().await.ok_or(zbus::Error::Failure("no session bus".into()))?;
    conn.call_method(Some(NAME), CENTER_PATH, Some(CENTER), method, body).await?;
    Ok(())
}

pub async fn set_quiet(quiet: bool) -> zbus::Result<()> {
    call("SetQuiet", &(quiet,)).await
}

/// Open a notification (its default action), then it is gone.
pub async fn open(id: u32) -> zbus::Result<()> {
    call("Invoke", &(id, "default")).await
}

pub async fn dismiss(id: u32) -> zbus::Result<()> {
    call("Dismiss", &(id,)).await
}

pub async fn clear() -> zbus::Result<()> {
    call("Clear", &()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_file_reads_back() {
        let text = "org.example.Chat\tChat\tchat-icon\nnotify-send\tnotify-send\t\n\norg.example.Chat\tChat again\t\n";
        let apps = parse_apps(text);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0], KnownApp { key: "org.example.Chat".into(), name: "Chat".into(), icon: "chat-icon".into() });
        assert_eq!(apps[1].key, "notify-send");
    }

    #[test]
    fn markup_becomes_plain_text() {
        assert_eq!(plain_text("<b>Ana</b> sent &quot;hi&quot; &amp; a photo"), "Ana sent \"hi\" & a photo");
        assert_eq!(plain_text("line one<br/>line two"), "line one\nline two");
        assert_eq!(plain_text("<a href=\"x\">link</a> &#8230; &#x2014;"), "link … —");
        assert_eq!(plain_text("fish & chips; R&D"), "fish & chips; R&D");
        assert_eq!(plain_text("a\n\n\n\nb"), "a\n\nb");
    }

    #[test]
    fn timeouts_follow_the_spec() {
        let mut hints = HashMap::new();
        let n = |hints: &HashMap<String, OwnedValue>, t| build("a".into(), String::new(), "s".into(), String::new(), vec![], hints, t);
        assert_eq!(n(&hints, -1).timeout, Some(DEFAULT_TIMEOUT));
        assert_eq!(n(&hints, 0).timeout, None);
        assert_eq!(n(&hints, 2500).timeout, Some(Duration::from_millis(2500)));
        hints.insert("urgency".into(), OwnedValue::from(2u8));
        assert_eq!(n(&hints, -1).urgency, Urgency::Critical);
        assert_eq!(n(&hints, -1).timeout, None);
        hints.insert("urgency".into(), OwnedValue::from(0u8));
        assert_eq!(n(&hints, -1).urgency, Urgency::Low);
    }

    #[test]
    fn actions_pair_up_and_default_is_not_a_button() {
        let actions = ["default", "Open", "reply", "Reply"].map(String::from).to_vec();
        let n = build("a".into(), "file:///tmp/i.png".into(), "s".into(), String::new(), actions, &HashMap::new(), -1);
        assert!(n.has_default());
        assert_eq!(n.buttons().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["reply"]);
        assert_eq!(n.icon, "/tmp/i.png");
    }

    #[test]
    fn raw_images_become_rgba() {
        // 2x1 RGB with a padded row stride of 8.
        let data: Vec<u8> = vec![255, 0, 0, 0, 255, 0, 9, 9];
        let value = OwnedValue::try_from(zbus::zvariant::Value::from((2i32, 1i32, 8i32, false, 8i32, 3i32, data))).unwrap();
        let img = image(&value).unwrap();
        assert_eq!((img.width, img.height), (2, 1));
        assert_eq!(*img.rgba, vec![255, 0, 0, 255, 0, 255, 0, 255]);
    }
}
