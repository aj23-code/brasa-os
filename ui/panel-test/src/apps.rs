//! Dock apps for the test panel: read from installed .desktop files, with their
//! real icons from the icon theme, and whether each one is running.

use std::path::{Path, PathBuf};

use iced::widget::{container, image, svg};
use iced::{border, Background, Element};
use kindling::icons::Weight;
use kindling::{icon, Icon, Mode};

/// Pinned apps, by desktop-file id: the first installed one of each group
/// (Brasa's core apps, else Plasma's on the interim desktop). Groups with
/// nothing installed are skipped. (Brasa's launcher joins the dock later.)
const PINNED: [&[&str]; 5] = [
    &["com.system76.CosmicFiles.desktop", "org.kde.dolphin.desktop", "org.gnome.Nautilus.desktop"],
    &["com.system76.CosmicTerm.desktop", "org.kde.konsole.desktop", "foot.desktop"],
    &["firefox.desktop"],
    &["com.system76.CosmicStore.desktop", "org.kde.discover.desktop"],
    &["brasa-settings.desktop", "systemsettings.desktop"],
];

#[derive(Clone, Debug)]
pub enum AppIcon {
    /// Read when found, so an icon redrawn in a new accent colour shows once
    /// looked up again (a handle by path would keep iced's cached picture).
    Svg(svg::Handle),
    Raster(PathBuf),
    /// Pixels an app sent (tray icons).
    Pixels(image::Handle),
    Missing,
}

#[derive(Clone, Debug)]
pub struct App {
    /// Its desktop-file id ("firefox.desktop"), when it has one: what the
    /// settings file keeps in the dock.
    pub desktop: Option<String>,
    pub exec: Vec<String>,
    pub icon: AppIcon,
    /// Names a window of this app may report as its app id: the desktop-file
    /// id, its StartupWMClass and the program name.
    pub ids: Vec<String>,
    /// The shortcuts its desktop file offers ("New Private Window"), for the
    /// dock's menu.
    pub actions: Vec<Action>,
}

/// One of an app's desktop actions ([Desktop Action ...]).
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    /// Its id in the desktop file ("new-window").
    pub id: String,
    pub name: String,
    pub exec: Vec<String>,
}

impl Action {
    /// Whether it opens another window of the app, which the dock's menu
    /// offers as "New window" (and doesn't list twice).
    pub fn is_new_window(&self) -> bool {
        let id = self.id.to_lowercase().replace(['_', ' '], "-");
        let name = self.name.to_lowercase();
        id == "new-window" || id == "newwindow" || name == "new window" || name == "open a new window"
    }
}

impl AppIcon {
    /// The icon at `size`; a missing one is a plain tile with `fallback` on it.
    pub fn view<'a, M: 'a>(&self, mode: Mode, size: f32, fallback: Icon) -> Element<'a, M> {
        self.view_faded(mode, size, fallback, 1.0)
    }

    /// The icon drawn partly see-through (0 hidden, 1 solid), for fading in.
    pub fn view_faded<'a, M: 'a>(&self, mode: Mode, size: f32, fallback: Icon, opacity: f32) -> Element<'a, M> {
        match self {
            AppIcon::Svg(handle) => svg(handle.clone()).width(size).height(size).opacity(opacity).into(),
            AppIcon::Raster(path) => image(image::Handle::from_path(path)).width(size).height(size).opacity(opacity).into(),
            AppIcon::Pixels(handle) => image(handle.clone()).width(size).height(size).opacity(opacity).into(),
            AppIcon::Missing => {
                let p = mode.palette();
                let (fill, fg) = (p.control_hover, p.text.primary);
                container(icon(fallback, Weight::Fill, size * 0.55, fg))
                    .center_x(size)
                    .center_y(size)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(fill)),
                        border: border::rounded(size * 0.24),
                        ..container::Style::default()
                    })
                    .into()
            }
        }
    }
}

impl App {
    pub fn icon<'a, M: 'a>(&self, mode: Mode, size: f32) -> Element<'a, M> {
        self.icon.view(mode, size, Icon::Settings)
    }

    /// Whether a window's app id belongs to this app.
    pub fn matches(&self, app_id: &str) -> bool {
        !app_id.is_empty() && self.ids.iter().any(|id| id.eq_ignore_ascii_case(app_id))
    }

    fn process_name(&self) -> Option<String> {
        let cmd = self.exec.first()?;
        let base = Path::new(cmd).file_name()?.to_string_lossy().to_string();
        // /proc/<pid>/comm holds at most 15 characters.
        Some(base.chars().take(15).collect())
    }
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".into())
        .split(':')
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .collect();
    dirs.push("/run/current-system/sw/share".into());
    if let Ok(home) = std::env::var("HOME") {
        dirs.insert(0, Path::new(&home).join(".local/share"));
    }
    dirs
}

struct Desktop {
    name: String,
    exec: Vec<String>,
    icon: String,
    wm_class: Option<String>,
    /// Hidden from app lists (NoDisplay, Hidden, or not an application).
    hidden: bool,
    /// OnlyShowIn and NotShowIn: the desktops it is for, and not for.
    only_in: Option<Vec<String>>,
    not_in: Vec<String>,
    /// GenericName, Comment and Keywords, for searching.
    about: String,
    actions: Vec<Action>,
}

fn read_desktop(id: &str) -> Option<Desktop> {
    let text = data_dirs()
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join("applications").join(id)).ok())?;
    parse_desktop(&text)
}

/// An Exec line as a command: field codes (%U, %f) dropped.
fn exec_words(v: &str) -> Vec<String> {
    v.split_whitespace().filter(|a| !a.starts_with('%')).map(str::to_string).collect()
}

fn parse_desktop(text: &str) -> Option<Desktop> {
    let mut in_entry = false;
    // The [Desktop Action id] section being read, and those read.
    let mut in_action: Option<usize> = None;
    let mut actions: Vec<Action> = Vec::new();
    let mut listed: Option<Vec<String>> = None;
    let (mut exec, mut icon, mut wm_class, mut name) = (None, None, None, None);
    let mut hidden = false;
    let mut about = String::new();
    let (mut only_in, mut not_in) = (None, Vec::new());
    let list = |v: &str| v.split(';').filter(|d| !d.is_empty()).map(str::to_string).collect::<Vec<_>>();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            in_action = line.strip_prefix("[Desktop Action ").and_then(|r| r.strip_suffix(']')).map(|id| {
                actions.push(Action { id: id.to_string(), name: String::new(), exec: Vec::new() });
                actions.len() - 1
            });
            continue;
        }
        if let Some(i) = in_action {
            if let Some(v) = line.strip_prefix("Name=") {
                if actions[i].name.is_empty() {
                    actions[i].name = v.to_string();
                }
            } else if let Some(v) = line.strip_prefix("Exec=") {
                if actions[i].exec.is_empty() {
                    actions[i].exec = exec_words(v);
                }
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Name=") {
            name.get_or_insert_with(|| v.to_string());
        } else if let Some(v) = line.strip_prefix("Exec=") {
            exec.get_or_insert_with(|| exec_words(v));
        } else if let Some(v) = line.strip_prefix("Actions=") {
            listed = Some(list(v));
        } else if let Some(v) = line.strip_prefix("Icon=") {
            icon.get_or_insert_with(|| v.to_string());
        } else if let Some(v) = line.strip_prefix("StartupWMClass=") {
            wm_class.get_or_insert_with(|| v.to_string());
        } else if line == "NoDisplay=true" || line == "Hidden=true" {
            hidden = true;
        } else if let Some(v) = line.strip_prefix("OnlyShowIn=") {
            only_in = Some(list(v));
        } else if let Some(v) = line.strip_prefix("NotShowIn=") {
            not_in = list(v);
        } else if line.starts_with("Type=") && line != "Type=Application" {
            hidden = true;
        } else if let Some(v) = ["GenericName=", "Comment=", "Keywords="].iter().find_map(|k| line.strip_prefix(k)) {
            about.push(' ');
            about.push_str(&v.replace(';', " "));
        }
    }
    // Only the actions the entry lists, in its order, and only usable ones.
    let actions = listed
        .unwrap_or_default()
        .iter()
        .filter_map(|id| actions.iter().find(|a| &a.id == id))
        .filter(|a| !a.name.is_empty() && !a.exec.is_empty())
        .cloned()
        .collect();
    Some(Desktop { name: name.unwrap_or_default(), exec: exec?, icon: icon.unwrap_or_default(), wm_class, hidden, only_in, not_in, about, actions })
}

fn app_from_desktop(id: &str) -> Option<App> {
    let d = read_desktop(id)?;
    let mut ids = vec![id.trim_end_matches(".desktop").to_string()];
    ids.extend(d.wm_class);
    if let Some(program) = d.exec.first().and_then(|c| Path::new(c).file_name()).map(|n| n.to_string_lossy().to_string()) {
        ids.push(program);
    }
    Some(App { desktop: Some(id.to_string()), exec: d.exec, icon: find_icon(&d.icon), ids, actions: d.actions })
}

/// The dock entry for a window whose app isn't pinned: from its desktop file
/// when one has the window's app id as its name, else a plain placeholder icon.
pub fn app_for_window(app_id: &str) -> App {
    app_from_desktop(&format!("{app_id}.desktop"))
        .or_else(|| app_from_desktop(&format!("{}.desktop", app_id.to_lowercase())))
        .unwrap_or_else(|| App { desktop: None, exec: Vec::new(), icon: find_icon(app_id), ids: vec![app_id.to_string()], actions: Vec::new() })
}

/// The name to show for a window's app: its desktop file's Name, else the app
/// id made readable ("org.gnome.Nautilus" reads "Nautilus", "foot" "Foot"),
/// else the window title.
pub fn app_name(app_id: &str, title: &str) -> String {
    let from_file = [format!("{app_id}.desktop"), format!("{}.desktop", app_id.to_lowercase())]
        .iter()
        .find_map(|id| read_desktop(id).map(|d| d.name).filter(|n| !n.is_empty()));
    if let Some(name) = from_file {
        return name;
    }
    readable_id(app_id).unwrap_or_else(|| title.to_string())
}

fn readable_id(app_id: &str) -> Option<String> {
    let last = app_id.rsplit('.').next().filter(|s| !s.is_empty())?;
    let mut chars = last.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect::<String>().replace(['-', '_'], " "))
}

/// A notification's icon: its icon name or file, else its app's desktop-file
/// icon, else one named after the app.
pub fn notification_icon(icon: &str, desktop_entry: &str, app: &str) -> AppIcon {
    let from_entry = |id: &str| {
        (!id.is_empty())
            .then(|| read_desktop(&format!("{id}.desktop")).or_else(|| read_desktop(&format!("{}.desktop", id.to_lowercase()))))
            .flatten()
            .map(|d| find_icon(&d.icon))
    };
    [
        (!icon.is_empty()).then(|| find_icon(icon)),
        from_entry(desktop_entry),
        from_entry(icon),
        (!app.is_empty()).then(|| find_icon(&app.to_lowercase())),
    ]
    .into_iter()
    .flatten()
    .find(|i| !matches!(i, AppIcon::Missing))
    .unwrap_or(AppIcon::Missing)
}

/// A tray icon by name: the app's own folder first (`theme_path`, flat or
/// laid out as a theme), then the panel and status icons of the Papirus
/// variant that suits the bar (light icons on the dark bar), then app icons.
pub fn tray_icon(name: &str, theme_path: &str, dark: bool) -> AppIcon {
    if name.is_empty() {
        return AppIcon::Missing;
    }
    let as_path = Path::new(name);
    if as_path.is_absolute() && as_path.exists() {
        return classify(as_path.to_path_buf());
    }
    const SIZES: [&str; 7] = ["22x22", "24x24", "16x16", "32x32", "48x48", "scalable", "64x64"];
    const KINDS: [&str; 4] = ["panel", "status", "apps", "devices"];
    let file = |dir: &Path| {
        ["svg", "png"].iter().map(|ext| dir.join(format!("{name}.{ext}"))).find(|p| p.exists())
    };
    if !theme_path.is_empty() {
        let root = Path::new(theme_path);
        if let Some(p) = file(root) {
            return classify(p);
        }
        for theme in ["hicolor", ""] {
            for size in SIZES {
                for kind in KINDS {
                    if let Some(p) = file(&root.join(theme).join(size).join(kind)) {
                        return classify(p);
                    }
                }
            }
        }
    }
    let papirus = if dark { "Papirus-Dark" } else { "Papirus-Light" };
    for dir in data_dirs() {
        for theme in [papirus, "Papirus", "hicolor"] {
            for size in SIZES {
                for kind in ["panel", "status"] {
                    if let Some(p) = file(&dir.join("icons").join(theme).join(size).join(kind)) {
                        return classify(p);
                    }
                }
            }
        }
    }
    find_icon(name)
}

fn find_icon(name: &str) -> AppIcon {
    let as_path = Path::new(name);
    if as_path.is_absolute() && as_path.exists() {
        return classify(as_path.to_path_buf());
    }
    // Papirus first: the icon theme Brasa gives apps.
    const THEMES: [&str; 5] = ["Papirus", "breeze", "breeze-dark", "Adwaita", "hicolor"];
    const SUBDIRS: [&str; 7] = ["apps/48", "scalable/apps", "apps/64", "48x48/apps", "64x64/apps", "128x128/apps", "256x256/apps"];
    for dir in data_dirs() {
        for theme in THEMES {
            for sub in SUBDIRS {
                for ext in ["svg", "png"] {
                    let path = dir.join("icons").join(theme).join(sub).join(format!("{name}.{ext}"));
                    if path.exists() {
                        return classify(path);
                    }
                }
            }
        }
        let pixmap = dir.join("pixmaps").join(format!("{name}.png"));
        if pixmap.exists() {
            return classify(pixmap);
        }
    }
    AppIcon::Missing
}

fn classify(path: PathBuf) -> AppIcon {
    if path.extension().is_some_and(|e| e == "svg") {
        match std::fs::read(&path) {
            Ok(bytes) => AppIcon::Svg(svg::Handle::from_memory(bytes)),
            Err(_) => AppIcon::Missing,
        }
    } else {
        AppIcon::Raster(path)
    }
}

impl Desktop {
    /// Whether app lists on these desktops (XDG_CURRENT_DESKTOP) show it.
    fn shown_on(&self, desktops: &[&str]) -> bool {
        let on = |list: &[String]| list.iter().any(|d| desktops.iter().any(|c| c.eq_ignore_ascii_case(d)));
        !self.hidden && self.only_in.as_deref().is_none_or(on) && !on(&self.not_in)
    }
}

/// Apps the app menu leaves out although they ask to be listed: tools for
/// settings Brasa already writes itself (Qt's look comes from Kindling).
const NOT_LISTED: [&str; 2] = ["qt5ct.desktop", "qt6ct.desktop"];

/// An app in the app menu.
#[derive(Clone, Debug)]
pub struct Listed {
    pub name: String,
    pub app: App,
    /// Name, generic name, comment and keywords, lower case, for searching.
    search: String,
}

impl Listed {
    /// Whether every word of a search is in this app's name or description.
    pub fn matches(&self, query: &str) -> bool {
        query.to_lowercase().split_whitespace().all(|w| self.search.contains(w))
    }

    /// Sorts name matches first: starting with the search, then containing it.
    pub fn rank(&self, query: &str) -> u8 {
        let (name, q) = (self.name.to_lowercase(), query.trim().to_lowercase());
        if name.starts_with(&q) {
            0
        } else if name.contains(&q) {
            1
        } else {
            2
        }
    }
}

/// Every app installed for people to open, by name: each desktop file once
/// (the first data directory with it wins, as for the dock), without the
/// hidden ones.
pub fn all_apps() -> Vec<Listed> {
    let current = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "Brasa".into());
    let desktops: Vec<&str> = current.split(':').collect();
    let mut seen: std::collections::HashSet<String> = NOT_LISTED.iter().map(|s| s.to_string()).collect();
    let mut list = Vec::new();
    for dir in data_dirs() {
        let Ok(entries) = std::fs::read_dir(dir.join("applications")) else { continue };
        let mut files: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for path in files {
            let Some(id) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
            if !id.ends_with(".desktop") || !seen.insert(id.clone()) {
                continue;
            }
            let Some(d) = std::fs::read_to_string(&path).ok().and_then(|t| parse_desktop(&t)) else { continue };
            if !d.shown_on(&desktops) || d.name.is_empty() || d.exec.is_empty() {
                continue;
            }
            let search = format!("{} {}", d.name, d.about).to_lowercase();
            let mut ids = vec![id.trim_end_matches(".desktop").to_string()];
            ids.extend(d.wm_class);
            list.push(Listed { name: d.name, app: App { desktop: Some(id.clone()), exec: d.exec, icon: find_icon(&d.icon), ids, actions: d.actions }, search });
        }
    }
    list.sort_by_key(|l| l.name.to_lowercase());
    list
}

/// The icon of the dock's app-menu button (Brasa's own, in the accent colour).
pub fn menu_icon() -> AppIcon {
    find_icon("brasa-apps")
}

/// The apps kept in the dock, in order: as saved in the settings file
/// (`[dock] pinned`, skipping any no longer installed), else Brasa's own
/// choice, the first installed one of each group.
pub fn dock_apps() -> Vec<App> {
    match pinned_ids_saved() {
        Some(ids) => ids.iter().filter_map(|id| app_from_desktop(id)).collect(),
        None => PINNED.iter().filter_map(|group| group.iter().find_map(|id| app_from_desktop(id))).collect(),
    }
}

/// Settings > Appearance: keep the dock hidden until the pointer reaches
/// the bottom of the screen.
pub fn dock_autohide() -> bool {
    config::load_from(&config::path()).0.dock.autohide
}

fn pinned_ids_saved() -> Option<Vec<String>> {
    config::load_from(&config::path()).0.dock.pinned
}

/// The desktop-file ids kept in the dock, in order.
pub fn pinned_ids() -> Vec<String> {
    dock_apps().into_iter().filter_map(|a| a.desktop).collect()
}

/// Keep these apps in the dock, in this order (written to the settings file,
/// which the dock watches).
pub fn save_pinned(ids: Vec<String>) {
    let path = config::path();
    let (mut settings, problem) = config::load_from(&path);
    // A file that can't be read is left alone rather than overwritten.
    if let Some(problem) = problem {
        eprintln!("kindling: not saving the dock: {problem}");
        return;
    }
    settings.dock.pinned = Some(ids);
    if let Err(e) = config::save_to(&path, &settings) {
        eprintln!("kindling: could not save the dock: {e}");
    }
}

/// Add an app to the end of the dock, or take it off.
pub fn set_pinned(desktop: &str, keep: bool) {
    let mut ids = pinned_ids();
    ids.retain(|id| id != desktop);
    if keep {
        ids.push(desktop.to_string());
    }
    save_pinned(ids);
}

/// Pinned apps, then one entry for each other app with a window open, and
/// which of them are running.
pub fn with_windows(pinned: &[App], windows: &[crate::toplevels::Toplevel]) -> (Vec<App>, Vec<usize>) {
    let mut apps: Vec<App> = pinned.to_vec();
    for w in windows {
        if !w.app_id.is_empty() && !apps.iter().any(|a| a.matches(&w.app_id)) {
            apps.push(app_for_window(&w.app_id));
        }
    }
    let counts = apps.iter().map(|a| windows.iter().filter(|w| a.matches(&w.app_id)).count()).collect();
    (apps, counts)
}

/// Start an app. When the panel runs as a systemd service (the Brasa session
/// runs each panel as one), the app goes into its own scope, so it outlives
/// the panel: a panel exits when its screen is turned off or unplugged, and
/// systemd stops everything in the panel's service before starting it again.
/// Fails when the program isn't installed.
pub fn start<S: AsRef<std::ffi::OsStr>>(cmd: &str, args: &[S]) -> std::io::Result<()> {
    if program(cmd).is_none() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{cmd} is not installed")));
    }
    let mut command = if std::env::var_os("INVOCATION_ID").is_some() && program("systemd-run").is_some() {
        let mut c = std::process::Command::new("systemd-run");
        c.args(["--user", "--scope", "--collect", "--quiet", "--"]).arg(cmd);
        c
    } else {
        std::process::Command::new(cmd)
    };
    let mut child = command.args(args).spawn()?;
    // Collect it when it exits, so it doesn't stay behind as a zombie (which
    // also made the app menu think it was still open).
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Where a program is: a path as given, else the first match on PATH.
fn program(cmd: &str) -> Option<PathBuf> {
    if cmd.contains('/') {
        return Path::new(cmd).is_file().then(|| PathBuf::from(cmd));
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(cmd)).find(|p| p.is_file())
}

/// Which apps have a running process, by command name.
pub fn running(apps: &[App]) -> Vec<bool> {
    let names: Vec<String> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path().join("comm")).ok())
        .map(|s| s.trim().to_string())
        .collect();
    apps.iter()
        .enumerate()
        .map(|(_, a)| a.process_name().is_some_and(|p| names.contains(&p)))
        .collect()
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn app_ids_read_as_names() {
        assert_eq!(readable_id("org.gnome.Nautilus").as_deref(), Some("Nautilus"));
        assert_eq!(readable_id("foot").as_deref(), Some("Foot"));
        assert_eq!(readable_id("kindling-gallery").as_deref(), Some("Kindling gallery"));
        assert_eq!(readable_id(""), None);
        assert_eq!(app_name("", "Some window"), "Some window");
    }

    #[test]
    fn desktop_files_hide_and_search() {
        let firefox = parse_desktop(
            "[Desktop Entry]\nName=Firefox\nExec=firefox %u\nActions=new-window;new-private-window;gone;\n\n\
             [Desktop Action new-private-window]\nName=New Private Window\nExec=firefox --private-window %u\n\n\
             [Desktop Action new-window]\nName=New Window\nExec=firefox --new-window %u\n\n\
             [Desktop Action unlisted]\nName=Unlisted\nExec=firefox -x\n",
        )
        .unwrap();
        assert_eq!(firefox.exec, ["firefox"]);
        let names: Vec<&str> = firefox.actions.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["New Window", "New Private Window"]);
        assert_eq!(firefox.actions[1].exec, ["firefox", "--private-window"]);
        assert!(firefox.actions[0].is_new_window() && !firefox.actions[1].is_new_window());
        let shown = parse_desktop("[Desktop Entry]\nType=Application\nName=Files\nExec=files %U\nKeywords=folder;explorer;\n").unwrap();
        assert!(shown.shown_on(&["Brasa"]));
        assert_eq!(shown.exec, ["files"]);
        assert!(shown.about.contains("folder explorer"));
        for hidden in ["NoDisplay=true", "Hidden=true", "OnlyShowIn=KDE;", "NotShowIn=Brasa;", "Type=Link"] {
            let d = parse_desktop(&format!("[Desktop Entry]\nName=X\nExec=x\n{hidden}\n")).unwrap();
            assert!(!d.shown_on(&["Brasa"]), "{hidden}");
        }
        let ours = parse_desktop("[Desktop Entry]\nName=Settings\nExec=s\nOnlyShowIn=Brasa;\n").unwrap();
        assert!(ours.shown_on(&["Brasa"]));
        let listed = Listed { name: "Files".into(), app: app_for_window("x"), search: "files folder explorer".into() };
        assert!(listed.matches("Fold"));
        assert!(listed.matches("files explorer"));
        assert!(!listed.matches("music"));
        assert_eq!(listed.rank("fi"), 0);
        assert_eq!(listed.rank("les"), 1);
        assert_eq!(listed.rank("folder"), 2);
    }

    #[test]
    fn finds_programs() {
        assert!(program("sh").is_some() || program("/bin/sh").is_some());
        assert!(program("no-such-program-brasa").is_none());
        assert!(start::<&str>("no-such-program-brasa", &[]).is_err());
    }
}
