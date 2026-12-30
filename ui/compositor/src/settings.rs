//! Brasa's settings file (see the `brasa-config` crate): read at start, and
//! again whenever it changes (checked twice a second). Changed display
//! arrangements are applied to the connected screens straight away, and a
//! changed look (dark or light, accent, wallpaper) redraws everything; idle
//! times are read where they are used.

use brasa_config::{Input, Settings, Watch};
use smithay::reexports::input::{AccelProfile, Device, DeviceCapability};

use crate::output_management::HeadChange;
use crate::state::Brasa;

pub fn load() -> (Settings, Watch) {
    let path = brasa_config::path();
    let (settings, problem) = brasa_config::load_from(&path);
    if let Some(problem) = problem {
        tracing::warn!("settings not read, using defaults: {problem}");
    }
    (settings, Watch::new(path))
}

/// Re-read the settings if the file changed.
pub fn check(state: &mut Brasa) {
    if !state.settings_watch.changed() {
        return;
    }
    let (settings, problem) = brasa_config::load_from(state.settings_watch.path());
    if let Some(problem) = problem {
        // Keep what we had rather than snapping back to defaults mid-edit.
        tracing::warn!("settings not read: {problem}");
        return;
    }
    tracing::info!("settings changed");
    let displays_changed = settings.displays != state.settings.displays;
    let appearance_changed = settings.appearance != state.settings.appearance;
    let input_changed = settings.input != state.settings.input;
    state.settings = settings;
    if appearance_changed {
        apply_appearance(state);
    }
    if input_changed {
        apply_input(state);
    }
    if displays_changed {
        // The main display may be another screen now.
        crate::shell::keep_panels_on_main(state);
        let changes = saved_changes(state);
        if !changes.is_empty() {
            if let Err(err) = crate::backend::apply_heads(state, &changes, false) {
                tracing::warn!("saved display settings not applied: {err}");
            }
        }
    }
}

/// The saved arrangement of each connected screen that has one.
fn saved_changes(state: &Brasa) -> Vec<HeadChange> {
    crate::backend::heads(state)
        .into_iter()
        .filter_map(|h| {
            let id = [h.make.as_str(), h.model.as_str(), h.serial.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
            let d = state.settings.display(if id.is_empty() { &h.name } else { &id }, &h.name)?;
            Some(HeadChange {
                name: h.name.clone(),
                enabled: d.enabled,
                mode: d.width.zip(d.height).map(|(w, hh)| (w as i32, hh as i32, d.refresh.map(|r| (r * 1000.0).round() as i32).unwrap_or(0))),
                position: d.x.zip(d.y),
                scale: d.scale,
                rotate: false,
            })
        })
        .collect()
}

/// Switch to the look in the settings: title bars, shadows, background and
/// wallpaper, everywhere.
fn apply_appearance(state: &mut Brasa) {
    let look = kindling::appearance::resolve(&state.settings.appearance);
    kindling::set_accent(look.accent);
    state.theme = crate::theme::Theme::new(look.mode);
    let wallpaper = state.settings.appearance.wallpaper_path().or_else(|| state.config.wallpaper.clone());
    state.wallpaper = crate::render::Wallpaper::new(wallpaper, look.mode == kindling::Mode::Dark);
    let windows: Vec<smithay::desktop::Window> = state.space.elements().chain(state.minimized.iter()).cloned().collect();
    for w in windows {
        crate::shell::WindowData::with(&w, |d| d.title_dirty = true);
    }
    tracing::info!(mode = look.mode.name(), accent = look.accent.name(), "look changed");
    crate::backend::repaint_all(state);
}

/// XKB layout, variant and options: from Settings, else the session's
/// (`XKB_DEFAULT_*`). With more than one layout, Super+Space switches.
pub fn keyboard_layout(input: &Input, config: &crate::config::Config) -> (String, String, Option<String>) {
    match input.xkb() {
        Some((layouts, variants)) => {
            let mut options: Vec<String> = config.keyboard_options.iter().cloned().collect();
            if input.keyboard_layouts.len() > 1 {
                options.push("grp:win_space_toggle".into());
            }
            (layouts, variants, Some(options.join(",")).filter(|o| !o.is_empty()))
        }
        None => (config.keyboard_layout.clone(), config.keyboard_variant.clone(), config.keyboard_options.clone()),
    }
}

/// Set up a mouse or touchpad as Settings says. (Touchpads are the devices
/// that can tap.)
pub fn configure_device(device: &mut Device, input: &Input) {
    if !device.has_capability(DeviceCapability::Pointer) {
        return;
    }
    let touchpad = device.config_tap_finger_count() > 0;
    let (speed, natural) = if touchpad { (input.touchpad_speed, input.touchpad_natural_scroll) } else { (input.mouse_speed, input.mouse_natural_scroll) };
    if touchpad {
        let _ = device.config_tap_set_enabled(input.touchpad_tap);
    } else {
        let _ = device.config_accel_set_profile(if input.mouse_acceleration { AccelProfile::Adaptive } else { AccelProfile::Flat });
    }
    if device.config_accel_is_available() {
        let _ = device.config_accel_set_speed(speed.clamp(-1.0, 1.0));
    }
    if device.config_scroll_has_natural_scroll() {
        let _ = device.config_scroll_set_natural_scroll_enabled(natural);
    }
}

/// The keyboard, mouse and touchpad settings changed: apply them now.
fn apply_input(state: &mut Brasa) {
    let input = state.settings.input.clone();
    for device in crate::backend::input_devices(state) {
        let mut device = device;
        configure_device(&mut device, &input);
    }
    let Some(keyboard) = state.seat.get_keyboard() else { return };
    let (layout, variant, options) = keyboard_layout(&input, &state.config);
    let xkb = smithay::input::keyboard::XkbConfig { layout: &layout, variant: &variant, options, ..Default::default() };
    if let Err(err) = keyboard.set_xkb_config(state, xkb) {
        tracing::warn!(layout, "keyboard layout not applied: {err:?}");
    }
    keyboard.change_repeat_info(input.repeat_rate as i32, input.repeat_delay as i32);
    tracing::info!(layout, "keyboard and pointer settings applied");
}
