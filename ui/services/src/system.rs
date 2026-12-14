//! The Brasa menu's power items through systemd-logind (sleep, restart, shut
//! down, log out) and what "About Brasa" shows (from os-release and /proc).

use std::collections::HashMap;

use zbus::zvariant::OwnedObjectPath;

use crate::util;

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Sleep,
    Restart,
    ShutDown,
    LogOut,
}

/// Which power items this machine allows (logind says yes, or yes after
/// asking for a password).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Allowed {
    pub sleep: bool,
    pub restart: bool,
    pub shut_down: bool,
}

pub async fn allowed() -> Allowed {
    let Some(conn) = util::system().await else { return Allowed::default() };
    let can = |method: &'static str| {
        let conn = conn.clone();
        async move {
            let Ok(reply) = conn.call_method(Some(LOGIND), LOGIND_PATH, Some(MANAGER), method, &()).await else { return false };
            matches!(reply.body().deserialize::<String>().as_deref(), Ok("yes" | "challenge"))
        }
    };
    Allowed { sleep: can("CanSuspend").await, restart: can("CanReboot").await, shut_down: can("CanPowerOff").await }
}

/// Sleep, restart, shut down, or end this login session. Apps get no chance
/// to object; the bar asks first for all but sleep.
pub async fn power(what: Power) -> zbus::Result<()> {
    let result = power_inner(what).await;
    if let Err(e) = &result {
        // stderr: the journal keeps it for the bar, which has no log set up.
        eprintln!("brasa: {what:?} failed: {e}");
    }
    result
}

async fn power_inner(what: Power) -> zbus::Result<()> {
    let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
    let method = match what {
        Power::Sleep => "Suspend",
        Power::Restart => "Reboot",
        Power::ShutDown => "PowerOff",
        Power::LogOut => {
            let session = own_session(&conn).await?;
            conn.call_method(Some(LOGIND), session.as_str(), Some(SESSION), "Terminate", &()).await?;
            return Ok(());
        }
    };
    // `true`: logind may ask for a password (polkit) if it needs one.
    conn.call_method(Some(LOGIND), LOGIND_PATH, Some(MANAGER), method, &(true,)).await?;
    Ok(())
}

/// Lock this session: logind tells the session's lock screen to start
/// (Brasa's brasa-lockd listens).
pub async fn lock() -> zbus::Result<()> {
    let result = async {
        let conn = util::system().await.ok_or(zbus::Error::Failure("no system bus".into()))?;
        let session = own_session(&conn).await?;
        conn.call_method(Some(LOGIND), session.as_str(), Some(SESSION), "Lock", &()).await?;
        Ok(())
    }
    .await;
    if let Err(e) = &result {
        eprintln!("brasa: locking failed: {e}");
    }
    result
}

/// This program's login session. Programs the compositor starts are in it and
/// know its id; the bar and the other panels run as systemd user services,
/// outside it and without the id, so for them logind's "auto" names the
/// person's graphical session (their display session).
pub async fn own_session(conn: &zbus::Connection) -> zbus::Result<OwnedObjectPath> {
    let id = std::env::var("XDG_SESSION_ID").ok().filter(|id| !id.is_empty()).unwrap_or_else(|| "auto".into());
    let reply = conn.call_method(Some(LOGIND), LOGIND_PATH, Some(MANAGER), "GetSession", &(id,)).await?;
    reply.body().deserialize()
}

/// What "About Brasa" shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// "Brasa", or "Brasa Blaze" when os-release names the edition.
    pub name: String,
    pub version: String,
    pub computer: String,
    pub processor: String,
    pub memory: String,
}

pub fn about() -> About {
    let os = std::fs::read_to_string("/etc/os-release").map(|s| os_release(&s)).unwrap_or_default();
    let get = |k: &str| os.get(k).cloned().unwrap_or_default();
    let name = match (get("NAME"), get("VARIANT")) {
        (n, v) if n.is_empty() => if v.is_empty() { "Brasa".into() } else { format!("Brasa {v}") },
        (n, v) if v.is_empty() => n,
        (n, v) => format!("{n} {v}"),
    };
    let version = Some(get("VERSION")).filter(|v| !v.is_empty()).unwrap_or_else(|| get("VERSION_ID"));
    let computer = std::fs::read_to_string("/proc/sys/kernel/hostname").map(|s| s.trim().to_string()).unwrap_or_default();
    let processor = std::fs::read_to_string("/proc/cpuinfo").map(|s| processor(&s)).unwrap_or_default();
    let memory = std::fs::read_to_string("/proc/meminfo").map(|s| memory(&s)).unwrap_or_default();
    About { name, version, computer, processor, memory }
}

/// KEY=value lines, quotes removed.
fn os_release(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim().trim_matches('"').trim_matches('\'').to_string()))
        .collect()
}

/// "AMD Ryzen 5 7600X 6-Core Processor · 12 threads".
fn processor(cpuinfo: &str) -> String {
    let model = cpuinfo
        .lines()
        .find_map(|l| l.strip_prefix("model name").and_then(|r| r.split_once(':')).map(|(_, v)| v.trim().to_string()))
        .unwrap_or_default();
    let threads = cpuinfo.lines().filter(|l| l.starts_with("processor")).count();
    match (model.is_empty(), threads) {
        (true, 0) => String::new(),
        (true, n) => format!("{n} threads"),
        (false, 0 | 1) => model,
        (false, n) => format!("{model} · {n} threads"),
    }
}

/// "32 GB": MemTotal rounded up to whole GB (the kernel keeps a little of
/// the installed memory back, so 32 GB reads as about 31).
fn memory(meminfo: &str) -> String {
    let kb: u64 = meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))
        .and_then(|r| r.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    if kb == 0 {
        return String::new();
    }
    let gb = kb as f64 / 1024.0 / 1024.0;
    if gb < 1.0 {
        format!("{} MB", kb / 1024)
    } else {
        format!("{:.0} GB", gb.ceil())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_os_release() {
        let os = os_release("NAME=\"Brasa\"\nVERSION=\"26.05 (Yarara)\"\nID=nixos\n");
        assert_eq!(os["NAME"], "Brasa");
        assert_eq!(os["VERSION"], "26.05 (Yarara)");
    }

    #[test]
    fn reads_processor_and_memory() {
        let cpu = "processor\t: 0\nmodel name\t: AMD Ryzen 5 7600X 6-Core Processor\nprocessor\t: 1\nmodel name\t: AMD Ryzen 5 7600X 6-Core Processor\n";
        assert_eq!(processor(cpu), "AMD Ryzen 5 7600X 6-Core Processor · 2 threads");
        assert_eq!(memory("MemTotal:       32562148 kB\nMemFree: 1 kB\n"), "32 GB");
        assert_eq!(memory("MemTotal:       4026531 kB\n"), "4 GB");
        assert_eq!(memory("MemTotal:  524288 kB\n"), "512 MB");
    }
}
