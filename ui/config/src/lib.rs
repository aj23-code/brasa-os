//! Brasa's settings file: `$XDG_CONFIG_HOME/brasa/settings.toml` (normally
//! `~/.config/brasa/settings.toml`). The compositor reads it at start and
//! again whenever it changes; the Settings app writes it. Anything missing
//! takes its default, so an empty or absent file is fine, and a broken one is
//! reported and ignored.
//!
//! ```toml
//! [appearance]
//! mode = "dark"                 # or "light"; leave out for the session's default
//! accent = "ember"              # ember, red, pink, purple, blue, teal, green, graphite
//! wallpaper = "Brasa-Halo"      # an installed wallpaper (share/wallpapers/<id>),
//!                               # or an image file ("/home/me/Pictures/hills.jpg")
//!
//! [idle]
//! lock_after = 300              # seconds without input before locking; 0 never
//! screen_off_after = 600        # ...before the screens turn off; 0 never
//! screen_off_when_locked = 60   # ...once locked; 0 never
//! sleep_after = 0               # ...before the computer sleeps; 0 never
//!
//! [power]
//! power_button = "shut-down"    # sleep, shut-down, lock or nothing
//! lid = "sleep"                 # closing a laptop's lid: sleep, lock or nothing
//!
//! [input]
//! keyboard_layouts = ["us", "de:nodeadkeys"]   # layout, or layout:variant; Super+Space switches
//! repeat_delay = 400            # ms before a held key repeats
//! repeat_rate = 30              # repeats a second
//! mouse_speed = 0.0             # -1 (slow) to 1 (fast)
//! mouse_acceleration = true
//! mouse_natural_scroll = false
//! touchpad_speed = 0.0
//! touchpad_tap = true           # tap to click
//! touchpad_natural_scroll = false
//!
//! [apps]
//! terminal = "foot"             # what Super+Enter starts
//!
//! [notifications]
//! sounds = true                 # a sound with each notification (not low-priority ones)
//! [notifications.apps."org.mozilla.firefox"]   # by desktop-file id, or the app's name
//! allowed = true                # false: its notifications are dropped
//! popups = true                 # false: only in the Notifications menu
//! sound = true                 # Brasa's sound; off to start with for apps that play their own (Discord, Slack, Steam, ...)
//!
//! [dock]
//! pinned = ["firefox.desktop", "com.system76.CosmicFiles.desktop"]   # in order; leave out for Brasa's
//!
//! [tray]
//! drawer = ["nextcloud/Nextcloud"]   # background-app icons kept in the tray drawer (program/item id)
//!
//! [[display]]
//! id = "Dell Inc. DELL U2720Q 4XKD123"   # make, model, serial (or the connector, "HDMI-A-1")
//! enabled = true
//! width = 3840                  # the mode; leave out for the screen's preferred one
//! height = 2160
//! refresh = 60.0                # Hz
//! x = 0                         # position, in logical pixels
//! y = 0
//! scale = 2.0
//! ```

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(skip_serializing_if = "Appearance::is_unset")]
    pub appearance: Appearance,
    pub idle: Idle,
    #[serde(skip_serializing_if = "is_default")]
    pub power: Power,
    #[serde(skip_serializing_if = "is_default")]
    pub input: Input,
    #[serde(skip_serializing_if = "is_default")]
    pub apps: Apps,
    #[serde(skip_serializing_if = "is_default")]
    pub dock: Dock,
    #[serde(skip_serializing_if = "is_default")]
    pub notifications: Notifications,
    #[serde(skip_serializing_if = "is_default")]
    pub tray: Tray,
    #[serde(skip_serializing_if = "is_default")]
    pub night_light: NightLight,
    #[serde(rename = "display", skip_serializing_if = "Vec::is_empty")]
    pub displays: Vec<Display>,
}

/// How the desktop looks. Anything left out takes the session's default.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// "dark" or "light".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Kindling's accent colour by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// An installed wallpaper's id, or the path of an image file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wallpaper: Option<String>,
}

impl Appearance {
    pub fn is_unset(&self) -> bool {
        self == &Appearance::default()
    }

    /// Where the wallpaper is: an image file as given, else an installed
    /// wallpaper folder (the user's own first, then the system's).
    pub fn wallpaper_path(&self) -> Option<PathBuf> {
        let w = self.wallpaper.as_deref().filter(|w| !w.is_empty())?;
        if w.contains('/') {
            return Some(PathBuf::from(w));
        }
        wallpaper_dirs().into_iter().map(|d| d.join(w)).find(|p| p.is_dir())
    }
}

/// Where installed wallpapers live (KDE's package layout, as
/// `pkgs/brasa-wallpapers.nix` makes them): the user's, then the system's.
pub fn wallpaper_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share"))) {
        dirs.push(data.join("wallpapers"));
    }
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    for d in system.split(':').filter(|d| !d.is_empty()).chain(["/run/current-system/sw/share"]) {
        let d = PathBuf::from(d).join("wallpapers");
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs
}

/// What happens when no one touches the keyboard, pointer or touchpad.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Idle {
    /// Seconds before the session locks; 0 never.
    pub lock_after: u64,
    /// Seconds before the screens turn off; 0 never.
    pub screen_off_after: u64,
    /// Seconds before the screens turn off once locked; 0 never.
    pub screen_off_when_locked: u64,
    /// Seconds before the computer sleeps; 0 never.
    pub sleep_after: u64,
}

impl Default for Idle {
    fn default() -> Self {
        Idle { lock_after: 300, screen_off_after: 600, screen_off_when_locked: 60, sleep_after: 0 }
    }
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    v == &T::default()
}

/// What pressing the power button or closing the lid does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PowerAction {
    Sleep,
    ShutDown,
    Lock,
    Nothing,
}

/// The power button and the lid (the session handles them instead of logind).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Power {
    pub power_button: PowerAction,
    /// Closing a laptop's lid (nothing happens while another screen is on).
    pub lid: PowerAction,
}

impl Default for Power {
    fn default() -> Self {
        // What logind does by itself.
        Power { power_button: PowerAction::ShutDown, lid: PowerAction::Sleep }
    }
}

/// Keyboards, mice and touchpads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Input {
    /// XKB layouts, "layout" or "layout:variant"; empty: the session's.
    pub keyboard_layouts: Vec<String>,
    /// Milliseconds before a held key repeats.
    pub repeat_delay: u32,
    /// Repeats a second.
    pub repeat_rate: u32,
    /// -1 (slow) to 1 (fast).
    pub mouse_speed: f64,
    pub mouse_acceleration: bool,
    pub mouse_natural_scroll: bool,
    pub touchpad_speed: f64,
    pub touchpad_tap: bool,
    pub touchpad_natural_scroll: bool,
}

impl Default for Input {
    fn default() -> Self {
        Input {
            keyboard_layouts: Vec::new(),
            repeat_delay: 400,
            repeat_rate: 30,
            mouse_speed: 0.0,
            mouse_acceleration: true,
            mouse_natural_scroll: false,
            touchpad_speed: 0.0,
            touchpad_tap: true,
            touchpad_natural_scroll: false,
        }
    }
}

impl Input {
    /// The layouts and variants as XKB wants them: ("us,de", ",nodeadkeys").
    pub fn xkb(&self) -> Option<(String, String)> {
        if self.keyboard_layouts.is_empty() {
            return None;
        }
        let (layouts, variants): (Vec<&str>, Vec<&str>) = self.keyboard_layouts.iter().map(|l| l.split_once(':').unwrap_or((l.as_str(), ""))).unzip();
        Some((layouts.join(","), variants.join(",")))
    }
}

/// Default programs the session itself starts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Apps {
    /// What Super+Enter starts (a command); unset: the session's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
}

/// Night light: warmer colours in the evening, easier on the eyes. The
/// screens warm up over half an hour from `from`, and cool back down over
/// half an hour until `to` (local times, "HH:MM").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NightLight {
    pub enabled: bool,
    /// How warm, in kelvin: 6500 is daylight (no change), lower is warmer.
    pub warmth: u32,
    pub from: String,
    pub to: String,
}

impl Default for NightLight {
    fn default() -> Self {
        NightLight { enabled: false, warmth: 4000, from: "20:00".into(), to: "07:00".into() }
    }
}

impl NightLight {
    /// The colour temperature wanted at `minute` (minutes since local
    /// midnight): 6500 by day, `warmth` at night, eased between.
    pub fn kelvin_at(&self, minute: u32) -> u32 {
        const DAY: f32 = 6500.0;
        const RAMP: f32 = 30.0;
        let (Some(from), Some(to)) = (minutes(&self.from), minutes(&self.to)) else { return DAY as u32 };
        if !self.enabled || from == to {
            return DAY as u32;
        }
        let night = self.warmth.clamp(1000, 6500) as f32;
        // Minutes since `start`, wrapping round midnight.
        let since = |start: u32| ((minute + 1440 - start) % 1440) as f32;
        let length = ((to + 1440 - from) % 1440) as f32;
        let into = since(from);
        let amount = if into < length {
            // Night: warming over the first half hour, cooling over the last.
            (into / RAMP).min((length - into) / RAMP).min(1.0)
        } else {
            0.0
        };
        (DAY + (night - DAY) * amount).round() as u32
    }
}

/// "HH:MM" as minutes since midnight.
pub fn minutes(time: &str) -> Option<u32> {
    let (h, m) = time.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Notifications: sounds, and what each app may do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notifications {
    pub sounds: bool,
    /// By desktop-file id (without ".desktop"), or the app's name when it
    /// doesn't give one. Apps not listed get `AppNotifications::default_for`:
    /// everything, except Brasa's sound for apps that play their own.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub apps: std::collections::BTreeMap<String, AppNotifications>,
}

impl Default for Notifications {
    fn default() -> Self {
        Notifications { sounds: true, apps: Default::default() }
    }
}

impl Notifications {
    /// What app `key` may do.
    pub fn app(&self, key: &str) -> AppNotifications {
        self.apps.get(key).cloned().unwrap_or_else(|| AppNotifications::default_for(key))
    }
}

/// Apps that play their own sound with each notification (chat apps, mostly):
/// Brasa's sound on top of theirs doubled up. By desktop-file id or name,
/// without case. They still get popups; their Brasa sound can be turned on in
/// Settings.
const OWN_SOUND: &[&str] = &[
    "com.discordapp.Discord",
    "discord",
    "dev.vencord.Vesktop",
    "vesktop",
    "com.slack.Slack",
    "slack",
    "org.telegram.desktop",
    "telegram-desktop",
    "org.signal.Signal",
    "signal-desktop",
    "signal",
    "im.riot.Riot",
    "element-desktop",
    "element",
    "com.github.IsmaelMartinez.teams_for_linux",
    "teams-for-linux",
    "us.zoom.Zoom",
    "zoom",
    "com.valvesoftware.Steam",
    "steam",
];

/// Whether app `key` plays its own notification sound.
pub fn plays_own_sound(key: &str) -> bool {
    let key = key.trim_end_matches(".desktop");
    OWN_SOUND.iter().any(|k| k.eq_ignore_ascii_case(key))
}

/// What one app's notifications may do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppNotifications {
    pub allowed: bool,
    pub popups: bool,
    pub sound: bool,
}

impl Default for AppNotifications {
    fn default() -> Self {
        AppNotifications { allowed: true, popups: true, sound: true }
    }
}

impl AppNotifications {
    /// What app `key` may do until changed: everything, but no Brasa sound
    /// for an app that plays its own (`plays_own_sound`).
    pub fn default_for(key: &str) -> Self {
        AppNotifications { sound: !plays_own_sound(key), ..AppNotifications::default() }
    }
}

/// The dock.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    /// The apps kept in the dock, by desktop-file id, in order; unset:
    /// Brasa's own choice (files, terminal, browser, store, settings).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pinned: Option<Vec<String>>,
    /// Keep the dock hidden until the pointer reaches the bottom of the
    /// screen (unset: hidden only behind a maximised or full-screen window).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub autohide: bool,
}

/// The bar's tray of background-app icons.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tray {
    /// Icons kept in the drawer (the bar's arrow menu) even when there is
    /// room in the bar, by the app's program name and its icon's id
    /// ("program/id", as the bar's tray reads them).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub drawer: Vec<String>,
}

/// Seconds to a duration, 0 meaning never.
pub fn after(secs: u64) -> Option<Duration> {
    (secs > 0).then(|| Duration::from_secs(secs))
}

/// One screen's arrangement, remembered by which screen it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    /// Make, model and serial number (so the same screen is recognised on
    /// any port), or the connector name when the screen doesn't say.
    pub id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Hz.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// The main display: the menu bar and dock are on it (one screen has it;
    /// none means the leftmost screen).
    #[serde(default, skip_serializing_if = "is_default")]
    pub main: bool,
}

/// A connected screen, for working out which is the main display.
#[derive(Clone, Copy, Debug)]
pub struct Screen<'a> {
    /// As in `Display::id`: make, model and serial, or empty.
    pub id: &'a str,
    /// The connector, e.g. "DP-1".
    pub connector: &'a str,
    /// Where it is in the arrangement.
    pub x: i32,
    pub y: i32,
}

fn yes() -> bool {
    true
}

impl Settings {
    /// The saved arrangement for a screen: by make/model/serial, else by
    /// connector name.
    pub fn display(&self, id: &str, connector: &str) -> Option<&Display> {
        self.displays.iter().find(|d| d.id == id).or_else(|| self.displays.iter().find(|d| d.id == connector))
    }

    /// The main display among these connected screens (its connector): the
    /// one chosen in Settings, else the leftmost (then topmost).
    pub fn main_display<'a>(&self, screens: &[Screen<'a>]) -> Option<&'a str> {
        let chosen = screens.iter().find(|s| {
            let id = if s.id.is_empty() { s.connector } else { s.id };
            self.display(id, s.connector).is_some_and(|d| d.main)
        });
        chosen.or_else(|| screens.iter().min_by_key(|s| (s.x, s.y))).map(|s| s.connector)
    }

    /// Make the screen `id` the main display (and no other).
    pub fn set_main_display(&mut self, id: &str) {
        for d in &mut self.displays {
            d.main = d.id == id;
        }
        if !self.displays.iter().any(|d| d.id == id) {
            self.displays.push(Display { id: id.into(), enabled: true, width: None, height: None, refresh: None, x: None, y: None, scale: None, main: true });
        }
    }

    pub fn parse(text: &str) -> Result<Settings, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).unwrap_or_default()
    }
}

/// Where the file lives.
pub fn path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("brasa").join("settings.toml")
}

/// Read the settings: defaults when there is no file; defaults and the reason
/// when it can't be read.
pub fn load_from(path: &Path) -> (Settings, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => match Settings::parse(&text) {
            Ok(s) => (s, None),
            Err(e) => (Settings::default(), Some(format!("{}: {e}", path.display()))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Settings::default(), None),
        Err(e) => (Settings::default(), Some(format!("{}: {e}", path.display()))),
    }
}

/// Write the settings in one go (a reader never sees half a file).
pub fn save_to(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.new");
    std::fs::write(&tmp, settings.to_toml())?;
    std::fs::rename(&tmp, path)
}

/// Notices when the file changes (checked by modification time, cheaply).
pub struct Watch {
    path: PathBuf,
    seen: Option<SystemTime>,
}

impl Watch {
    pub fn new(path: PathBuf) -> Self {
        let seen = modified(&path);
        Watch { path, seen }
    }

    /// Has the file changed (appeared, gone, rewritten) since last asked?
    pub fn changed(&mut self) -> bool {
        let now = modified(&self.path);
        let changed = now != self.seen;
        self.seen = now;
        changed
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_drawer_round_trips() {
        let s = Settings::parse("[tray]\ndrawer = [\"steam/steam\"]\n").unwrap();
        assert_eq!(s.tray.drawer, vec!["steam/steam".to_string()]);
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
        assert!(!Settings::default().to_toml().contains("[tray]"));
    }

    #[test]
    fn dock_order_round_trips() {
        let s = Settings::parse("[dock]\npinned = [\"b.desktop\", \"a.desktop\"]\n").unwrap();
        assert_eq!(s.dock.pinned.as_deref(), Some(&["b.desktop".to_string(), "a.desktop".to_string()][..]));
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
        assert!(!Settings::default().to_toml().contains("[dock]"));
    }

    #[test]
    fn notification_choices_round_trip() {
        let s = Settings::parse("[notifications]\nsounds = false\n[notifications.apps.\"org.example.Chat\"]\npopups = false\n").unwrap();
        assert!(!s.notifications.sounds);
        let chat = s.notifications.app("org.example.Chat");
        assert!(chat.allowed && !chat.popups && chat.sound);
        // Apps that play their own sound get no Brasa sound until asked.
        let d = Settings::default().notifications;
        assert!(!d.app("com.discordapp.Discord").sound && d.app("com.discordapp.Discord").popups);
        assert!(!d.app("Discord.desktop").sound);
        assert!(d.app("org.gnome.Calendar").sound);
        assert_eq!(s.notifications.app("other"), AppNotifications::default());
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
        assert!(!Settings::default().to_toml().contains("notifications"));
    }

    #[test]
    fn empty_file_is_all_defaults() {
        assert_eq!(Settings::parse("").unwrap(), Settings::default());
        assert_eq!(Settings::default().idle.lock_after, 300);
    }

    #[test]
    fn reads_what_it_writes() {
        let s = Settings {
            appearance: Appearance::default(),
            idle: Idle { lock_after: 120, screen_off_after: 0, screen_off_when_locked: 30, sleep_after: 900 },
            power: Power { power_button: PowerAction::Sleep, lid: PowerAction::Nothing },
            input: Input { keyboard_layouts: vec!["us".into(), "de:nodeadkeys".into()], touchpad_tap: false, ..Input::default() },
            apps: Apps { terminal: Some("foot".into()) },
            dock: Dock { pinned: Some(vec!["firefox.desktop".into()]), autohide: false },
            notifications: Notifications::default(),
            tray: Tray::default(),
            night_light: NightLight { enabled: true, ..NightLight::default() },
            displays: vec![Display { id: "QEMU QEMU Monitor".into(), enabled: true, width: Some(1280), height: Some(800), refresh: Some(60.0), x: Some(0), y: Some(0), scale: Some(1.0), main: true }],
        };
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
    }

    #[test]
    fn main_display_is_the_chosen_one_else_the_leftmost() {
        let screens = [
            Screen { id: "Dell U2720Q 123", connector: "DP-1", x: 1920, y: 0 },
            Screen { id: "", connector: "HDMI-A-1", x: 0, y: 0 },
        ];
        let mut s = Settings::default();
        assert_eq!(s.main_display(&screens), Some("HDMI-A-1"));
        s.set_main_display("Dell U2720Q 123");
        assert_eq!(s.main_display(&screens), Some("DP-1"));
        // Chosen by connector when the screen gives no make or model.
        s.set_main_display("HDMI-A-1");
        assert_eq!(s.main_display(&screens), Some("HDMI-A-1"));
        assert_eq!(s.displays.iter().filter(|d| d.main).count(), 1);
        // The chosen screen unplugged: the leftmost one left.
        assert_eq!(s.main_display(&screens[..1]), Some("DP-1"));
        assert_eq!(s.main_display(&[]), None);
    }

    #[test]
    fn partial_settings_keep_the_other_defaults() {
        let s = Settings::parse("[idle]\nlock_after = 60\n\n[[display]]\nid = \"HDMI-A-1\"\nscale = 1.5\n").unwrap();
        assert_eq!(s.idle.lock_after, 60);
        assert_eq!(s.idle.screen_off_after, 600);
        assert!(s.displays[0].enabled);
        assert_eq!(s.display("Some Screen", "HDMI-A-1").and_then(|d| d.scale), Some(1.5));
        assert!(s.display("Some Screen", "DP-1").is_none());
        assert_eq!(after(0), None);
    }

    #[test]
    fn appearance_is_optional_and_round_trips() {
        let s = Settings::parse("[appearance]\nmode = \"light\"\naccent = \"teal\"\n").unwrap();
        assert_eq!(s.appearance.mode.as_deref(), Some("light"));
        assert_eq!(s.appearance.wallpaper, None);
        assert_eq!(Settings::parse(&s.to_toml()).unwrap(), s);
        // Unset appearance isn't written at all.
        assert!(!Settings::default().to_toml().contains("appearance"));
        let custom = Appearance { wallpaper: Some("/tmp/x.jpg".into()), ..Appearance::default() };
        assert_eq!(custom.wallpaper_path(), Some(PathBuf::from("/tmp/x.jpg")));
    }

    #[test]
    fn layouts_join_for_xkb() {
        let i = Input { keyboard_layouts: vec!["us".into(), "de:nodeadkeys".into()], ..Input::default() };
        assert_eq!(i.xkb(), Some(("us,de".into(), ",nodeadkeys".into())));
        assert_eq!(Input::default().xkb(), None);
        assert!(!Settings::default().to_toml().contains("[power]"));
        let p = Settings::parse("[power]\npower_button = \"nothing\"\n").unwrap();
        assert_eq!(p.power.power_button, PowerAction::Nothing);
        assert_eq!(p.power.lid, PowerAction::Sleep);
    }

    #[test]
    fn broken_file_is_reported_not_fatal() {
        assert!(Settings::parse("[idle\nlock_after =").is_err());
    }

    #[test]
    fn saves_and_notices_changes() {
        let dir = std::env::temp_dir().join(format!("brasa-config-test-{}", std::process::id()));
        let path = dir.join("settings.toml");
        let mut watch = Watch::new(path.clone());
        assert!(!watch.changed());
        save_to(&path, &Settings::default()).unwrap();
        assert!(watch.changed());
        assert_eq!(load_from(&path).0, Settings::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn night_light_warms_and_cools() {
        let n = NightLight { enabled: true, warmth: 4000, from: "20:00".into(), to: "07:00".into() };
        assert_eq!(n.kelvin_at(12 * 60), 6500);
        assert_eq!(n.kelvin_at(20 * 60), 6500);
        assert_eq!(n.kelvin_at(20 * 60 + 15), 5250);
        assert_eq!(n.kelvin_at(23 * 60), 4000);
        assert_eq!(n.kelvin_at(3 * 60), 4000);
        assert_eq!(n.kelvin_at(6 * 60 + 45), 5250);
        assert_eq!(n.kelvin_at(7 * 60), 6500);
        assert_eq!(NightLight { enabled: false, ..n.clone() }.kelvin_at(23 * 60), 6500);
        assert_eq!(minutes("7:05"), Some(425));
        assert_eq!(minutes("24:00"), None);
    }
}
