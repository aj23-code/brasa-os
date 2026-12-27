//! System and firmware updates, for Settings > Updates.
//!
//! The system: brasa-update.service (modules/desktop/updates.nix) moves the
//! PC to Brasa's newest release and builds it for the next restart, writing
//! its progress to /var/lib/brasa-update/status and the newest release's
//! notes to /var/lib/brasa-update/latest.json. The release this PC runs is
//! the one its flake names (/etc/brasa/flake.nix). Firmware: fwupd,
//! through fwupdmgr (which asks polkit, and so Brasa's admin prompt, when
//! it needs to).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::util;

const STATUS: &str = "/var/lib/brasa-update/status";
const LATEST: &str = "/var/lib/brasa-update/latest.json";
const PC_FLAKE: &str = "/etc/brasa/flake.nix";
/// The PC's flake as it was before the update being built (updates.nix).
const BEFORE: &str = "/var/lib/brasa-update/flake.nix.before";
const UNIT: &str = "brasa-update.service";

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// No update has run on this computer.
    Never,
    Checking,
    Installing,
    /// Up to date as of the last check.
    Current,
    /// A new version is ready: restart to start it.
    Restart,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub state: State,
    /// When it was written.
    pub when: Option<SystemTime>,
}

/// The status file's contents.
pub fn parse(text: &str) -> Status {
    let mut lines = text.lines();
    let word = lines.next().unwrap_or("").trim();
    let when = lines.next().and_then(|l| l.trim().parse::<u64>().ok()).map(|s| UNIX_EPOCH + Duration::from_secs(s));
    let message = lines.next().unwrap_or("").trim().to_string();
    let state = match word {
        "checking" => State::Checking,
        "installing" => State::Installing,
        "current" => State::Current,
        "restart" => State::Restart,
        "failed" => State::Failed(if message.is_empty() { "The update didn't finish.".into() } else { message }),
        _ => State::Never,
    };
    Status { state, when }
}

pub fn status() -> Status {
    std::fs::read_to_string(STATUS).map(|t| parse(&t)).unwrap_or(Status { state: State::Never, when: None })
}

/// The release a PC's flake names: `inputs.brasa.url = "github:OWNER/REPO/TAG";`.
pub fn release_in(flake: &str) -> Option<String> {
    flake.lines().find_map(|line| {
        let rest = line.trim().strip_prefix("inputs.brasa.url")?.trim_start().strip_prefix('=')?.trim();
        let url = rest.strip_prefix("\"github:")?.split('"').next()?;
        let mut parts = url.split('/');
        let (_owner, _repo, tag) = (parts.next()?, parts.next()?, parts.next()?);
        (!tag.is_empty() && parts.next().is_none()).then(|| tag.to_string())
    })
}

/// The Brasa release this computer runs, if it follows releases (it was
/// installed by the Brasa installer).
pub fn release() -> Option<String> {
    std::fs::read_to_string(PC_FLAKE).ok().as_deref().and_then(release_in)
}

/// The release the computer is running now. While an update is being built,
/// or is built and waiting for a restart, the PC's flake already names the
/// new release; the one running is in the copy kept from before.
pub fn running(status: &Status) -> Option<String> {
    let pending = match status.state {
        State::Installing => true,
        State::Restart => !restarted_since(status),
        _ => false,
    };
    if pending {
        if let Some(r) = std::fs::read_to_string(BEFORE).ok().as_deref().and_then(release_in) {
            return Some(r);
        }
    }
    release()
}

/// Whether the computer has started since `status` was written (so a
/// "restart to start it" has been done).
pub fn restarted_since(status: &Status) -> bool {
    let boot = std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("btime ")?.trim().parse::<u64>().ok()))
        .map(|s| UNIX_EPOCH + Duration::from_secs(s));
    matches!((status.when, boot), (Some(w), Some(b)) if w < b)
}

/// Whether this computer can update itself.
pub fn available() -> bool {
    release().is_some()
}

/// The newest release, as the last check found it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Latest {
    pub tag: String,
    pub title: String,
    /// The release notes (Markdown, shown as plain text).
    pub notes: String,
    pub page: String,
}

pub fn parse_latest(text: &str) -> Option<Latest> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let tag = get("tag");
    (!tag.is_empty()).then(|| Latest { tag, title: get("title"), notes: get("notes"), page: get("page") })
}

pub fn latest() -> Option<Latest> {
    std::fs::read_to_string(LATEST).ok().as_deref().and_then(parse_latest)
}

/// Start an update in the background (administrators without a password).
pub async fn start() -> Result<(), String> {
    let conn = util::system().await.ok_or("No system bus")?;
    let proxy = zbus::Proxy::new(&conn, "org.freedesktop.systemd1", "/org/freedesktop/systemd1", "org.freedesktop.systemd1.Manager").await.map_err(|e| e.to_string())?;
    proxy
        .call_with_flags::<_, _, zbus::zvariant::OwnedObjectPath>("StartUnit", zbus::proxy::MethodFlags::AllowInteractiveAuth.into(), &(UNIT, "replace"))
        .await
        .map(|_| ())
        .map_err(|e| format!("Couldn't start the update: {e}"))
}

/// "today at 14:05", "yesterday", "3 days ago" for `when`.
pub fn ago(when: SystemTime) -> String {
    let secs = SystemTime::now().duration_since(when).map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        s if s < 120 => "just now".into(),
        s if s < 3600 => format!("{} minutes ago", s / 60),
        s if s < 7200 => "an hour ago".into(),
        s if s < 86400 => format!("{} hours ago", s / 3600),
        s if s < 2 * 86400 => "yesterday".into(),
        s => format!("{} days ago", s / 86400),
    }
}

/// A device with new firmware.
#[derive(Clone, Debug, PartialEq)]
pub struct Firmware {
    pub device: String,
    pub version: String,
}

/// Fetch the firmware list (LVFS) and see what has new firmware.
pub async fn firmware_check() -> Result<Vec<Firmware>, String> {
    tokio::task::spawn_blocking(|| {
        // The list of firmware, fetched now (fwupd has no timer on Brasa).
        let _ = std::process::Command::new("fwupdmgr").args(["refresh", "--force"]).output();
        let out = std::process::Command::new("fwupdmgr").args(["get-updates", "--json"]).output().map_err(|e| format!("fwupd isn't available: {e}"))?;
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        Ok(firmware_list(&json))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn firmware_list(json: &serde_json::Value) -> Vec<Firmware> {
    let devices = json.get("Devices").and_then(|d| d.as_array()).cloned().unwrap_or_default();
    devices
        .iter()
        .filter_map(|d| {
            let name = d.get("Name")?.as_str()?.to_string();
            let release = d.get("Releases")?.as_array()?.first()?;
            Some(Firmware { device: name, version: release.get("Version").and_then(|v| v.as_str()).unwrap_or("").to_string() })
        })
        .collect()
}

/// Install every firmware update (some finish at the next restart). No
/// questions asked on the way, and no reports sent.
pub async fn firmware_install() -> Result<(), String> {
    tokio::task::spawn_blocking(|| {
        let out = std::process::Command::new("fwupdmgr")
            .args(["update", "--assume-yes", "--no-reboot-check", "--no-unreported-check"])
            .output()
            .map_err(|e| format!("fwupd isn't available: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            let err = String::from_utf8_lossy(&out.stderr);
            Err(format!("Firmware not updated: {}", err.lines().last().unwrap_or("it failed").trim()))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_release() {
        let flake = "{\n  inputs.brasa.url = \"github:aj23-code/brasa-os/2026.12.27\";\n  outputs = x: x;\n}\n";
        assert_eq!(release_in(flake).as_deref(), Some("2026.12.27"));
        assert_eq!(release_in("  inputs.brasa.url = \"path:/etc/brasa/source\";"), None);
        assert_eq!(release_in("no flake here"), None);
        let latest = parse_latest(r#"{"tag":"2026.12.28","title":"Brasa 2026.12.28","notes":"Fixes.","page":"https://example.com/r"}"#).unwrap();
        assert_eq!(latest.tag, "2026.12.28");
        assert_eq!(latest.notes, "Fixes.");
        assert!(parse_latest(r#"{"tag":null}"#).is_none());
    }

    #[test]
    fn reads_the_status_file() {
        assert_eq!(parse("restart\n1700000000\nRestart to start the new version.\n").state, State::Restart);
        assert_eq!(parse("failed\n1700000000\n").state, State::Failed("The update didn't finish.".into()));
        assert_eq!(parse("").state, State::Never);
        assert_eq!(parse("current\n1700000000\n").when, Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)));
    }

    #[test]
    fn lists_firmware() {
        let json = serde_json::json!({"Devices": [{"Name": "SSD", "Releases": [{"Version": "2.0"}]}, {"Name": "No release"}]});
        assert_eq!(firmware_list(&json), vec![Firmware { device: "SSD".into(), version: "2.0".into() }]);
    }
}
