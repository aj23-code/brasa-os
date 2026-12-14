//! Display settings while running (wlr-output-management-unstable-v1): tools
//! (`wlr-randr`, `kanshi`, and Brasa's Settings) see every connected screen,
//! its modes and how it is set up, and can change the mode, position and
//! scale or turn screens on and off. `test` checks a change without making it.
//!
//! Every time the screens change, each client is sent the whole list again
//! (old heads finished, new ones announced) with a new serial; a change asked
//! for against an older serial is cancelled, as the protocol says.

use std::sync::Mutex;

use smithay::reexports::{
    wayland_protocols_wlr::output_management::v1::server::{
        zwlr_output_configuration_head_v1::{self, ZwlrOutputConfigurationHeadV1},
        zwlr_output_configuration_v1::{self, ZwlrOutputConfigurationV1},
        zwlr_output_head_v1::{self, ZwlrOutputHeadV1},
        zwlr_output_manager_v1::{self, ZwlrOutputManagerV1},
        zwlr_output_mode_v1::{self, ZwlrOutputModeV1},
    },
    wayland_server::{protocol::wl_output::Transform, Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource},
};

use crate::state::Brasa;

/// One connected screen, as the protocol describes it.
#[derive(Clone, Debug, PartialEq)]
pub struct HeadState {
    /// The connector, e.g. "HDMI-A-1".
    pub name: String,
    pub description: String,
    pub make: String,
    pub model: String,
    pub serial: String,
    /// Millimetres.
    pub size_mm: (i32, i32),
    pub modes: Vec<ModeState>,
    pub enabled: bool,
    /// Index into `modes`.
    pub current: Option<usize>,
    pub position: (i32, i32),
    pub scale: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeState {
    pub width: i32,
    pub height: i32,
    /// mHz.
    pub refresh: i32,
    pub preferred: bool,
}

/// What to change on one screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeadChange {
    pub name: String,
    pub enabled: bool,
    /// Width, height and refresh in mHz (0: any).
    pub mode: Option<(i32, i32, i32)>,
    pub position: Option<(i32, i32)>,
    pub scale: Option<f64>,
    /// Asked to rotate or flip, which Brasa can't do yet.
    pub rotate: bool,
}

/// Scales Brasa accepts.
pub const SCALES: std::ops::RangeInclusive<f64> = 0.5..=4.0;

/// The mode among `modes` matching a request: same size, and the refresh
/// within half a hertz (or the fastest when the refresh is 0).
pub fn find_mode(modes: &[ModeState], (w, h, refresh): (i32, i32, i32)) -> Option<usize> {
    let same_size = modes.iter().enumerate().filter(|(_, m)| m.width == w && m.height == h);
    if refresh == 0 {
        same_size.max_by_key(|(_, m)| m.refresh).map(|(i, _)| i)
    } else {
        same_size.filter(|(_, m)| (m.refresh - refresh).abs() <= 500).min_by_key(|(_, m)| (m.refresh - refresh).abs()).map(|(i, _)| i)
    }
}

/// Check a set of changes against the screens: every screen named exists,
/// modes exist, scales are sensible, and at least one screen stays on.
pub fn check(heads: &[HeadState], changes: &[HeadChange]) -> Result<(), String> {
    for c in changes {
        let head = heads.iter().find(|h| h.name == c.name).ok_or_else(|| format!("no screen {}", c.name))?;
        if let Some(mode) = c.mode {
            if find_mode(&head.modes, mode).is_none() {
                return Err(format!("{} has no mode {}x{}@{}", c.name, mode.0, mode.1, mode.2));
            }
        }
        if c.rotate {
            return Err(format!("{} can't be rotated yet", c.name));
        }
        if let Some(scale) = c.scale {
            if !SCALES.contains(&scale) {
                return Err(format!("scale {scale} is out of range"));
            }
        }
    }
    let on = heads.iter().filter(|h| changes.iter().find(|c| c.name == h.name).map(|c| c.enabled).unwrap_or(h.enabled)).count();
    if on == 0 {
        return Err("at least one screen has to stay on".into());
    }
    Ok(())
}

pub struct OutputManagementState {
    managers: Vec<Manager>,
    serial: u32,
}

struct Manager {
    resource: ZwlrOutputManagerV1,
    heads: Vec<(ZwlrOutputHeadV1, Vec<ZwlrOutputModeV1>)>,
}

impl OutputManagementState {
    pub fn new(dh: &DisplayHandle) -> Self {
        dh.create_global::<Brasa, ZwlrOutputManagerV1, _>(4, ());
        OutputManagementState { managers: Vec::new(), serial: 1 }
    }
}

/// The screens changed: tell every client.
pub fn refresh(state: &mut Brasa) {
    let heads = crate::backend::heads(state);
    let dh = state.display_handle.clone();
    let om = &mut state.output_management;
    om.serial = om.serial.wrapping_add(1);
    let serial = om.serial;
    om.managers.retain(|m| m.resource.is_alive());
    for manager in &mut om.managers {
        for (head, modes) in manager.heads.drain(..) {
            for mode in modes {
                if mode.is_alive() {
                    mode.finished();
                }
            }
            if head.is_alive() {
                head.finished();
            }
        }
        send_heads(&dh, manager, &heads);
        manager.resource.done(serial);
    }
}

fn send_heads(dh: &DisplayHandle, manager: &mut Manager, heads: &[HeadState]) {
    let Some(client) = manager.resource.client() else { return };
    let version = manager.resource.version();
    for h in heads {
        let Ok(head) = client.create_resource::<ZwlrOutputHeadV1, _, Brasa>(dh, version, h.name.clone()) else { continue };
        manager.resource.head(&head);
        head.name(h.name.clone());
        head.description(h.description.clone());
        if h.size_mm.0 > 0 && h.size_mm.1 > 0 {
            head.physical_size(h.size_mm.0, h.size_mm.1);
        }
        let mut modes = Vec::new();
        for m in &h.modes {
            let Ok(mode) = client.create_resource::<ZwlrOutputModeV1, _, Brasa>(dh, version.min(3), (h.name.clone(), *m)) else { continue };
            head.mode(&mode);
            mode.size(m.width, m.height);
            if m.refresh > 0 {
                mode.refresh(m.refresh);
            }
            if m.preferred {
                mode.preferred();
            }
            modes.push(mode);
        }
        head.enabled(h.enabled as i32);
        if h.enabled {
            if let Some(mode) = h.current.and_then(|i| modes.get(i)) {
                head.current_mode(mode);
            }
            head.position(h.position.0, h.position.1);
            head.transform(Transform::Normal);
            head.scale(h.scale);
        }
        if version >= 2 {
            if !h.make.is_empty() {
                head.make(h.make.clone());
            }
            if !h.model.is_empty() {
                head.model(h.model.clone());
            }
            if !h.serial.is_empty() {
                head.serial_number(h.serial.clone());
            }
        }
        manager.heads.push((head, modes));
    }
}

impl GlobalDispatch<ZwlrOutputManagerV1, ()> for Brasa {
    fn bind(state: &mut Self, dh: &DisplayHandle, _client: &Client, resource: New<ZwlrOutputManagerV1>, _: &(), data_init: &mut DataInit<'_, Self>) {
        let resource = data_init.init(resource, ());
        let heads = crate::backend::heads(state);
        let mut manager = Manager { resource, heads: Vec::new() };
        send_heads(dh, &mut manager, &heads);
        manager.resource.done(state.output_management.serial);
        state.output_management.managers.push(manager);
    }
}

/// A change being put together, before apply or test.
#[derive(Default)]
pub struct Pending {
    serial: u32,
    changes: Vec<HeadChange>,
    /// Applied, tested or failed: no more requests.
    used: bool,
}

impl Dispatch<ZwlrOutputManagerV1, ()> for Brasa {
    fn request(state: &mut Self, _: &Client, resource: &ZwlrOutputManagerV1, request: zwlr_output_manager_v1::Request, _: &(), _: &DisplayHandle, data_init: &mut DataInit<'_, Self>) {
        match request {
            zwlr_output_manager_v1::Request::CreateConfiguration { id, serial } => {
                data_init.init(id, Mutex::new(Pending { serial, ..Pending::default() }));
            }
            zwlr_output_manager_v1::Request::Stop => {
                state.output_management.managers.retain(|m| &m.resource != resource);
                resource.finished();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwlrOutputHeadV1, String> for Brasa {
    fn request(_: &mut Self, _: &Client, _: &ZwlrOutputHeadV1, _: zwlr_output_head_v1::Request, _: &String, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
}

impl Dispatch<ZwlrOutputModeV1, (String, ModeState)> for Brasa {
    fn request(_: &mut Self, _: &Client, _: &ZwlrOutputModeV1, _: zwlr_output_mode_v1::Request, _: &(String, ModeState), _: &DisplayHandle, _: &mut DataInit<'_, Self>) {}
}

/// One screen's part of a change, until apply.
pub struct HeadPending {
    config: ZwlrOutputConfigurationV1,
    name: String,
}

impl Dispatch<ZwlrOutputConfigurationV1, Mutex<Pending>> for Brasa {
    fn request(
        state: &mut Self,
        _: &Client,
        resource: &ZwlrOutputConfigurationV1,
        request: zwlr_output_configuration_v1::Request,
        data: &Mutex<Pending>,
        _: &DisplayHandle,
        data_init: &mut DataInit<'_, Self>,
    ) {
        match request {
            zwlr_output_configuration_v1::Request::EnableHead { id, head } => {
                let name = head.data::<String>().cloned().unwrap_or_default();
                data_init.init(id, HeadPending { config: resource.clone(), name: name.clone() });
                add_change(resource, data, HeadChange { name, enabled: true, ..HeadChange::default() });
            }
            zwlr_output_configuration_v1::Request::DisableHead { head } => {
                let name = head.data::<String>().cloned().unwrap_or_default();
                add_change(resource, data, HeadChange { name, enabled: false, ..HeadChange::default() });
            }
            zwlr_output_configuration_v1::Request::Apply => finish(state, resource, data, false),
            zwlr_output_configuration_v1::Request::Test => finish(state, resource, data, true),
            _ => {}
        }
    }
}

fn add_change(resource: &ZwlrOutputConfigurationV1, data: &Mutex<Pending>, change: HeadChange) {
    let mut p = data.lock().unwrap();
    if p.used {
        resource.post_error(zwlr_output_configuration_v1::Error::AlreadyUsed, "configuration already used");
        return;
    }
    if p.changes.iter().any(|c| c.name == change.name) {
        resource.post_error(zwlr_output_configuration_v1::Error::AlreadyConfiguredHead, "screen configured twice");
        return;
    }
    p.changes.push(change);
}

fn finish(state: &mut Brasa, resource: &ZwlrOutputConfigurationV1, data: &Mutex<Pending>, test_only: bool) {
    let (serial, changes) = {
        let mut p = data.lock().unwrap();
        if p.used {
            resource.post_error(zwlr_output_configuration_v1::Error::AlreadyUsed, "configuration already used");
            return;
        }
        p.used = true;
        (p.serial, p.changes.clone())
    };
    if serial != state.output_management.serial {
        resource.cancelled();
        return;
    }
    match crate::backend::apply_heads(state, &changes, test_only) {
        Ok(()) => resource.succeeded(),
        Err(err) => {
            tracing::warn!("display change refused: {err}");
            resource.failed();
        }
    }
}

impl Dispatch<ZwlrOutputConfigurationHeadV1, HeadPending> for Brasa {
    fn request(_: &mut Self, _: &Client, _: &ZwlrOutputConfigurationHeadV1, request: zwlr_output_configuration_head_v1::Request, data: &HeadPending, _: &DisplayHandle, _: &mut DataInit<'_, Self>) {
        let Some(pending) = data.config.data::<Mutex<Pending>>() else { return };
        let mut p = pending.lock().unwrap();
        if p.used {
            return;
        }
        let Some(change) = p.changes.iter_mut().find(|c| c.name == data.name) else { return };
        match request {
            zwlr_output_configuration_head_v1::Request::SetMode { mode } => {
                if let Some((_, m)) = mode.data::<(String, ModeState)>() {
                    change.mode = Some((m.width, m.height, m.refresh));
                }
            }
            zwlr_output_configuration_head_v1::Request::SetCustomMode { width, height, refresh } => change.mode = Some((width, height, refresh)),
            zwlr_output_configuration_head_v1::Request::SetPosition { x, y } => change.position = Some((x, y)),
            zwlr_output_configuration_head_v1::Request::SetScale { scale } => change.scale = Some(scale),
            zwlr_output_configuration_head_v1::Request::SetTransform { transform } => {
                // Rotation isn't supported yet: only "normal" is accepted.
                change.rotate = !matches!(transform.into_result(), Ok(Transform::Normal));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(name: &str, enabled: bool) -> HeadState {
        HeadState {
            name: name.into(),
            description: String::new(),
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            size_mm: (0, 0),
            modes: vec![
                ModeState { width: 1920, height: 1080, refresh: 60_000, preferred: true },
                ModeState { width: 1920, height: 1080, refresh: 144_001, preferred: false },
                ModeState { width: 1280, height: 720, refresh: 59_940, preferred: false },
            ],
            enabled,
            current: Some(0),
            position: (0, 0),
            scale: 1.0,
        }
    }

    #[test]
    fn finds_modes() {
        let modes = head("A", true).modes;
        assert_eq!(find_mode(&modes, (1920, 1080, 144_000)), Some(1));
        assert_eq!(find_mode(&modes, (1920, 1080, 0)), Some(1));
        assert_eq!(find_mode(&modes, (1280, 720, 60_000)), Some(2));
        assert_eq!(find_mode(&modes, (1280, 720, 75_000)), None);
        assert_eq!(find_mode(&modes, (800, 600, 0)), None);
    }

    #[test]
    fn checks_changes() {
        let heads = [head("A", true), head("B", true)];
        let off = |n: &str| HeadChange { name: n.into(), enabled: false, ..HeadChange::default() };
        assert!(check(&heads, &[off("A")]).is_ok());
        assert!(check(&heads, &[off("A"), off("B")]).is_err());
        assert!(check(&heads, &[off("C")]).is_err());
        let on = |scale| HeadChange { name: "A".into(), enabled: true, scale: Some(scale), ..HeadChange::default() };
        assert!(check(&heads, &[on(1.5)]).is_ok());
        assert!(check(&heads, &[on(-1.0)]).is_err());
        let bad_mode = HeadChange { name: "A".into(), enabled: true, mode: Some((640, 480, 0)), ..HeadChange::default() };
        assert!(check(&heads, &[bad_mode]).is_err());
        let rotated = HeadChange { name: "A".into(), enabled: true, rotate: true, ..HeadChange::default() };
        assert!(check(&heads, &[rotated]).is_err());
    }
}
