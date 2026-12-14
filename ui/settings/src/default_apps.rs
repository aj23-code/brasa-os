//! Default apps: which app opens web links, mail links, folders, text,
//! pictures, music, videos and PDFs (the freedesktop `mimeapps.list` in
//! `~/.config`, which every app and file manager reads), and which terminal
//! Super+Enter opens (`[apps] terminal` in Brasa's settings file).
//!
//! The choices for each are the installed apps whose desktop file says they
//! open that kind of file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use iced::widget::column;
use iced::{Element, Task};
use kindling::components::{self as k};
use kindling::{space, Look};

use crate::ui;

/// One kind of thing to open.
pub struct Role {
    pub label: &'static str,
    /// The types it covers; the first decides the choices.
    pub mime: &'static [&'static str],
}

pub const ROLES: &[Role] = &[
    Role { label: "Web browser", mime: &["x-scheme-handler/http", "x-scheme-handler/https", "text/html"] },
    Role { label: "Mail", mime: &["x-scheme-handler/mailto"] },
    Role { label: "Files", mime: &["inode/directory"] },
    Role { label: "Text editor", mime: &["text/plain"] },
    Role { label: "Pictures", mime: &["image/png", "image/jpeg", "image/gif", "image/webp"] },
    Role { label: "Music", mime: &["audio/mpeg", "audio/flac", "audio/ogg", "audio/x-wav"] },
    Role { label: "Videos", mime: &["video/mp4", "video/x-matroska", "video/webm"] },
    Role { label: "PDF documents", mime: &["application/pdf"] },
];

/// An installed app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /// Its desktop file id, "firefox.desktop".
    pub id: String,
    pub name: String,
    pub exec: String,
    pub mime: Vec<String>,
    pub terminal: bool,
}

impl std::fmt::Display for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

/// The parts of a desktop file that matter here (None: hidden or not an app).
pub fn parse_desktop(id: &str, text: &str) -> Option<App> {
    let mut in_entry = false;
    let mut keys: BTreeMap<&str, &str> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some((k, v)) = line.split_once('=') {
                keys.entry(k.trim()).or_insert(v.trim());
            }
        }
    }
    if keys.get("Type") != Some(&"Application") || keys.get("NoDisplay") == Some(&"true") || keys.get("Hidden") == Some(&"true") {
        return None;
    }
    Some(App {
        id: id.to_string(),
        name: keys.get("Name")?.to_string(),
        exec: keys.get("Exec").map(|e| e.split_whitespace().filter(|w| !w.starts_with('%')).collect::<Vec<_>>().join(" ")).unwrap_or_default(),
        mime: keys.get("MimeType").map(|m| m.split(';').filter(|s| !s.is_empty()).map(str::to_string).collect()).unwrap_or_default(),
        terminal: keys.get("Categories").is_some_and(|c| c.split(';').any(|c| c == "TerminalEmulator")),
    })
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/run/current-system/sw/share".into());
    home.into_iter().chain(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from)).collect()
}

/// Every app installed (the user's copy of a desktop file wins).
pub fn installed() -> Vec<App> {
    let mut apps: Vec<App> = Vec::new();
    for dir in data_dirs() {
        let Ok(entries) = std::fs::read_dir(dir.join("applications")) else { continue };
        for e in entries.flatten() {
            let id = e.file_name().to_string_lossy().to_string();
            if !id.ends_with(".desktop") || apps.iter().any(|a| a.id == id) {
                continue;
            }
            if let Some(app) = std::fs::read_to_string(e.path()).ok().and_then(|t| parse_desktop(&id, &t)) {
                apps.push(app);
            }
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))).unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// The defaults a mimeapps.list sets.
pub fn read_defaults(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut in_defaults = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_defaults = line == "[Default Applications]";
        } else if let (true, Some((k, v))) = (in_defaults, line.split_once('=')) {
            if let Some(first) = v.split(';').find(|s| !s.is_empty()) {
                out.insert(k.trim().to_string(), first.trim().to_string());
            }
        }
    }
    out
}

/// A mimeapps.list with these defaults set, everything else kept.
pub fn write_defaults(text: &str, set: &[(&str, &str)]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_defaults = false;
    let mut found = false;
    let new_lines = || set.iter().map(|(k, v)| format!("{k}={v};")).collect::<Vec<_>>();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            if in_defaults {
                out.extend(new_lines());
            }
            in_defaults = t == "[Default Applications]";
            found |= in_defaults;
            out.push(line.to_string());
            continue;
        }
        if in_defaults && t.split_once('=').is_some_and(|(k, _)| set.iter().any(|(m, _)| *m == k.trim())) {
            continue;
        }
        out.push(line.to_string());
    }
    if in_defaults {
        out.extend(new_lines());
    }
    if !found {
        if out.last().is_some_and(|l| !l.is_empty()) {
            out.push(String::new());
        }
        out.push("[Default Applications]".into());
        out.extend(new_lines());
    }
    out.join("\n") + "\n"
}

/// The current defaults: the user's file first, then the system's.
fn current_defaults() -> BTreeMap<String, String> {
    let mut files = vec![config_home().join("mimeapps.list")];
    files.push(PathBuf::from("/etc/xdg/mimeapps.list"));
    files.extend(data_dirs().into_iter().map(|d| d.join("applications/mimeapps.list")));
    let mut out = BTreeMap::new();
    for f in files.iter().rev() {
        if let Ok(t) = std::fs::read_to_string(f) {
            out.extend(read_defaults(&t));
        }
    }
    out
}

fn save_defaults(path: &Path, set: &[(&str, &str)]) -> std::io::Result<()> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("list.new");
    std::fs::write(&tmp, write_defaults(&old, set))?;
    std::fs::rename(tmp, path)
}

#[derive(Clone, Debug)]
pub enum Message {
    Choose(usize, App),
    Terminal(App),
}

pub struct Page {
    apps: Vec<App>,
    defaults: BTreeMap<String, String>,
    terminal: Option<String>,
    problem: Option<String>,
}

impl Page {
    pub fn load() -> Page {
        let (s, _) = config::load_from(&config::path());
        Page { apps: installed(), defaults: current_defaults(), terminal: s.apps.terminal, problem: None }
    }

    fn candidates(&self, role: &Role) -> Vec<App> {
        self.apps.iter().filter(|a| a.mime.iter().any(|m| m == role.mime[0])).cloned().collect()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Choose(i, app) => {
                let role = &ROLES[i];
                let set: Vec<(&str, &str)> = role.mime.iter().map(|m| (*m, app.id.as_str())).collect();
                match save_defaults(&config_home().join("mimeapps.list"), &set) {
                    Ok(()) => {
                        for m in role.mime {
                            self.defaults.insert(m.to_string(), app.id.clone());
                        }
                        self.problem = None;
                    }
                    Err(e) => self.problem = Some(format!("Not saved: {e}")),
                }
            }
            Message::Terminal(app) => {
                let path = config::path();
                let (mut settings, problem) = config::load_from(&path);
                if let Some(p) = problem {
                    self.problem = Some(format!("Not saved, because the settings file couldn't be read: {p}"));
                    return Task::none();
                }
                settings.apps.terminal = Some(app.exec.clone());
                self.problem = config::save_to(&path, &settings).err().map(|e| format!("Not saved: {e}"));
                self.terminal = Some(app.exec);
            }
        }
        Task::none()
    }

    pub fn view(&self, look: Look) -> Element<'_, Message> {
        let mut rows = column![].spacing(space::SM);
        for (i, role) in ROLES.iter().enumerate() {
            let choices = self.candidates(role);
            let chosen = self.defaults.get(role.mime[0]).and_then(|id| choices.iter().find(|a| &a.id == id)).cloned();
            let control: Element<'_, Message> = if choices.is_empty() {
                ui::note(look, "No app installed for this")
            } else {
                k::dropdown(look, choices, chosen, move |a| Message::Choose(i, a)).placeholder("Choose an app").width(260).into()
            };
            rows = rows.push(ui::setting(look, role.label, control));
        }
        // Not background servers (foot --server): those don't open a window.
        let terminals: Vec<App> = self.apps.iter().filter(|a| a.terminal && !a.exec.contains("--server")).cloned().collect();
        let chosen = self.terminal.as_ref().and_then(|t| terminals.iter().find(|a| &a.exec == t)).cloned();
        rows = rows.push(ui::setting(look, "Terminal (Super+Enter)", k::dropdown(look, terminals, chosen, Message::Terminal).placeholder("The system's").width(260)));
        let mut page = column![ui::title("Default apps"), ui::card(look, rows)].spacing(space::LG);
        if let Some(p) = &self.problem {
            page = page.push(ui::problem(look, p.clone()));
        }
        page.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_desktop_files() {
        let firefox = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox --name firefox %U\nMimeType=text/html;x-scheme-handler/http;\n[Desktop Action new-window]\nName=New Window\n";
        let app = parse_desktop("firefox.desktop", firefox).unwrap();
        assert_eq!(app.name, "Firefox");
        assert_eq!(app.exec, "firefox --name firefox");
        assert_eq!(app.mime, vec!["text/html", "x-scheme-handler/http"]);
        assert!(parse_desktop("x.desktop", "[Desktop Entry]\nType=Application\nName=X\nNoDisplay=true\n").is_none());
        let foot = parse_desktop("foot.desktop", "[Desktop Entry]\nType=Application\nName=Foot\nExec=foot\nCategories=System;TerminalEmulator;\n").unwrap();
        assert!(foot.terminal);
    }

    #[test]
    fn writes_defaults_keeping_the_rest() {
        let old = "[Added Associations]\ntext/plain=a.desktop;\n\n[Default Applications]\ntext/html=old.desktop;\nimage/png=viewer.desktop;\n";
        let new = write_defaults(old, &[("text/html", "firefox.desktop"), ("x-scheme-handler/http", "firefox.desktop")]);
        let d = read_defaults(&new);
        assert_eq!(d["text/html"], "firefox.desktop");
        assert_eq!(d["x-scheme-handler/http"], "firefox.desktop");
        assert_eq!(d["image/png"], "viewer.desktop");
        assert!(new.contains("[Added Associations]\ntext/plain=a.desktop;"));
        let fresh = write_defaults("", &[("inode/directory", "files.desktop")]);
        assert_eq!(read_defaults(&fresh)["inode/directory"], "files.desktop");
    }
}
