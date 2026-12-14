//! The look chosen in Settings: dark or light and the accent colour, from the
//! `[appearance]` section of Brasa's settings file (`brasa-config`). Anything
//! not set there falls back to the session's default (`KINDLING_MODE`, ember).
//!
//! A program reads it once at start with [`Follow::new`], which also switches
//! [`crate::tokens::set_accent`], and calls [`Follow::changed`] now and then
//! (once a second is plenty; it only checks the file's modification time) to
//! switch while it runs.

use crate::tokens::{set_accent, AccentColor, Mode};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Appearance {
    pub mode: Mode,
    pub accent: AccentColor,
}

/// The session's default mode: `KINDLING_MODE` (dark unless "light").
pub fn session_mode() -> Mode {
    std::env::var("KINDLING_MODE").ok().as_deref().and_then(Mode::from_name).unwrap_or_default()
}

/// The look a settings section asks for, with the session's defaults filled in.
pub fn resolve(a: &brasa_config::Appearance) -> Appearance {
    Appearance {
        mode: a.mode.as_deref().and_then(Mode::from_name).unwrap_or_else(session_mode),
        accent: a.accent.as_deref().and_then(AccentColor::from_name).unwrap_or_default(),
    }
}

/// The look as the settings file says now (defaults if it can't be read).
pub fn load() -> Appearance {
    resolve(&brasa_config::load_from(&brasa_config::path()).0.appearance)
}

/// Follows the settings file.
pub struct Follow {
    watch: brasa_config::Watch,
    current: Appearance,
}

impl std::fmt::Debug for Follow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.current.fmt(f)
    }
}

impl Default for Follow {
    fn default() -> Self {
        Follow::new()
    }
}

impl Follow {
    /// Read the look now and draw in its accent colour.
    pub fn new() -> Follow {
        let path = brasa_config::path();
        let watch = brasa_config::Watch::new(path.clone());
        let (settings, _) = brasa_config::load_from(&path);
        let current = resolve(&settings.appearance);
        set_accent(current.accent);
        Follow { watch, current }
    }

    pub fn current(&self) -> Appearance {
        self.current
    }

    /// The new look, if the file changed it (the accent colour has already
    /// been switched). A file that can't be read changes nothing.
    pub fn changed(&mut self) -> Option<Appearance> {
        if !self.watch.changed() {
            return None;
        }
        let (settings, problem) = brasa_config::load_from(self.watch.path());
        if problem.is_some() {
            return None;
        }
        let next = resolve(&settings.appearance);
        if next == self.current {
            return None;
        }
        set_accent(next.accent);
        self.current = next;
        Some(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_takes_the_defaults() {
        let a = resolve(&brasa_config::Appearance { mode: Some("light".into()), accent: Some("blue".into()), wallpaper: None });
        assert_eq!(a, Appearance { mode: Mode::Light, accent: AccentColor::Blue });
        let b = resolve(&brasa_config::Appearance { mode: Some("nonsense".into()), accent: Some("nope".into()), wallpaper: None });
        assert_eq!(b.accent, AccentColor::Ember);
        assert_eq!(b.mode, session_mode());
    }
}
