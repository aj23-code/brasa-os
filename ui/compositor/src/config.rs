//! Startup settings, from the command line and the environment.
//!
//! brasa-compositor [--kiosk | --desktop] [--nested] [-- COMMAND ARGS...]
//!
//!   --kiosk     every window fills the screen, no title bars or moving (the
//!               installer, Spark, any single-app machine)
//!   --desktop   floating windows with Kindling title bars (default)
//!   --nested    run in a window on an existing desktop, for development
//!               (the default whenever WAYLAND_DISPLAY or DISPLAY is set)
//!   COMMAND     started once the compositor is up; repeat with --spawn CMD
//!
//! Environment:
//!   KINDLING_MODE        dark (default) or light
//!   BRASA_WALLPAPER      a wallpaper folder (KDE package layout, as made by
//!                        pkgs/brasa-wallpapers.nix) or an image file
//!   BRASA_TERMINAL       what Super+Enter starts (default: foot; the Brasa session sets cosmic-term)
//!   XKB_DEFAULT_LAYOUT / XKB_DEFAULT_VARIANT / XKB_DEFAULT_OPTIONS  keyboard layout
//!   XCURSOR_THEME, XCURSOR_SIZE  pointer theme

use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellMode {
    Kiosk,
    Desktop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    /// Real screens and input devices through DRM and libinput (a login session).
    Tty,
    /// A window on another compositor.
    Nested,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub mode: ShellMode,
    pub backend: BackendKind,
    /// Commands started once the socket is up, each as program + arguments.
    pub spawn: Vec<Vec<String>>,
    pub wallpaper: Option<PathBuf>,
    pub terminal: String,
    pub keyboard_layout: String,
    pub keyboard_variant: String,
    pub keyboard_options: Option<String>,
}

impl Config {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Config, String> {
        let nested_default = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
        let mut config = Config {
            mode: ShellMode::Desktop,
            backend: if nested_default { BackendKind::Nested } else { BackendKind::Tty },
            spawn: Vec::new(),
            wallpaper: std::env::var_os("BRASA_WALLPAPER")
                .map(PathBuf::from)
                .or_else(|| Some(PathBuf::from("/run/current-system/sw/share/wallpapers/Brasa"))),
            terminal: std::env::var("BRASA_TERMINAL").unwrap_or_else(|_| "foot".into()),
            keyboard_layout: std::env::var("XKB_DEFAULT_LAYOUT").unwrap_or_default(),
            keyboard_variant: std::env::var("XKB_DEFAULT_VARIANT").unwrap_or_default(),
            keyboard_options: std::env::var("XKB_DEFAULT_OPTIONS").ok(),
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--kiosk" => config.mode = ShellMode::Kiosk,
                "--desktop" => config.mode = ShellMode::Desktop,
                "--nested" => config.backend = BackendKind::Nested,
                "--tty" => config.backend = BackendKind::Tty,
                "--spawn" => {
                    let cmd = args.next().ok_or("--spawn needs a command")?;
                    config.spawn.push(split_command(&cmd));
                }
                "--" => {
                    let rest: Vec<String> = args.by_ref().collect();
                    if !rest.is_empty() {
                        config.spawn.push(rest);
                    }
                }
                "-h" | "--help" => return Err(USAGE.into()),
                other => return Err(format!("unknown argument {other:?}\n{USAGE}")),
            }
        }
        Ok(config)
    }
}

pub const USAGE: &str = "usage: brasa-compositor [--kiosk | --desktop] [--nested | --tty] [--spawn CMD]... [-- COMMAND ARGS...]";

/// Split a command line on spaces, keeping 'single' or "double" quoted parts together.
pub fn split_command(cmd: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut has_part = false;
    for c in cmd.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has_part = true;
            }
            (None, c) if c.is_whitespace() => {
                if has_part || !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                    has_part = false;
                }
            }
            (None, c) => current.push(c),
        }
    }
    if has_part || !current.is_empty() {
        parts.push(current);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Config {
        Config::from_args(args.iter().map(|s| s.to_string())).unwrap()
    }

    #[test]
    fn desktop_is_the_default() {
        assert_eq!(parse(&[]).mode, ShellMode::Desktop);
        assert_eq!(parse(&["--kiosk"]).mode, ShellMode::Kiosk);
    }

    #[test]
    fn commands_after_double_dash_are_kept_whole() {
        let c = parse(&["--kiosk", "--", "brasa-installer", "--practice"]);
        assert_eq!(c.spawn, vec![vec!["brasa-installer".to_string(), "--practice".to_string()]]);
    }

    #[test]
    fn spawn_splits_quotes() {
        assert_eq!(split_command("env A='b c' foot -e \"x y\""), vec!["env", "A=b c", "foot", "-e", "x y"]);
        assert_eq!(split_command("  a   b "), vec!["a", "b"]);
        assert_eq!(split_command("a ''"), vec!["a", ""]);
    }

    #[test]
    fn unknown_arguments_are_refused() {
        assert!(Config::from_args(["--frobnicate".to_string()]).is_err());
    }
}
