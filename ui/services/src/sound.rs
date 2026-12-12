//! Sound through PipeWire, using WirePlumber's `wpctl`: the default output's
//! volume and mute, and the outputs to choose from. Polled (wpctl has no
//! change feed) every couple of seconds, and right after each change made here.

use std::{sync::OnceLock, time::Duration};

use futures::channel::mpsc;
use tokio::{process::Command, sync::Notify};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// PipeWire answers and there is an output.
    pub available: bool,
    /// Volume of the default output, 0.0-1.0 (can go above 1.0 if boosted elsewhere).
    pub volume: f32,
    pub muted: bool,
    pub outputs: Vec<Output>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Output {
    pub id: u32,
    pub name: String,
    /// The default output (where sound goes).
    pub default: bool,
}

fn kick() -> &'static Notify {
    static KICK: OnceLock<Notify> = OnceLock::new();
    KICK.get_or_init(Notify::new)
}

async fn wpctl(args: &[&str]) -> Option<String> {
    let out = Command::new("wpctl").args(args).output().await.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The outputs ("Sinks") under "Audio" in `wpctl status`.
pub(crate) fn parse_sinks(status: &str) -> Vec<Output> {
    let mut in_audio = false;
    let mut in_sinks = false;
    let mut out = Vec::new();
    for line in status.lines() {
        let trimmed = line.trim();
        if trimmed == "Audio" {
            in_audio = true;
            continue;
        }
        if trimmed == "Video" || trimmed == "Settings" {
            in_audio = false;
        }
        if !in_audio {
            continue;
        }
        if line.contains("├─") || line.contains("└─") {
            in_sinks = line.contains("Sinks:");
            continue;
        }
        if !in_sinks {
            continue;
        }
        let entry = trimmed.trim_start_matches('│').trim();
        let (default, entry) = match entry.strip_prefix('*') {
            Some(rest) => (true, rest.trim()),
            None => (false, entry),
        };
        let Some((id, rest)) = entry.split_once('.') else { continue };
        let Ok(id) = id.trim().parse::<u32>() else { continue };
        let name = rest.split(" [vol:").next().unwrap_or(rest).trim().to_string();
        if !name.is_empty() {
            out.push(Output { id, name, default });
        }
    }
    out
}

/// "Volume: 0.40" or "Volume: 0.40 [MUTED]".
pub(crate) fn parse_volume(text: &str) -> Option<(f32, bool)> {
    let rest = text.trim().strip_prefix("Volume:")?.trim();
    let number = rest.split_whitespace().next()?.parse().ok()?;
    Some((number, rest.contains("[MUTED]")))
}

pub async fn snapshot() -> State {
    let outputs = wpctl(&["status"]).await.map(|s| parse_sinks(&s)).unwrap_or_default();
    let volume = wpctl(&["get-volume", SINK]).await.and_then(|s| parse_volume(&s));
    match volume {
        Some((volume, muted)) if !outputs.is_empty() => State { available: true, volume, muted, outputs },
        _ => State { outputs, ..State::default() },
    }
}

pub(crate) async fn watch(mut tx: mpsc::Sender<crate::Update>) {
    let mut last = None;
    loop {
        if !crate::util::send_if_changed(&mut tx, &mut last, snapshot().await, crate::Update::Sound).await {
            return;
        }
        tokio::select! {
            _ = kick().notified() => {}
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
    }
}

async fn run(args: &[&str]) {
    if wpctl(args).await.is_none() {
        tracing::warn!(?args, "wpctl failed");
    }
    kick().notify_one();
}

pub async fn set_volume(volume: f32) {
    let v = format!("{:.2}", volume.clamp(0.0, 1.0));
    run(&["set-volume", SINK, &v]).await;
    // Moving the slider unmutes, as people expect.
    run(&["set-mute", SINK, "0"]).await;
}

pub async fn set_muted(muted: bool) {
    run(&["set-mute", SINK, if muted { "1" } else { "0" }]).await;
}

pub async fn set_default(id: u32) {
    run(&["set-default", &id.to_string()]).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATUS: &str = "PipeWire 'pipewire-0' [1.2.7, user@host, cookie:1]
 └─ Clients:
        33. WirePlumber                         [1.2.7, user@host, pid:1]

Audio
 ├─ Devices:
 │      49. Built-in Audio                      [alsa]
 │
 ├─ Sinks:
 │  *   50. Built-in Audio Analog Stereo        [vol: 0.60]
 │      62. LG Monitor (HDMI)                   [vol: 1.00 MUTED]
 │
 ├─ Sources:
 │  *   51. Built-in Audio Analog Stereo        [vol: 1.00]
 │
 ├─ Filters:
 │
 └─ Streams:

Video
 ├─ Devices:
 ├─ Sinks:
 │      70. Not audio                           [vol: 1.00]
";

    #[test]
    fn reads_outputs_and_the_default() {
        let sinks = parse_sinks(STATUS);
        assert_eq!(
            sinks,
            vec![
                Output { id: 50, name: "Built-in Audio Analog Stereo".into(), default: true },
                Output { id: 62, name: "LG Monitor (HDMI)".into(), default: false },
            ]
        );
    }

    #[test]
    fn reads_volume_and_mute() {
        assert_eq!(parse_volume("Volume: 0.40\n"), Some((0.40, false)));
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]"), Some((1.0, true)));
        assert_eq!(parse_volume("nonsense"), None);
    }
}
