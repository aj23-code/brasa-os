//! Shared D-Bus plumbing: one connection per bus, property reads, and a
//! "wait until something changes" helper.

use std::{collections::HashMap, time::Duration};

use futures::{channel::mpsc, SinkExt, StreamExt};
use tokio::sync::OnceCell;
use zbus::{
    zvariant::{OwnedObjectPath, OwnedValue, Value},
    Connection, MatchRule, MessageStream,
};

static SYSTEM: OnceCell<Option<Connection>> = OnceCell::const_new();
static SESSION: OnceCell<Option<Connection>> = OnceCell::const_new();

pub async fn system() -> Option<Connection> {
    SYSTEM
        .get_or_init(|| async {
            Connection::system().await.map_err(|e| tracing::warn!("no system bus: {e}")).ok()
        })
        .await
        .clone()
}

pub async fn session() -> Option<Connection> {
    SESSION
        .get_or_init(|| async {
            Connection::session().await.map_err(|e| tracing::warn!("no session bus: {e}")).ok()
        })
        .await
        .clone()
}

pub type Props = HashMap<String, OwnedValue>;

/// All properties of one interface on one object (empty if it isn't there).
pub async fn props(conn: &Connection, dest: &str, path: &str, iface: &str) -> Props {
    let reply = conn
        .call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "GetAll", &(iface,))
        .await;
    match reply {
        Ok(msg) => msg.body().deserialize::<Props>().unwrap_or_default(),
        Err(_) => Props::new(),
    }
}

pub async fn set_prop<'a>(conn: &Connection, dest: &str, path: &str, iface: &str, name: &str, value: Value<'a>) -> zbus::Result<()> {
    conn.call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "Set", &(iface, name, value)).await?;
    Ok(())
}

pub fn get_bool(p: &Props, k: &str) -> bool {
    p.get(k).and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

pub fn get_u32(p: &Props, k: &str) -> u32 {
    p.get(k).and_then(|v| u32::try_from(v).ok()).unwrap_or(0)
}

pub fn get_u8(p: &Props, k: &str) -> u8 {
    p.get(k).and_then(|v| u8::try_from(v).ok()).unwrap_or(0)
}

pub fn get_i64(p: &Props, k: &str) -> i64 {
    p.get(k).and_then(|v| i64::try_from(v).ok()).unwrap_or(0)
}

pub fn get_f64(p: &Props, k: &str) -> f64 {
    p.get(k).and_then(|v| f64::try_from(v).ok()).unwrap_or(0.0)
}

pub fn get_string(p: &Props, k: &str) -> String {
    p.get(k).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).unwrap_or_default()
}

pub fn get_path(p: &Props, k: &str) -> Option<String> {
    let path = p.get(k).and_then(|v| OwnedObjectPath::try_from(v.try_clone().ok()?).ok())?.to_string();
    (path != "/").then_some(path)
}

pub fn get_paths(p: &Props, k: &str) -> Vec<String> {
    p.get(k)
        .and_then(|v| Vec::<OwnedObjectPath>::try_from(v.try_clone().ok()?).ok())
        .map(|v| v.into_iter().map(|p| p.to_string()).collect())
        .unwrap_or_default()
}

pub fn get_bytes(p: &Props, k: &str) -> Vec<u8> {
    p.get(k).and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok()).unwrap_or_default()
}

/// Signals from one sender (or matching a rule): a stream that yields when
/// any arrive. `None` if the bus refused the match.
pub async fn signals(conn: &Connection, rule: MatchRule<'static>) -> Option<MessageStream> {
    MessageStream::for_match_rule(rule, conn, Some(64)).await.ok()
}

/// Wait for a change: the next signal (then a short settle, so bursts become
/// one refresh) or the fallback timer, whichever comes first.
pub async fn changed(stream: Option<&mut MessageStream>, fallback: Duration) {
    match stream {
        Some(s) => {
            tokio::select! {
                _ = s.next() => {
                    tokio::time::sleep(Duration::from_millis(150)).await;
                    // Drain whatever else arrived meanwhile.
                    while let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(1), s.next()).await {}
                }
                _ = tokio::time::sleep(fallback) => {}
            }
        }
        None => tokio::time::sleep(fallback).await,
    }
}

/// Send a state if it differs from the last one sent. False once the receiver is gone.
pub async fn send_if_changed<T: Clone + PartialEq>(
    tx: &mut mpsc::Sender<crate::Update>,
    last: &mut Option<T>,
    now: T,
    wrap: fn(T) -> crate::Update,
) -> bool {
    if last.as_ref() == Some(&now) {
        return !tx.is_closed();
    }
    *last = Some(now.clone());
    tx.send(wrap(now)).await.is_ok()
}
