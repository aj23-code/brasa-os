//! Night light: the screens' colour tables (DRM gamma) shifted toward warm
//! in the evening, by the settings file's `[night_light]` (on, how warm,
//! from and to). Checked twice a second with the other settings; a table is
//! only written when the temperature it should show changes.

use crate::state::Brasa;

/// Called with the other periodic checks.
pub fn check(state: &mut Brasa) {
    let kelvin = state.settings.night_light.kelvin_at(local_minute());
    crate::backend::set_temperature(state, kelvin);
}

/// Minutes since local midnight.
fn local_minute() -> u32 {
    // SAFETY: localtime_r into a stack value; tzset re-reads /etc/localtime,
    // so a time zone changed in Settings counts straight away.
    unsafe {
        extern "C" {
            fn tzset();
        }
        tzset();
        let t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_hour * 60 + tm.tm_min) as u32
    }
}

/// White at `kelvin` as red, green and blue multipliers (0..1), from Tanner
/// Helland's fit of the black-body colours (good from 1000 K to 40000 K).
pub fn white_point(kelvin: u32) -> [f32; 3] {
    let t = kelvin.clamp(1000, 6500) as f32 / 100.0;
    let red = 1.0f32;
    let green = (99.470_8 * t.ln() - 161.119_57) / 255.0;
    let blue = if t <= 19.0 { 0.0 } else { (138.517_73 * (t - 10.0).ln() - 305.044_8) / 255.0 };
    // 6500 K comes out a hair off white: scale so it is exactly white.
    let at_day = [1.0f32, (99.470_8 * 65f32.ln() - 161.119_57) / 255.0, (138.517_73 * 55f32.ln() - 305.044_8) / 255.0];
    [red / at_day[0], (green / at_day[1]).clamp(0.0, 1.0), (blue / at_day[2]).clamp(0.0, 1.0)]
}

/// The three gamma ramps of `size` entries for `kelvin`.
pub fn ramps(kelvin: u32, size: usize) -> [Vec<u16>; 3] {
    let white = white_point(kelvin);
    let ramp = |scale: f32| -> Vec<u16> {
        (0..size).map(|i| {
            let v = if size > 1 { i as f32 / (size - 1) as f32 } else { 1.0 };
            (v * scale * 65535.0).round().clamp(0.0, 65535.0) as u16
        }).collect()
    };
    [ramp(white[0]), ramp(white[1]), ramp(white[2])]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daylight_is_unchanged_and_night_is_warm() {
        let day = white_point(6500);
        assert!(day.iter().all(|c| (c - 1.0).abs() < 1e-4));
        let night = white_point(3400);
        assert_eq!(night[0], 1.0);
        assert!(night[1] < 0.9 && night[2] < night[1]);
        let [r, _, b] = ramps(4000, 256);
        assert_eq!(r[255], 65535);
        assert!(b[255] < 50000);
        assert_eq!(r[0], 0);
    }
}
