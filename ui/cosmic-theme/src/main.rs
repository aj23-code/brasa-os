//! brasa-cosmic-theme: COSMIC's theme in colours given on the command line.
//!
//! ```text
//! brasa-cosmic-theme theme dark bg=#16120f primary=#1d1814 secondary=#251f1a \
//!     neutral=#b9a999 text=#f3ebe3 accent=#e8590c success=#5cc98e \
//!     warning=#f2c230 destructive=#c42b30 radii=6,10,16,22
//! brasa-cosmic-theme use dark
//! ```
//!
//! `theme` builds COSMIC's dark or light theme with COSMIC's own builder
//! (which works out every shade: hover, pressed, dividers, text on each) and
//! saves it as the theme named "Brasa" in `~/.config/cosmic`, where COSMIC
//! apps read it and follow changes while open. A theme by another name
//! (chosen in COSMIC's own settings) is left alone. `use` picks dark or
//! light. brasa-portal runs both whenever the look changes.

use std::collections::HashMap;

use cosmic_config::{ConfigGet, CosmicConfigEntry};
use cosmic_theme::palette::{Srgb, Srgba};
use cosmic_theme::{CornerRadii, Theme, ThemeBuilder, ThemeMode};

const NAME: &str = "Brasa";
const KEYS: [&str; 10] = ["bg", "primary", "secondary", "neutral", "text", "accent", "success", "warning", "destructive", "radii"];

/// `#rrggbb` as sRGB 0-1.
fn hex(text: &str) -> Result<[f32; 3], String> {
    let h = text.strip_prefix('#').unwrap_or(text);
    let n = u32::from_str_radix(h, 16).ok().filter(|_| h.len() == 6).ok_or_else(|| format!("not a colour: {text}"))?;
    Ok([(n >> 16) as f32 / 255.0, ((n >> 8) & 0xff) as f32 / 255.0, (n & 0xff) as f32 / 255.0])
}

/// The theme from `key=value` arguments.
fn build(dark: bool, args: &[String]) -> Result<Theme, String> {
    let values: HashMap<&str, &str> = args.iter().filter_map(|a| a.split_once('=')).collect();
    for key in KEYS {
        if !values.contains_key(key) {
            return Err(format!("missing {key}=..."));
        }
    }
    let colour = |key: &str| hex(values[key]);
    let rgb = |key: &str| colour(key).map(|[r, g, b]| Srgb::new(r, g, b));
    let rgba = |key: &str| colour(key).map(|[r, g, b]| Srgba::new(r, g, b, 1.0));
    let radii: Vec<f32> = values["radii"].split(',').map(|r| r.trim().parse::<f32>().map_err(|_| format!("not a radius: {r}"))).collect::<Result<_, _>>()?;
    let [xs, s, m, l] = radii[..] else { return Err("radii needs four sizes".into()) };
    let base = if dark { ThemeBuilder::dark() } else { ThemeBuilder::light() };
    let mut builder = base.bg_color(rgba("bg")?).primary_container_bg(rgba("primary")?);
    builder.secondary_container_bg = Some(rgba("secondary")?);
    let mut theme = builder
        .neutral_tint(rgb("neutral")?)
        .text_tint(rgb("text")?)
        .accent(rgb("accent")?)
        .success(rgb("success")?)
        .warning(rgb("warning")?)
        .destructive(rgb("destructive")?)
        .corner_radii(CornerRadii { radius_0: [0.0; 4], radius_xs: [xs; 4], radius_s: [s; 4], radius_m: [m; 4], radius_l: [l; 4], radius_xl: [160.0; 4] })
        .build();
    theme.name = NAME.into();
    Ok(theme)
}

fn mode(word: Option<&String>) -> Result<bool, String> {
    match word.map(String::as_str) {
        Some("dark") => Ok(true),
        Some("light") => Ok(false),
        _ => Err("say dark or light".into()),
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let e = |e: cosmic_config::Error| format!("{e:?}");
    match args.first().map(String::as_str) {
        Some("theme") => {
            let dark = mode(args.get(1))?;
            let config = if dark { Theme::dark_config() } else { Theme::light_config() }.map_err(e)?;
            if config.get::<String>("name").is_ok_and(|name| name != NAME) {
                return Ok(());
            }
            build(dark, &args[2..])?.write_entry(&config).map_err(e)
        }
        Some("use") => {
            let is_dark = mode(args.get(1))?;
            ThemeMode { is_dark, auto_switch: false }.write_entry(&ThemeMode::config().map_err(e)?).map_err(e)
        }
        _ => Err("usage: brasa-cosmic-theme theme dark|light bg=#.. primary=#.. secondary=#.. neutral=#.. text=#.. accent=#.. success=#.. warning=#.. destructive=#.. radii=xs,s,m,l | use dark|light".into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("brasa-cosmic-theme: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args() -> Vec<String> {
        "bg=#16120f primary=#1d1814 secondary=#251f1a neutral=#b9a999 text=#f3ebe3 accent=#e8590c success=#5cc98e warning=#f2c230 destructive=#c42b30 radii=6,10,16,22"
            .split(' ')
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn keeps_the_colours_given() {
        let theme = build(true, &args()).unwrap();
        let bg = theme.bg_color();
        assert!((bg.red - 0x16 as f32 / 255.0).abs() < 0.005 && (bg.blue - 0x0f as f32 / 255.0).abs() < 0.005);
        let card = theme.primary_container_color();
        assert!((card.green - 0x18 as f32 / 255.0).abs() < 0.005);
        assert_eq!(theme.name, "Brasa");
        assert!(theme.is_dark);
        assert_eq!(theme.corner_radii.radius_s, [10.0; 4]);
    }

    #[test]
    fn refuses_bad_input() {
        assert!(build(true, &args()[1..]).is_err());
        assert!(hex("#12345").is_err());
        assert_eq!(hex("#ff0000").unwrap(), [1.0, 0.0, 0.0]);
    }
}
