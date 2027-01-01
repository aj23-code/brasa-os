//! Nested: the compositor draws into a window on another desktop. For trying
//! changes without a VM (`brasa-compositor --nested`).

use smithay::{
    backend::{
        renderer::{damage::OutputDamageTracker, gles::GlesRenderer, ImportDma, ImportMemWl},
        winit::{self, WinitEvent, WinitGraphicsBackend},
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::{calloop::EventLoop, wayland_server::DisplayHandle},
    utils::Transform,
    wayland::dmabuf::DmabufFeedbackBuilder,
};
use tracing::warn;

use crate::{
    backend::Backend,
    render::{self, Scene},
    state::Brasa,
};

pub struct WinitData {
    pub backend: WinitGraphicsBackend<GlesRenderer>,
    pub output: Output,
    damage_tracker: OutputDamageTracker,
}

pub fn init(event_loop: &mut EventLoop<'static, Brasa>, state: &mut Brasa, dh: &DisplayHandle) -> Result<(), Box<dyn std::error::Error>> {
    let (mut backend, winit) = winit::init::<GlesRenderer>()?;
    let mode = Mode { size: backend.window_size(), refresh: 60_000 };
    let output = Output::new(
        "nested".into(),
        PhysicalProperties { size: (0, 0).into(), subpixel: Subpixel::Unknown, make: "Brasa".into(), model: "Nested".into() },
    );
    let _global = output.create_global::<Brasa>(dh);
    output.change_current_state(Some(mode), Some(Transform::Flipped180), None, Some((0, 0).into()));
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));

    state.shm_state.update_formats(backend.renderer().shm_formats());
    let formats = backend.renderer().dmabuf_formats();
    if !formats.iter().next().is_none() {
        if let Ok(feedback) = DmabufFeedbackBuilder::new(0u64, formats).build() {
            state.dmabuf_global = Some(state.dmabuf_state.create_global_with_default_feedback::<Brasa>(dh, &feedback));
        }
    }

    let damage_tracker = OutputDamageTracker::from_output(&output);
    state.backend = Backend::Winit(WinitData { backend, output: output.clone(), damage_tracker });

    event_loop.handle().insert_source(winit, move |event, _, state| match event {
        WinitEvent::Resized { size, .. } => {
            let Backend::Winit(w) = &state.backend else { return };
            let output = w.output.clone();
            output.change_current_state(Some(Mode { size, refresh: 60_000 }), None, None, None);
            crate::shell::outputs_changed(state);
        }
        WinitEvent::Input(event) => state.process_input_event(event),
        WinitEvent::Redraw => render_frame(state),
        WinitEvent::CloseRequested => state.loop_signal.stop(),
        _ => {}
    })?;
    Ok(())
}

fn render_frame(state: &mut Brasa) {
    let Backend::Winit(w) = &state.backend else { return };
    let output = w.output.clone();
    render::prepare(state, &output);
    let time = state.clock.now().into();
    let pointer = state.pointer.current_location();
    let Brasa { backend, space, theme, wallpaper, cursors, cursor_status, dnd_icon, blur_cache, lock, minimized, closing, screencopy, image_capture, window_preview, snap_preview, switcher, .. } = state;
    let Backend::Winit(w) = backend else { return };
    let age = w.backend.buffer_age().unwrap_or(0);
    let clear = render::clear_color(theme);
    let result = {
        let (renderer, mut fb) = match w.backend.bind() {
            Ok(b) => b,
            Err(err) => {
                warn!("could not draw: {err}");
                return;
            }
        };
        let mut scene = Scene {
            space,
            theme,
            wallpaper,
            cursors,
            cursor_status,
            pointer,
            dnd_icon: dnd_icon.as_ref(),
            time,
            show_cursor: true,
            blur: Some(blur_cache),
            lock,
            minimizing: minimized,
            closing,
            snap: snap_preview.clone(),
            switcher: switcher.as_ref(),
        };
        let elements = render::output_elements(renderer, &mut scene, &output);
        let result = w.damage_tracker.render_output(renderer, &mut fb, age, &elements, clear).map(|r| (r.damage.cloned(), r.states));
        drop(fb);
        if let Ok((damage, _)) = &result {
            crate::screencopy::after_render(screencopy, renderer, &output, &elements, clear, damage.is_some(), time);
            crate::image_capture::after_render(image_capture, scene.space, renderer, &output, &elements, clear, damage.is_some(), time);
        }
        // The dock's window pictures, drawn with the same GPU.
        crate::window_preview::after_render(window_preview, renderer, theme);
        result
    };
    match result {
        Ok((damage, states)) => {
            if let Err(err) = w.backend.submit(damage.as_deref()) {
                warn!("could not show the frame: {err}");
            }
            state.update_primary_outputs(&output, &states);
        }
        Err(err) => warn!("could not draw: {err:?}"),
    }
    state.send_frames(&output);
    if crate::anim::tick(state) {
        state.queue_redraw(&output);
    }
}
