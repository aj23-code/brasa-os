//! Which session the login screen starts: the desktop, or on Blaze also game
//! mode. The list comes from `BRASA_SESSIONS` (`Name=command;Name=command`,
//! set by the system configuration); without it there is only the desktop
//! (`BRASA_SESSION_CMD`, default `brasa-session`).
//!
//! Each person's last session is remembered in `/var/lib/brasa-sessions/<name>`
//! (just the session's name). Sessions write it too, to switch: game mode's
//! "Switch to desktop" writes `Desktop` and ends the session, and the Game mode
//! app writes `Game mode` and logs out, so the login screen comes back with
//! that session picked.

use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub name: String,
    pub command: Vec<String>,
}

/// The sessions to choose from, the desktop first.
pub fn available() -> Vec<Session> {
    let listed = std::env::var("BRASA_SESSIONS").map(|s| parse(&s)).unwrap_or_default();
    if !listed.is_empty() {
        return listed;
    }
    let cmd = std::env::var("BRASA_SESSION_CMD").unwrap_or_else(|_| "brasa-session".into());
    vec![Session { name: "Desktop".into(), command: cmd.split_whitespace().map(str::to_string).collect() }]
}

fn parse(list: &str) -> Vec<Session> {
    list.split(';')
        .filter_map(|entry| {
            let (name, cmd) = entry.split_once('=')?;
            let command: Vec<String> = cmd.split_whitespace().map(str::to_string).collect();
            (!name.trim().is_empty() && !command.is_empty()).then(|| Session { name: name.trim().into(), command })
        })
        .collect()
}

fn state_dir() -> PathBuf {
    std::env::var_os("BRASA_SESSION_STATE").map(PathBuf::from).unwrap_or_else(|| "/var/lib/brasa-sessions".into())
}

/// A user name safe to use as a file name.
fn file_for(user: &str) -> Option<PathBuf> {
    let ok = !user.is_empty() && !user.starts_with('.') && user.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    ok.then(|| state_dir().join(user))
}

/// Where `user`'s last session is in `sessions` (the first when unknown).
pub fn last(user: &str, sessions: &[Session]) -> usize {
    let name = file_for(user).and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    sessions.iter().position(|s| s.name == name.trim()).unwrap_or(0)
}

/// Remember `session` for `user`. Written beside and renamed over, because
/// the file may belong to the person (their session wrote it last).
pub fn remember(user: &str, session: &str) {
    let Some(file) = file_for(user) else { return };
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&tmp, session).and_then(|_| std::fs::rename(&tmp, &file)).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_list() {
        let s = parse("Desktop=brasa-session;Game mode=brasa-game-mode --x;=nothing;Empty=");
        assert_eq!(s.len(), 2);
        assert_eq!(s[1].name, "Game mode");
        assert_eq!(s[1].command, vec!["brasa-game-mode", "--x"]);
    }

    #[test]
    fn only_plain_user_names() {
        assert!(file_for("alec").is_some());
        assert!(file_for("../etc").is_none());
        assert!(file_for("a/b").is_none());
        assert!(file_for("").is_none());
    }
}
