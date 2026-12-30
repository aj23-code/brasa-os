//! Writes the GTK and Qt theme files that put other toolkits' apps in
//! Kindling's look (the text comes from `kindling::app_themes`). brasa-portal
//! writes them at the start of the session and again whenever the look
//! changes in Settings.
//!
//! | File | For |
//! |---|---|
//! | `~/.local/share/themes/Brasa-<mode>-<accent>/` | GTK 3 and plain GTK 4 apps: adw-gtk3 with Kindling's colours. The portal names it as the GTK theme; a new name each time the look changes is what makes open GTK 3 apps load it again |
//! | `~/.config/gtk-4.0/gtk.css` | libadwaita apps: Kindling's colours for both modes |
//! | `~/.config/qt5ct/`, `~/.config/qt6ct/` | Qt apps (`QT_QPA_PLATFORMTHEME=qt5ct`): Fusion in Kindling's colours, Inter, Papirus icons |
//! | `~/.config/kdeglobals`, `~/.local/share/color-schemes/Brasa.colors` | KDE apps: the colour scheme "Brasa" |
//! | `~/.local/share/icons/hicolor/scalable/apps/brasa-*.svg` | Brasa's app icons in the accent colour |
//! | GNOME's settings store (dconf, `org/gnome/desktop/interface`) | GTK apps that read it instead of the portal, among them GTK's own portal, which draws Open and Save dialogs: the same theme, mode, icons, pointer and font |
//! | `~/.config/cosmic/com.system76.CosmicTheme.*` | COSMIC apps (Brasa's core apps): their dark and light themes, made by COSMIC's own theme builder from Kindling's colours, and which one is in use |
//!
//! A file someone has edited themselves (it no longer says "Written by
//! brasa-portal", which qt5ct also drops when it saves) is left alone.
//! `kdeglobals` holds KDE's other settings too, so only its colour groups
//! are replaced, and only while its colour scheme is unset or "Brasa"
//! (another scheme chosen in a KDE app is saved in that app's own settings
//! and wins there). KDE apps outside Plasma read the scheme as they start,
//! so open ones show a new look once restarted.

use std::path::{Path, PathBuf};

use kindling::{appearance::Appearance, Mode};
#[cfg(test)]
use kindling::AccentColor;

const MARK: &str = "Written by brasa-portal";

/// The icon theme apps are told to use: Papirus (orange folders, in
/// Ember's colour), its dark or light variant to suit the mode.
pub fn icon_theme(mode: Mode) -> &'static str {
    match mode {
        Mode::Dark => "Papirus-Dark",
        Mode::Light => "Papirus-Light",
    }
}
/// Interface text: Kindling's body text (14 px is 10.5 pt).
pub const FONT: &str = "Inter 10.5";

/// The GTK theme's name for a look.
pub fn gtk_theme(look: Appearance) -> String {
    format!("Brasa-{}-{}", look.mode.name(), look.accent.name())
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(fallback))
}

/// Where adw-gtk3's stylesheet for a mode and toolkit is (`gtk-3.0` or
/// `gtk-4.0`), searching the data directories.
fn adw_gtk3(mode: Mode, toolkit: &str) -> Option<PathBuf> {
    let name = match mode {
        Mode::Dark => "adw-gtk3-dark",
        Mode::Light => "adw-gtk3",
    };
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let found = dirs
        .split(':')
        .filter(|d| !d.is_empty())
        .chain(["/run/current-system/sw/share", "/usr/share"])
        .map(|d| Path::new(d).join("themes").join(name).join(toolkit).join("gtk.css"))
        .find(|p| p.exists());
    found
}

/// Ours to replace: missing, or still carrying the mark.
fn ours(path: &Path) -> bool {
    match std::fs::read_to_string(path) {
        Ok(text) => text.contains(MARK),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Write through a temporary file and a rename, so a reader never sees half a
/// file (and watchers of the folder see the change).
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("brasa-new");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

/// Write everything for this look. Problems are returned as one line each;
/// what could be written is.
pub fn write_all(look: Appearance) -> Vec<String> {
    let mut problems = Vec::new();
    let mut note = |what: &str, r: std::io::Result<()>| {
        if let Err(e) = r {
            problems.push(format!("{what}: {e}"));
        }
    };
    note("GTK 3 theme", gtk3(look));
    let css = xdg("XDG_CONFIG_HOME", ".config").join("gtk-4.0/gtk.css");
    if ours(&css) {
        note("GTK 4 colours", write(&css, &kindling::app_themes::gtk4_css(look.accent)));
    }
    for tool in ["qt5ct", "qt6ct"] {
        note(tool, qt(tool, look));
    }
    note("KDE colours", kde(look));
    note("GNOME settings", gnome(look));
    note("app icons", icons(look));
    if let Err(e) = cosmic(look) {
        problems.push(format!("COSMIC theme: {e}"));
    }
    problems
}

/// The keys in GNOME's settings store that GTK apps read without asking the
/// portal (GTK's portal, which draws Open and Save dialogs, is one): theme,
/// mode, icons, pointer and font. They follow the look while open.
fn gnome_keys(look: Appearance) -> Vec<(&'static str, String)> {
    let cursor = std::env::var("XCURSOR_THEME").ok().filter(|c| !c.is_empty()).unwrap_or_else(|| "Bibata-Modern-Classic".into());
    let quoted = |s: &str| format!("'{}'", s.replace('\'', ""));
    vec![
        ("gtk-theme", quoted(&gtk_theme(look))),
        ("color-scheme", quoted(if look.mode == Mode::Dark { "prefer-dark" } else { "default" })),
        ("icon-theme", quoted(icon_theme(look.mode))),
        ("cursor-theme", quoted(&cursor)),
        ("font-name", quoted(FONT)),
    ]
}

fn gnome(look: Appearance) -> std::io::Result<()> {
    let dconf = std::env::var("BRASA_DCONF").unwrap_or_else(|_| "dconf".into());
    for (key, value) in gnome_keys(look) {
        let status = std::process::Command::new(&dconf).args(["write", &format!("/org/gnome/desktop/interface/{key}"), &value]).status()?;
        if !status.success() {
            return Err(std::io::Error::other(format!("dconf write {key} failed")));
        }
    }
    Ok(())
}

/// COSMIC's dark and light themes in Kindling's colours, and which is in use.
/// COSMIC apps watch these and switch while open. `brasa-cosmic-theme`
/// (`ui/cosmic-theme`, a program of its own because COSMIC's libraries can't
/// share Brasa's lockfile) runs COSMIC's own builder, which works out every
/// shade from these base colours, and leaves a theme chosen in COSMIC's own
/// settings alone.
fn cosmic(look: Appearance) -> Result<(), String> {
    let program = std::env::var("BRASA_COSMIC_THEME").unwrap_or_else(|_| "brasa-cosmic-theme".into());
    let run = |args: Vec<String>| -> Result<(), String> {
        let out = std::process::Command::new(&program).args(&args).output().map_err(|e| format!("{program}: {e}"))?;
        match out.status.success() {
            true => Ok(()),
            false => Err(String::from_utf8_lossy(&out.stderr).trim().to_string()),
        }
    };
    for mode in [Mode::Dark, Mode::Light] {
        run(cosmic_args(mode, look.accent))?;
    }
    run(vec!["use".into(), look.mode.name().into()])
}

/// `brasa-cosmic-theme theme <mode> key=value ...` for a mode and accent.
fn cosmic_args(mode: Mode, accent: kindling::AccentColor) -> Vec<String> {
    let p = mode.palette_in(accent);
    let hex = |c| {
        let [r, g, b, _] = kindling::app_themes::rgba(c).map(|v| (v * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    use kindling::radius;
    vec![
        "theme".into(),
        mode.name().into(),
        // Pages on the base surface, cards on the card surface, things inside
        // cards on the panel surface, as in Brasa's own windows.
        format!("bg={}", hex(p.surface[0])),
        format!("primary={}", hex(p.surface[1])),
        format!("secondary={}", hex(p.surface[2])),
        // Kindling's greys are warm: COSMIC tints its own with this.
        format!("neutral={}", hex(p.text.secondary)),
        format!("text={}", hex(p.text.primary)),
        // The brand tone, as the portal announces it (COSMIC apps also take
        // the portal's accent, so the two agree).
        format!("accent={}", hex(p.accent.brand)),
        format!("success={}", hex(p.status.success)),
        format!("warning={}", hex(p.status.warning)),
        format!("destructive={}", hex(p.status.danger_fill)),
        // Chips, buttons and fields, cards, panels and windows.
        format!("radii={},{},{},{}", radius::SM, radius::MD, radius::LG, radius::XL),
    ]
}

/// Brasa's app icons (`brasa-*` in the system's hicolor theme, drawn in
/// ember) in the chosen accent colour, in the person's own hicolor folder,
/// which icon lookups (the dock's included) check first.
fn icons(look: Appearance) -> std::io::Result<()> {
    let user = xdg("XDG_DATA_HOME", ".local/share");
    let theirs = user.join("icons/hicolor/scalable/apps");
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let system = dirs
        .split(':')
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .chain([PathBuf::from("/run/current-system/sw/share")])
        .filter(|d| *d != user)
        .map(|d| d.join("icons/hicolor/scalable/apps"))
        .find(|d| d.join("brasa-settings.svg").exists());
    let Some(system) = system else { return Ok(()) };
    for entry in std::fs::read_dir(&system)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("brasa-") && name.ends_with(".svg") {
            let svg = std::fs::read_to_string(entry.path())?;
            write(&theirs.join(&name), &kindling::app_themes::recolour_icon(&svg, look.accent))?;
        }
    }
    Ok(())
}

/// The colour scheme's name in KDE.
const KDE_SCHEME: &str = "Brasa";

/// An INI file as its groups: the name (without brackets, "" for lines
/// before the first) and its lines, in order.
fn ini_groups(text: &str) -> Vec<(String, Vec<String>)> {
    let mut groups = vec![(String::new(), Vec::new())];
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            groups.push((name.to_string(), Vec::new()));
        } else if let Some(last) = groups.last_mut() {
            last.1.push(line.to_string());
        }
    }
    groups
}

fn ini_text(groups: &[(String, Vec<String>)]) -> String {
    let mut out = String::new();
    for (name, lines) in groups {
        if !name.is_empty() {
            out += &format!("[{name}]\n");
        }
        for line in lines {
            out += line;
            out += "\n";
        }
    }
    out
}

/// `kdeglobals` with Kindling's colour groups and scheme name, everything
/// else kept; `None` when someone chose another colour scheme.
pub(crate) fn merge_kdeglobals(old: &str, look: Appearance) -> Option<String> {
    let mut groups = ini_groups(old);
    let chosen_elsewhere = groups
        .iter()
        .filter(|(name, _)| name == "General" || name == "UiSettings")
        .flat_map(|(_, lines)| lines.iter())
        .filter_map(|l| l.strip_prefix("ColorScheme=").map(str::trim))
        .any(|s| s != KDE_SCHEME);
    if chosen_elsewhere {
        return None;
    }
    let ours = kindling::app_themes::kde_groups(look.mode, look.accent);
    groups.retain(|(name, _)| !ours.iter().any(|(g, _)| g == name));
    // A blank line between groups, as KDE writes them.
    let block = |keys: &[(&str, String)]| keys.iter().map(|(k, v)| format!("{k}={v}")).chain([String::new()]).collect::<Vec<_>>();
    // [General] is what Plasma reads; outside Plasma, KDE apps use the scheme
    // named in [UiSettings] (their own settings first, then this file) and
    // otherwise pick KDE's Breeze.
    for group in ["General", "UiSettings"] {
        match groups.iter_mut().find(|(name, _)| name == group) {
            Some((_, lines)) => {
                lines.retain(|l| !l.starts_with("ColorScheme="));
                lines.insert(0, format!("ColorScheme={KDE_SCHEME}"));
            }
            None => groups.push((group.into(), vec![format!("ColorScheme={KDE_SCHEME}"), String::new()])),
        }
    }
    for (name, keys) in &ours {
        groups.push((name.clone(), block(keys)));
    }
    Some(ini_text(&groups))
}

/// KDE's colour scheme: in `kdeglobals`, which KDE apps read, and as
/// `Brasa.colors`, so KDE's colour settings list it.
fn kde(look: Appearance) -> std::io::Result<()> {
    let config = xdg("XDG_CONFIG_HOME", ".config").join("kdeglobals");
    let old = match std::fs::read_to_string(&config) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let Some(text) = merge_kdeglobals(&old, look) else { return Ok(()) };
    write(&config, &text)?;
    let mut scheme = vec![(
        "General".to_string(),
        vec![format!("Name={KDE_SCHEME}"), format!("# {MARK}: Kindling's {} look, {}.", look.mode.name(), look.accent.name()), String::new()],
    )];
    for (name, keys) in kindling::app_themes::kde_groups(look.mode, look.accent) {
        scheme.push((name, keys.into_iter().map(|(k, v)| format!("{k}={v}")).chain([String::new()]).collect()));
    }
    write(&xdg("XDG_DATA_HOME", ".local/share").join("color-schemes/Brasa.colors"), &ini_text(&scheme))
}

/// `~/.local/share/themes/Brasa-<mode>-<accent>`, and the other looks' themes
/// removed.
fn gtk3(look: Appearance) -> std::io::Result<()> {
    let themes = xdg("XDG_DATA_HOME", ".local/share").join("themes");
    let name = gtk_theme(look);
    let Some(import) = adw_gtk3(look.mode, "gtk-3.0") else {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "adw-gtk3 isn't installed"));
    };
    let dir = themes.join(&name);
    write(&dir.join("index.theme"), &format!("# {MARK}.\n[Desktop Entry]\nType=X-GNOME-Metatheme\nName={name}\nComment=adw-gtk3 in Kindling's colours\n\n[X-GNOME-Metatheme]\nGtkTheme={name}\n"))?;
    write(&dir.join("gtk-3.0/gtk.css"), &kindling::app_themes::gtk3_css(look.mode, look.accent, &import.to_string_lossy()))?;
    // Plain GTK 4 apps (no libadwaita) take adw-gtk3's GTK 4 style; the
    // colours come from ~/.config/gtk-4.0/gtk.css like libadwaita's.
    if let Some(import4) = adw_gtk3(look.mode, "gtk-4.0") {
        write(&dir.join("gtk-4.0/gtk.css"), &format!("/* {MARK}. */\n@import url(\"file://{}\");\n", import4.to_string_lossy()))?;
    }
    // Earlier looks' themes: apps still running have loaded theirs already.
    for entry in std::fs::read_dir(&themes)?.flatten() {
        let old = entry.file_name().to_string_lossy().into_owned();
        let index = entry.path().join("index.theme");
        if old.starts_with("Brasa-") && old != name && index.exists() && ours(&index) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

/// qt5ct's or qt6ct's settings and colour scheme.
fn qt(tool: &str, look: Appearance) -> std::io::Result<()> {
    let dir = xdg("XDG_CONFIG_HOME", ".config").join(tool);
    let conf = dir.join(format!("{tool}.conf"));
    if !ours(&conf) {
        return Ok(());
    }
    let colors = dir.join("colors/brasa.conf");
    write(&colors, &kindling::app_themes::qt_colors(look.mode, look.accent))?;
    // Qt 5 counts font weights to 99, Qt 6 to 1000.
    let font = |family: &str| match tool {
        "qt5ct" => format!("{family},10.5,-1,5,50,0,0,0,0,0"),
        _ => format!("{family},10.5,-1,5,400,0,0,0,0,0,0,0,0,0,0,1"),
    };
    // The first line names the look, so this file changes with it and
    // qt5ct/qt6ct (which watch their folder) load the new colours into
    // running apps.
    let text = format!(
        "# {MARK}: Brasa's look for Qt apps ({}, {}). Saving in {tool} keeps your own settings instead.\n[Appearance]\ncolor_scheme_path={}\ncustom_palette=true\nicon_theme={}\nstandard_dialogs=xdgdesktopportal\nstyle=Fusion\n\n[Fonts]\ngeneral=\"{}\"\nfixed=\"{}\"\n",
        look.mode.name(),
        look.accent.name(),
        colors.to_string_lossy(),
        icon_theme(look.mode),
        font("Inter"),
        // The system's monospace font (fontconfig's alias), for code.
        font("monospace"),
    );
    write(&conf, &text)
}

/// Every look's theme name.
#[cfg(test)]
fn all_theme_names() -> Vec<String> {
    [Mode::Dark, Mode::Light].into_iter().flat_map(|mode| AccentColor::ALL.map(|accent| gtk_theme(Appearance { mode, accent }))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_keys_follow_the_look() {
        let keys = gnome_keys(Appearance { mode: Mode::Light, accent: AccentColor::Blue });
        let get = |k: &str| keys.iter().find(|(key, _)| *key == k).unwrap().1.clone();
        assert_eq!(get("gtk-theme"), "'Brasa-light-blue'");
        assert_eq!(get("color-scheme"), "'default'");
        assert_eq!(get("icon-theme"), "'Papirus-Light'");
    }

    #[test]
    fn theme_names_are_distinct() {
        let names = all_theme_names();
        assert_eq!(names.len(), 16);
        assert!(names.contains(&"Brasa-dark-ember".to_string()));
        let mut unique = names.clone();
        unique.dedup();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn kdeglobals_keeps_other_settings() {
        let look = Appearance { mode: Mode::Dark, accent: kindling::AccentColor::Ember };
        let old = "[General]\nfont=Inter,10\n\n[Colors:Window]\nBackgroundNormal=1,2,3\n\n[KDE]\nSingleClick=false\n";
        let new = merge_kdeglobals(old, look).unwrap();
        assert!(new.contains("font=Inter,10"));
        assert!(new.contains("[KDE]\nSingleClick=false"));
        assert!(new.contains("ColorScheme=Brasa"));
        assert!(!new.contains("BackgroundNormal=1,2,3"));
        assert_eq!(new.matches("[Colors:Window]").count(), 1);
        // Run again: the same file.
        assert_eq!(merge_kdeglobals(&new, look).unwrap(), new);
        // Another scheme chosen: left alone.
        assert_eq!(merge_kdeglobals("[General]\nColorScheme=BreezeDark\n", look), None);
        assert_eq!(merge_kdeglobals("[UiSettings]\nColorScheme=BreezeDark\n", look), None);
        assert!(new.contains("[UiSettings]\nColorScheme=Brasa"));
        assert!(merge_kdeglobals("", look).unwrap().starts_with("[General]\nColorScheme=Brasa"));
    }

    #[test]
    fn cosmic_gets_kindlings_colours() {
        let args = cosmic_args(Mode::Dark, kindling::AccentColor::Ember);
        assert_eq!(&args[..2], ["theme", "dark"]);
        assert!(args.contains(&"bg=#16120f".to_string()));
        assert!(args.contains(&"accent=#e8590c".to_string()));
        assert!(args.contains(&"radii=6,10,16,22".to_string()));
        assert_eq!(args.len(), 12);
    }

    #[test]
    fn leaves_edited_files_alone() {
        let dir = std::env::temp_dir().join(format!("brasa-app-themes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mine = dir.join("mine.css");
        std::fs::write(&mine, "window { color: red; }").unwrap();
        assert!(!ours(&mine));
        let theirs = dir.join("written.css");
        std::fs::write(&theirs, format!("/* {MARK} */")).unwrap();
        assert!(ours(&theirs));
        assert!(ours(&dir.join("missing.css")));
        write(&theirs, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "new");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
