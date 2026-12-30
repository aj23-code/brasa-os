//! Kindling's UI symbols: Phosphor icons (MIT, `icons/phosphor/LICENSE`).
//!
//! Only the icons Brasa uses are vendored, in three weights: regular (default),
//! bold (couch mode, where thin strokes don't read across a room) and fill
//! (active or selected states). They are single-colour SVGs drawn in the colour
//! you pass, so they follow the theme tokens. App icons still come from each app.
//!
//! Source: @phosphor-icons/core 2.1.1 from npm. To add an icon, copy its regular,
//! bold and fill SVGs into `icons/phosphor/<weight>/<name>.svg` and list it below.

use iced::widget::{svg, Svg};
use iced::Color;

use crate::metrics::SizeMode;

/// Icon weight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
    Fill,
}

impl Weight {
    /// The resting weight for a size mode.
    pub fn for_mode(mode: SizeMode) -> Self {
        match mode {
            SizeMode::Couch => Weight::Bold,
            _ => Weight::Regular,
        }
    }
}

/// Icon sizes in desk px (scaled with the size mode like everything else).
pub mod size {
    /// Inline with body text, menu bar status icons.
    pub const SM: f32 = 16.0;
    /// Buttons, list rows, control centre.
    pub const MD: f32 = 20.0;
    /// Dock tiles, empty states.
    pub const LG: f32 = 24.0;
}

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        /// Every icon Kindling ships.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon { $($variant),* }

        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$variant),*];

            /// The SVG source for this icon in a weight.
            pub fn bytes(self, weight: Weight) -> &'static [u8] {
                match (self, weight) {
                    $(
                        (Icon::$variant, Weight::Regular) => include_bytes!(concat!("../icons/phosphor/regular/", $file, ".svg")),
                        (Icon::$variant, Weight::Bold) => include_bytes!(concat!("../icons/phosphor/bold/", $file, ".svg")),
                        (Icon::$variant, Weight::Fill) => include_bytes!(concat!("../icons/phosphor/fill/", $file, ".svg")),
                    )*
                }
            }
        }
    };
}

icons! {
    WifiHigh => "wifi-high",
    WifiMedium => "wifi-medium",
    WifiLow => "wifi-low",
    WifiNone => "wifi-none",
    WifiOff => "wifi-slash",
    BatteryFull => "battery-full",
    BatteryHigh => "battery-high",
    BatteryMedium => "battery-medium",
    BatteryLow => "battery-low",
    BatteryEmpty => "battery-empty",
    BatteryCharging => "battery-charging",
    SpeakerHigh => "speaker-high",
    SpeakerLow => "speaker-low",
    SpeakerNone => "speaker-none",
    SpeakerMuted => "speaker-x",
    Bluetooth => "bluetooth",
    BluetoothConnected => "bluetooth-connected",
    Controller => "game-controller",
    Clock => "clock",
    Camera => "camera",
    Printer => "printer",
    Backspace => "backspace",
    Copy => "copy",
    History => "clock-counter-clockwise",
    Folder => "folder",
    Globe => "globe",
    Terminal => "terminal-window",
    Settings => "gear",
    Search => "magnifying-glass",
    ControlCentre => "sliders-horizontal",
    DoNotDisturb => "moon",
    Notifications => "bell",
    Power => "power",
    Synced => "cloud-check",
    Syncing => "cloud-arrow-up",
    Check => "check",
    ChevronRight => "caret-right",
    ChevronLeft => "caret-left",
    ChevronDown => "caret-down",
    Microphone => "microphone",
    Brightness => "sun",
    Wired => "network",
    WiredOff => "network-slash",
    BluetoothOff => "bluetooth-slash",
    Pictures => "image",
    Close => "x",
    Monitor => "monitor",
    Lock => "lock",
    Palette => "palette",
    Users => "users",
    Keyboard => "keyboard",
    Apps => "squares-four",
    Info => "info",
    ZoomIn => "magnifying-glass-plus",
    ZoomOut => "magnifying-glass-minus",
    RotateLeft => "arrow-counter-clockwise",
    RotateRight => "arrow-clockwise",
    FullScreen => "arrows-out",
    LeaveFullScreen => "arrows-in",
    Open => "folder-open",
    ArrowRight => "arrow-right",
}

/// An icon at `size` desk px, drawn in `color`.
pub fn icon<'a>(icon: Icon, weight: Weight, size: f32, color: Color) -> Svg<'a> {
    svg(svg::Handle::from_memory(icon.bytes(weight)))
        .width(size)
        .height(size)
        .style(move |_theme, _status| svg::Style { color: Some(color) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_a_plain_svg_in_every_weight() {
        for &i in Icon::ALL {
            for w in [Weight::Regular, Weight::Bold, Weight::Fill] {
                let s = std::str::from_utf8(i.bytes(w)).expect("utf-8");
                assert!(s.starts_with("<svg"), "{i:?} {w:?} is not an SVG");
                assert!(s.contains("currentColor"), "{i:?} {w:?} can't be recoloured");
                for bad in ["<script", "href", "foreignObject", "onload"] {
                    assert!(!s.contains(bad), "{i:?} {w:?} contains {bad}");
                }
            }
        }
    }
}
