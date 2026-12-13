//! brasa-lockd: starts Brasa's lock screen (`brasa-lock`, or `BRASA_LOCKER`)
//! when the session should lock: when logind says so (`loginctl lock-session`,
//! the bar's Lock screen item, Super+L) and before the computer sleeps, which
//! waits until the lock screen is up. Started with the Brasa session.

use std::process::{Child, Command};
use std::time::Duration;

use futures::StreamExt;
use zbus::{zvariant::OwnedFd, Connection, MatchRule, MessageStream};

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const SESSION: &str = "org.freedesktop.login1.Session";

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("brasa-lockd: {e}");
        std::process::exit(1);
    }
}

async fn run() -> zbus::Result<()> {
    let conn = Connection::system().await?;
    let session = brasa_services::system::own_session(&conn).await?;
    let lock_rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(LOGIND)?.path(session.as_str())?.interface(SESSION)?.member("Lock")?.build();
    let sleep_rule = MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(LOGIND)?.interface(MANAGER)?.member("PrepareForSleep")?.build();
    let locks = MessageStream::for_match_rule(lock_rule, &conn, Some(8)).await?;
    let sleeps = MessageStream::for_match_rule(sleep_rule, &conn, Some(8)).await?;
    let mut events = futures::stream::select(locks.map(|m| (true, m)), sleeps.map(|m| (false, m)));

    let mut locker: Option<Child> = None;
    let mut inhibitor = inhibit(&conn).await;
    while let Some((is_lock, msg)) = events.next().await {
        let Ok(msg) = msg else { continue };
        if is_lock {
            start(&mut locker);
            continue;
        }
        let going_to_sleep: bool = msg.body().deserialize().unwrap_or(false);
        if going_to_sleep {
            start(&mut locker);
            // Give the lock screen a moment to cover the screens, then let
            // the computer sleep.
            tokio::time::sleep(Duration::from_millis(1500)).await;
            inhibitor = None;
        } else if inhibitor.is_none() {
            inhibitor = inhibit(&conn).await;
        }
    }
    drop(inhibitor);
    Ok(())
}

/// A "delay" sleep inhibitor: logind waits (up to its InhibitDelayMaxSec)
/// until it is dropped.
async fn inhibit(conn: &Connection) -> Option<OwnedFd> {
    let reply = conn
        .call_method(Some(LOGIND), LOGIND_PATH, Some(MANAGER), "Inhibit", &("sleep", "Brasa", "Lock the screen before sleeping", "delay"))
        .await
        .map_err(|e| eprintln!("brasa-lockd: no sleep inhibitor: {e}"))
        .ok()?;
    reply.body().deserialize().ok()
}

/// Start the lock screen unless one is already running.
fn start(locker: &mut Option<Child>) {
    if let Some(child) = locker {
        if matches!(child.try_wait(), Ok(None)) {
            return;
        }
    }
    let cmd = std::env::var("BRASA_LOCKER").unwrap_or_else(|_| "brasa-lock".into());
    let mut parts = cmd.split_whitespace();
    let Some(program) = parts.next() else { return };
    match Command::new(program).args(parts).spawn() {
        Ok(child) => *locker = Some(child),
        Err(e) => eprintln!("brasa-lockd: could not start {program}: {e}"),
    }
}
