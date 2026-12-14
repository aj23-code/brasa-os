//! Brasa's settings file (see the `brasa-config` crate): read at start, and
//! again whenever it changes (checked twice a second). Changed display
//! arrangements are applied to the connected screens straight away; idle
//! times are read where they are used.

use brasa_config::{Settings, Watch};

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
    state.settings = settings;
    if displays_changed {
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
