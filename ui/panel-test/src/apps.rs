//! Dock apps for the test panel: read from installed .desktop files, with their
//! real icons from the icon theme, and whether each one is running.

use std::path::{Path, PathBuf};

use iced::widget::{container, image, svg};
use iced::{border, Background, Element, Length};
use kindling::icons::Weight;
use kindling::{icon, Icon, Mode};

/// Pinned apps, by desktop-file id. Missing ones are skipped. (Brasa's launcher
/// joins the dock later; for now this is a plain Linux desktop.)
const PINNED: [&str; 4] = [
    "org.kde.dolphin.desktop",
    "org.kde.konsole.desktop",
    "org.kde.discover.desktop",
    "systemsettings.desktop",
];

#[derive(Clone, Debug)]
pub enum AppIcon {
    Svg(PathBuf),
    Raster(PathBuf),
    Missing,
}

#[derive(Clone, Debug)]
pub struct App {
    pub exec: Vec<String>,
    pub icon: AppIcon,
}

impl App {
    pub fn icon<'a, M: 'a>(&self, mode: Mode, size: f32) -> Element<'a, M> {
        match &self.icon {
            AppIcon::Svg(path) => svg(svg::Handle::from_path(path)).width(size).height(size).into(),
            AppIcon::Raster(path) => image(image::Handle::from_path(path)).width(size).height(size).into(),
            AppIcon::Missing => {
                let p = mode.palette();
                let (glyph, fill, fg) = (Icon::Settings, p.control_hover, p.text.primary);
                container(icon(glyph, Weight::Fill, size * 0.55, fg))
                    .width(size)
                    .height(size)
                    .center(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(fill)),
                        border: border::rounded(size * 0.24),
                        ..container::Style::default()
                    })
                    .into()
            }
        }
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

fn read_desktop(id: &str) -> Option<(Vec<String>, String)> {
    let text = data_dirs()
        .iter()
        .find_map(|d| std::fs::read_to_string(d.join("applications").join(id)).ok())?;
    let mut in_entry = false;
    let (mut exec, mut icon) = (None, None);
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some(v) = line.strip_prefix("Exec=") {
            exec.get_or_insert_with(|| {
                v.split_whitespace()
                    .filter(|a| !a.starts_with('%'))
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            });
        } else if let Some(v) = line.strip_prefix("Icon=") {
            icon.get_or_insert_with(|| v.to_string());
        }
    }
    Some((exec?, icon.unwrap_or_default()))
}

fn find_icon(name: &str) -> AppIcon {
    let as_path = Path::new(name);
    if as_path.is_absolute() && as_path.exists() {
        return classify(as_path.to_path_buf());
    }
    const THEMES: [&str; 3] = ["breeze", "breeze-dark", "hicolor"];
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
        AppIcon::Svg(path)
    } else {
        AppIcon::Raster(path)
    }
}

/// The dock's apps: each pinned app that is installed.
pub fn dock_apps() -> Vec<App> {
    let mut apps = Vec::new();
    for id in PINNED {
        if let Some((exec, icon_name)) = read_desktop(id) {
            apps.push(App { exec, icon: find_icon(&icon_name) });
        }
    }
    apps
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
