//! The volume keys (`kindling-panel-test volume up|down|mute|mic-mute`), run
//! by the compositor for the volume keys of any keyboard, headset wheel or
//! knob: change the default output (or input) with WirePlumber's `wpctl`,
//! show the level in the volume meter (the app menu's daemon draws it,
//! `app_menu.rs`), and play a short tick at the new volume so it can be
//! heard how loud it is.
//!
//! Up and down move 5% at a time, up to 100%, and unmute. Ticks closer
//! together than `TICK_GAP` (a wheel turned quickly) play once.

use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";
const STEP: &str = "5%";
const TICK_GAP: Duration = Duration::from_millis(120);

fn wpctl(args: &[&str]) -> Option<String> {
    let out = Command::new("wpctl").args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `wpctl get-volume`'s answer ("Volume: 0.55", "Volume: 0.55 [MUTED]").
pub fn parse_volume(s: &str) -> Option<(f32, bool)> {
    let rest = s.trim().strip_prefix("Volume:")?;
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some((level, rest.contains("[MUTED]")))
}

/// Tell the volume meter: "volume <level> <muted> <speaker|mic>".
pub fn meter_line(level: f32, muted: bool, mic: bool) -> String {
    format!("volume {level:.2} {} {}\n", u8::from(muted), if mic { "mic" } else { "speaker" })
}

fn tick_file() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("brasa/volume-tick")
}

/// The sound theme's volume tick, unless one played just now.
fn tick() {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let last = std::fs::read_to_string(tick_file()).ok().and_then(|s| s.trim().parse::<u128>().ok()).unwrap_or(0);
    if now.as_millis().saturating_sub(last) < TICK_GAP.as_millis() {
        return;
    }
    let _ = std::fs::write(tick_file(), now.as_millis().to_string());
    let dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let file = dirs.split(':').filter(|d| !d.is_empty()).map(|d| std::path::Path::new(d).join("sounds/freedesktop/stereo/audio-volume-change.oga")).find(|p| p.is_file());
    if let Some(file) = file {
        // Left playing after this program ends.
        let _ = Command::new("pw-play").arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    }
}

pub fn run(what: &str) {
    let mic = what == "mic-mute";
    let target = if mic { SOURCE } else { SINK };
    match what {
        "up" => {
            wpctl(&["set-mute", SINK, "0"]);
            wpctl(&["set-volume", "-l", "1.0", SINK, &format!("{STEP}+")]);
        }
        "down" => {
            wpctl(&["set-mute", SINK, "0"]);
            wpctl(&["set-volume", SINK, &format!("{STEP}-")]);
        }
        "mute" | "mic-mute" => {
            wpctl(&["set-mute", target, "toggle"]);
        }
        _ => {
            eprintln!("usage: kindling-panel-test volume up|down|mute|mic-mute");
            return;
        }
    }
    let Some((level, muted)) = wpctl(&["get-volume", target]).and_then(|s| parse_volume(&s)) else { return };
    if let Ok(mut stream) = std::os::unix::net::UnixStream::connect(crate::app_menu::socket_path()) {
        use std::io::Write;
        let _ = stream.write_all(meter_line(level, muted, mic).as_bytes());
    }
    if !mic && !muted {
        tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wpctl_answers_and_meter_lines() {
        assert_eq!(parse_volume("Volume: 0.55\n"), Some((0.55, false)));
        assert_eq!(parse_volume("Volume: 0.40 [MUTED]\n"), Some((0.40, true)));
        assert_eq!(parse_volume("nothing"), None);
        assert_eq!(meter_line(0.5, false, false), "volume 0.50 0 speaker\n");
        assert_eq!(meter_line(1.0, true, true), "volume 1.00 1 mic\n");
    }
}
