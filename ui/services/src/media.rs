//! What is playing, from MPRIS media players (browsers, music and video apps)
//! on the session bus, with play/pause, next and previous.

use std::time::Duration;

use futures::channel::mpsc;
use zbus::{zvariant::OwnedValue, MatchRule};

use crate::util::{self, get_bool, get_string, Props};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// The player to show: the one playing, else the first one.
    pub player: Option<Player>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// Its bus name, to send commands to.
    pub bus: String,
    /// The app's name (Firefox, Spotify, ...).
    pub app: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub can_next: bool,
    pub can_previous: bool,
}

pub async fn snapshot() -> State {
    let Some(conn) = util::session().await else { return State::default() };
    let Ok(reply) = conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &()).await else {
        return State::default();
    };
    let mut names: Vec<String> = reply.body().deserialize().unwrap_or_default();
    names.retain(|n| n.starts_with(PREFIX));
    names.sort();
    let mut players = Vec::new();
    for bus in names {
        let p = util::props(&conn, &bus, PATH, PLAYER).await;
        if p.is_empty() {
            continue;
        }
        let root = util::props(&conn, &bus, PATH, "org.mpris.MediaPlayer2").await;
        let meta: Props = p.get("Metadata").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
        let artist = meta
            .get("xesam:artist")
            .and_then(|v: &OwnedValue| v.try_clone().ok())
            .and_then(|v| Vec::<String>::try_from(v).ok())
            .map(|a| a.join(", "))
            .unwrap_or_default();
        players.push(Player {
            app: Some(get_string(&root, "Identity")).filter(|s| !s.is_empty()).unwrap_or_else(|| bus.trim_start_matches(PREFIX).to_string()),
            bus,
            title: get_string(&meta, "xesam:title"),
            artist,
            playing: get_string(&p, "PlaybackStatus") == "Playing",
            can_next: get_bool(&p, "CanGoNext"),
            can_previous: get_bool(&p, "CanGoPrevious"),
        });
    }
    let pick = players.iter().position(|p| p.playing).unwrap_or(0);
    State { player: (!players.is_empty()).then(|| players.swap_remove(pick)) }
}

pub(crate) async fn watch(mut tx: mpsc::Sender<crate::Update>) {
    let conn = util::session().await;
    let mut stream = match &conn {
        Some(c) => util::signals(c, MatchRule::builder().msg_type(zbus::message::Type::Signal).path(PATH).unwrap().build().to_owned()).await,
        None => None,
    };
    let mut last = None;
    loop {
        if !util::send_if_changed(&mut tx, &mut last, snapshot().await, crate::Update::Media).await {
            return;
        }
        // Players come and go without signals on this path; the timer catches that.
        util::changed(stream.as_mut(), Duration::from_secs(3)).await;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    PlayPause,
    Next,
    Previous,
}

pub async fn send(bus: String, command: Command) -> zbus::Result<()> {
    let conn = util::session().await.ok_or(zbus::Error::Failure("no session bus".into()))?;
    let method = match command {
        Command::PlayPause => "PlayPause",
        Command::Next => "Next",
        Command::Previous => "Previous",
    };
    conn.call_method(Some(bus.as_str()), PATH, Some(PLAYER), method, &()).await?;
    Ok(())
}
