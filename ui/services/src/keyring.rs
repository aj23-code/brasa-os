//! The keyring (oo7, the Secret Service apps keep saved passwords in), kept
//! in step with the login password.
//!
//! oo7's daemon listens on a socket in the person's runtime folder
//! (`/run/user/UID/oo7-pam.sock`), which its PAM module uses at login. The
//! daemon also takes messages from programs running as the same person, so
//! Settings uses it to give the keyring the new password when someone
//! changes their own, and the keyring prompt uses it to unlock a keyring it
//! has just started over. Each message is a little-endian length and a
//! GVariant `(ysayay)`: operation, user name, old password, new password; the
//! answer is a length and a `(bs)`: success and an error message.
//!
//! The functions block (a few milliseconds, longer while oo7 derives keys):
//! call them off the UI thread.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

const UNLOCK: u8 = 0;
const CHANGE_PASSWORD: u8 = 1;

/// oo7's socket for this person, if its daemon is running.
fn socket() -> Option<PathBuf> {
    let path = PathBuf::from(format!("/run/user/{}/oo7-pam.sock", unsafe { libc::getuid() }));
    path.exists().then_some(path)
}

/// Whether oo7 is running for this person.
pub fn available() -> bool {
    socket().is_some()
}

/// Gives every keyring that opened with `old` the password `new` (oo7 skips
/// keyrings with a different password). Fine when oo7 isn't running: there
/// is nothing to change then.
pub fn change_password(user: &str, old: &str, new: &str) -> Result<(), String> {
    if socket().is_none() {
        return Ok(());
    }
    send(CHANGE_PASSWORD, user, old.as_bytes(), new.as_bytes())
}

/// Unlocks the keyrings that open with `password`; a keyring oo7 has just
/// made takes it as its password.
pub fn unlock(user: &str, password: &str) -> Result<(), String> {
    send(UNLOCK, user, &[], password.as_bytes())
}

fn send(operation: u8, user: &str, old: &[u8], new: &[u8]) -> Result<(), String> {
    let path = socket().ok_or("the keyring isn't running")?;
    let mut stream = UnixStream::connect(&path).map_err(|e| format!("couldn't reach the keyring: {e}"))?;
    // Changing a password derives keys for each keyring: give it time.
    stream.set_read_timeout(Some(Duration::from_secs(30))).ok();
    let body = encode(operation, user, old, new);
    let mut message = (body.len() as u32).to_le_bytes().to_vec();
    message.extend_from_slice(&body);
    stream.write_all(&message).map_err(|e| format!("couldn't reach the keyring: {e}"))?;

    let mut length = [0u8; 4];
    stream.read_exact(&mut length).map_err(|e| format!("no answer from the keyring: {e}"))?;
    let mut answer = vec![0u8; u32::from_le_bytes(length) as usize];
    stream.read_exact(&mut answer).map_err(|e| format!("no answer from the keyring: {e}"))?;
    match decode_answer(&answer) {
        Some((true, _)) => Ok(()),
        Some((false, e)) => Err(e),
        None => Err("the keyring's answer couldn't be read".into()),
    }
}

/// GVariant `(ysayay)`. Every member aligns to one byte; the variable-sized
/// members but the last get their end written after the body, last member
/// first, each in the smallest size that can address the whole.
fn encode(operation: u8, user: &str, old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut body = vec![operation];
    body.extend_from_slice(user.as_bytes());
    body.push(0);
    let user_end = body.len();
    body.extend_from_slice(old);
    let old_end = body.len();
    body.extend_from_slice(new);

    let size = [1usize, 2, 4, 8].into_iter().find(|&n| n == 8 || body.len() + 2 * n <= (1usize << (8 * n)) - 1).unwrap_or(8);
    for end in [old_end, user_end] {
        body.extend_from_slice(&(end as u64).to_le_bytes()[..size]);
    }
    body
}

/// GVariant `(bs)`: a byte for the boolean, then the string with its nul.
fn decode_answer(bytes: &[u8]) -> Option<(bool, String)> {
    let (&ok, rest) = bytes.split_first()?;
    let text = rest.strip_suffix(&[0]).unwrap_or(rest);
    Some((ok == 1, String::from_utf8_lossy(text).into_owned()))
}

/// Where oo7 keeps a person's keyrings: `$XDG_DATA_HOME/keyrings`.
fn keyrings_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .filter(|d| d.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .map(|d| d.join("keyrings"))
}

/// Starts the login keyring over, for someone who no longer knows its
/// password: the old keyring files are moved into a dated folder next to
/// them (never deleted, so they can still be opened with the old password),
/// oo7 restarts and makes a new, empty login keyring, and `password` (their
/// login password, already checked) becomes its password.
pub fn start_over(user: &str, password: &str) -> Result<PathBuf, String> {
    let dir = keyrings_dir().ok_or("no home folder")?;
    let kept = dir.join(format!("old-{}", stamp()));
    std::fs::create_dir_all(&kept).map_err(|e| format!("couldn't make {}: {e}", kept.display()))?;
    // The login keyring, in oo7's format (v1/) and gnome-keyring's.
    let mut moved = Vec::new();
    for name in ["v1/login.keyring", "login.keyring"] {
        let from = dir.join(name);
        if from.exists() {
            let to = kept.join(name.replace('/', "-"));
            if let Err(e) = std::fs::rename(&from, &to) {
                put_back(&moved);
                return Err(format!("couldn't move {}: {e}", from.display()));
            }
            moved.push((from, to));
        }
    }
    let restarted = std::process::Command::new("systemctl").args(["--user", "restart", "oo7-daemon.service"]).status();
    if !restarted.as_ref().is_ok_and(|s| s.success()) {
        // Nothing has changed for oo7 yet: put the old keyring back.
        put_back(&moved);
        let _ = std::fs::remove_dir(&kept);
        return Err(match restarted {
            Ok(_) => "the keyring didn't restart".into(),
            Err(e) => format!("couldn't restart the keyring: {e}"),
        });
    }
    // The restart returns once oo7 has its D-Bus name, after its socket is up;
    // wait for it anyway, in case the unit's readiness changes.
    for _ in 0..50 {
        if socket().is_some() && unlock(user, password).is_ok() {
            return Ok(kept);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    unlock(user, password).map(|_| kept)
}

fn put_back(moved: &[(PathBuf, PathBuf)]) {
    for (from, to) in moved {
        let _ = std::fs::rename(to, from);
    }
}

/// The local date and time as a folder name, e.g. 2026-12-27-1530.
fn stamp() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&now, &mut tm) };
    format!("{:04}-{:02}-{:02}-{:02}{:02}{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_gvariant() {
        // (1, "ada", "old", "new"): y, "ada\0", "old", "new", then the ends of
        // the old password (8) and of the name (5), one byte each.
        assert_eq!(encode(1, "ada", b"old", b"new"), [&[1u8][..], b"ada\0", b"old", b"new", &[8, 5]].concat());
        // An empty old password (unlocking) still gets its end.
        assert_eq!(encode(0, "ada", b"", b"pw"), [&[0u8][..], b"ada\0", b"pw", &[5, 5]].concat());
        // Past 255 bytes the ends take two bytes each.
        let long = vec![b'x'; 300];
        let m = encode(1, "ada", &long, b"n");
        assert_eq!(m.len(), 1 + 4 + 300 + 1 + 4);
        assert_eq!(&m[m.len() - 4..], &[(305u16).to_le_bytes(), (5u16).to_le_bytes()].concat()[..]);
    }

    #[test]
    fn answers_are_read() {
        assert_eq!(decode_answer(b"\x01\0"), Some((true, String::new())));
        assert_eq!(decode_answer(b"\x00no keyring\0"), Some((false, "no keyring".into())));
        assert_eq!(decode_answer(b""), None);
    }
}
