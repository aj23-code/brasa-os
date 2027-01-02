//! What goes on screen, front to back: pointer, overlay panels, top panels (the
//! bar and dock, hidden under a full-screen window), windows with their title
//! bars and shadows, bottom and background panels, the wallpaper, and Kindling's
//! base colour behind it all.

use std::{collections::HashMap, path::{Path, PathBuf}};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                solid::SolidColorRenderElement,
                surface::{render_elements_from_surface_tree, WaylandSurfaceRenderElement},
                texture::TextureRenderElement,
                utils::{Relocate, RelocateRenderElement, RescaleRenderElement},
                AsRenderElements, Element, Id, Kind, RenderElement, UnderlyingStorage,
            },
            gles::{
                element::PixelShaderElement, ffi, GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram,
                GlesTexture, Uniform, UniformName, UniformType,
            },
            utils::{draw_render_elements, CommitCounter},
            Bind, Frame, Offscreen, Renderer,
        },
    },
    desktop::{layer_map_for_output, LayerSurface, PopupManager, Space, Window},
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::wayland_server::{protocol::wl_surface::WlSurface, Resource},
    render_elements,
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
    wayland::{compositor::with_states, shell::wlr_layer::Layer},
};

use crate::{
    cursor::Cursors,
    decor::BarKey,
    shell::{self, WindowData},
    state::Brasa,
    theme::{premul, Theme, SHADOW_OFFSET_Y, SHADOW_RADIUS, TITLEBAR_HEIGHT},
};

// A window's own pieces: its surfaces (corners rounded off) and popups, and
// the title bar.
render_elements! {
    pub WindowElement<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Clipped=ClippedSurface,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
}

render_elements! {
    pub OutputElement<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Window=WindowElement,
    // A window in motion: scaled about its frame's corner, then moved.
    Moved=RelocateRenderElement<RescaleRenderElement<WindowElement>>,
    // A closed window's last picture, fading.
    Texture=TextureRenderElement<GlesTexture>,
    Memory=MemoryRenderBufferRenderElement<GlesRenderer>,
    Shader=PixelShaderElement,
    Solid=SolidColorRenderElement,
    Blur=crate::blur::BlurElement,
}

/// One element of a frame in a few words, for the frame-stats log: what it
/// is, where, whether it says it is opaque, and whether it has a buffer of
/// its own the screen could show (dmabuf, shm, or none).
pub fn describe(e: &OutputElement, renderer: &mut GlesRenderer, scale: Scale<f64>) -> String {
    use smithay::backend::{allocator::Buffer as _, renderer::element::UnderlyingStorage};
    let kind = match e {
        OutputElement::Surface(_) => "surface",
        OutputElement::Window(WindowElement::Surface(_)) => "window",
        OutputElement::Window(WindowElement::Clipped(_)) => "window-clipped",
        OutputElement::Window(WindowElement::Memory(_)) => "window-memory",
        OutputElement::Window(_) => "window-other",
        OutputElement::Moved(_) => "moved",
        OutputElement::Texture(_) => "texture",
        OutputElement::Memory(_) => "memory",
        OutputElement::Shader(_) => "shader",
        OutputElement::Solid(_) => "solid",
        OutputElement::Blur(_) => "blur",
        _ => "other",
    };
    let g = e.geometry(scale);
    let opaque: i32 = e.opaque_regions(scale).iter().map(|r| r.size.w * r.size.h).sum();
    let storage = match e.underlying_storage(renderer) {
        Some(UnderlyingStorage::Wayland(b)) => match smithay::wayland::dmabuf::get_dmabuf(b) {
            Ok(d) => format!("dmabuf {:?} {:?}", d.format().code, d.format().modifier),
            Err(_) => "shm".to_string(),
        },
        Some(UnderlyingStorage::Memory(_)) => "memory".to_string(),
        None => "none".to_string(),
    };
    format!("{kind} {}x{}+{}+{} opaque_px={opaque} {storage}", g.size.w, g.size.h, g.loc.x, g.loc.y)
}

/// A full-screen element in the base colour with a new identity each time, so
/// the damage tracker redraws the whole frame.
pub fn full_damage_backdrop(output: &Output, color: [f32; 4]) -> OutputElement {
    let size = output.current_mode().map(|m| output.current_transform().transform_size(m.size)).unwrap_or_default();
    OutputElement::Solid(SolidColorRenderElement::new(Id::new(), Rectangle::from_size(size), CommitCounter::default(), color, Kind::Unspecified))
}

// ---- Shaders ----

/// Soft shadow around a rounded rectangle, cut out under the window itself so
/// translucent windows don't look smudged.
const SHADOW_SHADER: &str = r#"
precision highp float;
uniform float alpha;
uniform vec2 size;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform vec4 shadow_rect;
uniform vec4 window_rect;
uniform float corner;
uniform float blur;
uniform vec4 shadow_color;

float rounded_box(vec2 p, vec4 rect, float r) {
    vec2 half_size = rect.zw * 0.5;
    vec2 q = abs(p - rect.xy - half_size) - half_size + vec2(r);
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
    vec2 p = v_coords * size;
    float d = rounded_box(p, shadow_rect, corner);
    float a = 1.0 - smoothstep(-blur * 0.35, blur, d);
    a = a * a;
    // Nothing under the window itself.
    float inside = rounded_box(p, window_rect, corner);
    a *= smoothstep(-1.0, 0.5, inside);
    gl_FragColor = shadow_color * a * alpha;
}
"#;

/// The default texture shader plus rounded-corner clipping, for window contents.
const CLIP_SHADER: &str = r#"
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
// The window's rectangle in framebuffer pixels, and its corner radii
// (x: low-x low-y, y: high-x low-y, z: high-x high-y, w: low-x high-y).
uniform vec4 clip_rect;
uniform vec4 clip_radii;

float corner_mask(vec2 p) {
    vec2 lo = clip_rect.xy;
    vec2 hi = clip_rect.xy + clip_rect.zw;
    float r = 0.0;
    vec2 c = vec2(0.0);
    if (p.x < lo.x + clip_radii.x && p.y < lo.y + clip_radii.x) { r = clip_radii.x; c = lo + vec2(r); }
    else if (p.x > hi.x - clip_radii.y && p.y < lo.y + clip_radii.y) { r = clip_radii.y; c = vec2(hi.x - r, lo.y + r); }
    else if (p.x > hi.x - clip_radii.z && p.y > hi.y - clip_radii.z) { r = clip_radii.z; c = hi - vec2(r); }
    else if (p.x < lo.x + clip_radii.w && p.y > hi.y - clip_radii.w) { r = clip_radii.w; c = vec2(lo.x + r, hi.y - r); }
    if (r <= 0.0) { return 1.0; }
    float d = length(p - c) - r;
    return 1.0 - smoothstep(-0.5, 0.5, d);
}

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    color = color * alpha * corner_mask(gl_FragCoord.xy);
#if defined(DEBUG_FLAGS)
    if (tint == 1.0)
        color = vec4(0.0, 0.2, 0.0, 0.2) + color * 0.8;
#endif
    gl_FragColor = color;
}
"#;

#[derive(Clone)]
pub struct Shaders {
    shadow: GlesPixelProgram,
    clip: GlesTexProgram,
}

impl Shaders {
    pub fn compile(renderer: &mut GlesRenderer) -> Result<Shaders, GlesError> {
        let shadow = renderer.compile_custom_pixel_shader(
            SHADOW_SHADER,
            &[
                UniformName::new("shadow_rect", UniformType::_4f),
                UniformName::new("window_rect", UniformType::_4f),
                UniformName::new("corner", UniformType::_1f),
                UniformName::new("blur", UniformType::_1f),
                UniformName::new("shadow_color", UniformType::_4f),
            ],
        )?;
        let clip = renderer.compile_custom_texture_shader(
            CLIP_SHADER,
            &[UniformName::new("clip_rect", UniformType::_4f), UniformName::new("clip_radii", UniformType::_4f)],
        )?;
        Ok(Shaders { shadow, clip })
    }

    /// The shaders for a renderer, compiled on first use.
    pub fn get(renderer: &mut GlesRenderer) -> Option<Shaders> {
        if let Some(s) = renderer.egl_context().user_data().get::<Shaders>() {
            return Some(s.clone());
        }
        match Shaders::compile(renderer) {
            Ok(s) => {
                renderer.egl_context().user_data().insert_if_missing(|| s.clone());
                Some(s)
            }
            Err(err) => {
                tracing::warn!("could not compile shaders ({err}); drawing without shadows or rounded corners");
                None
            }
        }
    }
}

/// A window surface drawn with its corners rounded off.
#[derive(Debug)]
pub struct ClippedSurface {
    inner: WaylandSurfaceRenderElement<GlesRenderer>,
    program: GlesTexProgram,
    /// Window rectangle in output physical px, and corner radii (tl, tr, br, bl).
    rect: Rectangle<i32, Physical>,
    radii: [f32; 4],
    output_size: Size<i32, Physical>,
}

impl Element for ClippedSurface {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> smithay::backend::renderer::utils::DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }
    fn opaque_regions(&self, _scale: Scale<f64>) -> smithay::backend::renderer::utils::OpaqueRegions<i32, Physical> {
        // Rounded corners let the background show through, so nothing here is
        // fully opaque (keeps the damage tracker from skipping what's behind).
        Default::default()
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlesRenderer> for ClippedSurface {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let transform = frame.transformation();
        let [tl, tr, br, bl] = self.radii;
        // Map the window rectangle and its corners into framebuffer pixels
        // (gl_FragCoord), following the output's transform.
        // Radii are listed for the framebuffer's corners: low-x/low-y, high-x/low-y,
        // high-x/high-y, low-x/high-y. Rotated screens get square corners for now.
        let radii = match transform {
            Transform::Normal => [tl, tr, br, bl],
            Transform::Flipped => [tr, tl, bl, br],
            Transform::_180 => [br, bl, tl, tr],
            Transform::Flipped180 => [bl, br, tr, tl],
            _ => [0.0; 4],
        };
        let rect = transform.transform_rect_in(self.rect, &self.output_size);
        let uniforms = vec![
            Uniform::new("clip_rect", (rect.loc.x as f32, rect.loc.y as f32, rect.size.w as f32, rect.size.h as f32)),
            Uniform::new("clip_radii", (radii[0], radii[1], radii[2], radii[3])),
        ];
        frame.override_default_tex_program(self.program.clone(), uniforms);
        let result = self.inner.draw(frame, src, dst, damage, opaque_regions);
        frame.clear_tex_program_override();
        result
    }

    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}

// ---- Wallpaper ----

/// A decoded wallpaper image and its size in pixels.
type LoadedImage = (MemoryRenderBuffer, Size<i32, Logical>);

/// The wallpaper: a KDE-style package folder (contents/images for light,
/// contents/images_dark for dark, one image per screen shape) or one image.
/// The image closest to the screen's shape is scaled to cover it.
pub struct Wallpaper {
    source: Option<PathBuf>,
    dark: bool,
    loaded: HashMap<PathBuf, Option<LoadedImage>>,
}

impl Wallpaper {
    pub fn new(source: Option<PathBuf>, dark: bool) -> Self {
        Wallpaper { source, dark, loaded: HashMap::new() }
    }

    fn pick(&self, screen: Size<i32, Physical>) -> Option<PathBuf> {
        let source = self.source.as_ref()?;
        if source.is_file() {
            return Some(source.clone());
        }
        let dirs = if self.dark { ["contents/images_dark", "contents/images"] } else { ["contents/images", "contents/images_dark"] };
        let want = screen.w as f64 / screen.h.max(1) as f64;
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(source.join(dir)) else { continue };
            let mut best: Option<(f64, i64, PathBuf)> = None;
            for entry in entries.flatten() {
                let path = entry.path();
                let Some((w, h)) = size_from_name(&path) else { continue };
                // Closest shape first, then the smallest image still at least as
                // big as the screen (or the biggest there is).
                let shape = (w as f64 / h as f64 - want).abs();
                let big_enough = w >= screen.w && h >= screen.h;
                let rank = if big_enough { (w * h) as i64 } else { i64::MAX / 2 - (w * h) as i64 };
                if best.as_ref().map(|(s, r, _)| shape < *s - 1e-3 || ((shape - *s).abs() < 1e-3 && rank < *r)).unwrap_or(true) {
                    best = Some((shape, rank, path));
                }
            }
            if let Some((_, _, path)) = best {
                return Some(path);
            }
        }
        None
    }

    fn load(path: &Path) -> Option<(MemoryRenderBuffer, Size<i32, Logical>)> {
        let image = match image::open(path) {
            Ok(i) => i.into_rgba8(),
            Err(err) => {
                tracing::warn!(?path, "could not load wallpaper: {err}");
                return None;
            }
        };
        let size = Size::from((image.width() as i32, image.height() as i32));
        let buffer = MemoryRenderBuffer::from_slice(image.as_raw(), Fourcc::Abgr8888, size.to_buffer(1, Transform::Normal), 1, Transform::Normal, None);
        Some((buffer, Size::from((size.w, size.h))))
    }

    /// The wallpaper image for a screen size (loaded once, then kept).
    pub fn for_screen(&mut self, screen: Size<i32, Physical>) -> Option<(MemoryRenderBuffer, Size<i32, Logical>)> {
        let path = self.pick(screen)?;
        self.loaded.entry(path.clone()).or_insert_with(|| Wallpaper::load(&path)).clone()
    }
}

fn size_from_name(path: &Path) -> Option<(i32, i32)> {
    let stem = path.file_stem()?.to_str()?;
    let (w, h) = stem.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// Where to draw a panel. Right after a panel asks for a new size (or
/// anchor), its last picture is still the old size until it draws again; that
/// picture stays where it was drawn rather than spilling from the new place
/// (the dock's full-screen picture, from while its menu was open, showed in
/// the screen's bottom-right corner for a frame as the menu closed).
fn layer_draw_loc(surface: &LayerSurface, geo: Rectangle<i32, Logical>) -> Point<i32, Logical> {
    let configured = surface.layer_surface().with_pending_state(|s| s.size).unwrap_or_default();
    // A pixel or two off is rounding (fractional scales), not an old picture.
    let fits = configured.w <= 0 || configured.h <= 0 || ((configured.w - geo.size.w).abs() <= 2 && (configured.h - geo.size.h).abs() <= 2);
    with_states(surface.wl_surface(), |states| {
        let last = states.data_map.get_or_insert(|| std::cell::Cell::new(None::<Point<i32, Logical>>));
        match last.get() {
            Some(at) if !fits => at,
            _ => {
                last.set(Some(geo.loc));
                geo.loc
            }
        }
    })
}

/// The source rectangle that crops an image to cover a screen of another shape.
pub fn cover_crop(image: Size<i32, Logical>, screen: Size<i32, Physical>) -> Rectangle<f64, Logical> {
    let (iw, ih) = (image.w as f64, image.h as f64);
    let want = screen.w as f64 / screen.h.max(1) as f64;
    if iw / ih > want {
        let w = ih * want;
        Rectangle::new(Point::from(((iw - w) / 2.0, 0.0)), Size::from((w, ih)))
    } else {
        let h = iw / want;
        Rectangle::new(Point::from((0.0, (ih - h) / 2.0)), Size::from((iw, h)))
    }
}

// ---- Scene ----

/// Paint title bars that changed. Runs before drawing, while the state can be
/// changed (drawing itself only reads it).
pub fn prepare(state: &mut Brasa, output: &Output) {
    // Which screens each window is on is only worked out by refresh(), which
    // the event loop runs after each round. A window mapped in this round
    // would otherwise be left out of this frame and get no frame callback;
    // with nothing else drawing (kiosk mode), the app then waits forever.
    state.space.refresh();
    crate::switcher::prepare(state, output);
    let scale = output.current_scale().integer_scale();
    let focused = state.seat.get_keyboard().and_then(|k| k.current_focus());
    let windows: Vec<Window> = state.space.elements().cloned().collect();
    for window in windows {
        if !shell::has_titlebar(&window) {
            continue;
        }
        let title = window
            .toplevel()
            .map(|t| {
                with_states(t.wl_surface(), |states| {
                    states
                        .data_map
                        .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                        .and_then(|d| d.lock().unwrap().title.clone())
                })
                .unwrap_or_default()
            })
            .unwrap_or_default();
        let active = window
            .toplevel()
            .map(|t| {
                focused.as_ref() == Some(t.wl_surface())
                    || t.with_pending_state(|s| s.states.contains(smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State::Activated))
            })
            .unwrap_or(false);
        let key = WindowData::with(&window, |d| BarKey {
            title,
            width: window.geometry().size.w,
            scale,
            active,
            maximized: d.maximized,
            hover: d.hover,
            pressed: d.pressed,
        });
        let needs = WindowData::with(&window, |d| d.title_dirty || d.titlebar.as_ref().map(|t| t.key != key).unwrap_or(true));
        if needs {
            let buffer = state.painter.paint(&state.theme, &key);
            WindowData::with(&window, |d| {
                d.titlebar = Some(crate::decor::TitleBar { key, buffer });
                d.title_dirty = false;
            });
        }
    }
}

/// What the renderer needs from the state, borrowed apart from the backend.
pub struct Scene<'a> {
    pub space: &'a Space<Window>,
    pub theme: &'a Theme,
    pub wallpaper: &'a mut Wallpaper,
    pub cursors: &'a mut Cursors,
    pub cursor_status: &'a CursorImageStatus,
    pub pointer: Point<f64, Logical>,
    pub dnd_icon: Option<&'a WlSurface>,
    pub time: std::time::Duration,
    pub show_cursor: bool,
    /// Blur behind glass panels, per output name; None to draw without blur
    /// (software GPUs).
    pub blur: Option<&'a mut HashMap<String, crate::blur::OutputBlur>>,
    /// The session lock: while locked, only lock surfaces are drawn.
    pub lock: &'a crate::lock::LockState,
    /// Windows shrinking into the dock (out of the space already), and closed
    /// windows fading out.
    pub minimizing: &'a [Window],
    pub closing: &'a [crate::anim::Closing],
    /// Where a dragged window would snap (global) and the window, drawn
    /// there under it.
    pub snap: Option<(Rectangle<i32, Logical>, Window)>,
    /// Alt+Tab's panel, while it shows.
    pub switcher: Option<&'a crate::switcher::Switcher>,
}

/// Maps a window's clip rectangle the way its motion maps it: scaled about
/// `origin`, then moved by `offset` (physical px).
#[derive(Clone, Copy)]
struct Motion {
    origin: Point<f64, Physical>,
    scale: Scale<f64>,
    offset: Point<f64, Physical>,
}

impl Motion {
    fn rect(&self, r: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        let x = self.origin.x + (r.loc.x as f64 - self.origin.x) * self.scale.x + self.offset.x;
        let y = self.origin.y + (r.loc.y as f64 - self.origin.y) * self.scale.y + self.offset.y;
        Rectangle::new((x.round() as i32, y.round() as i32).into(), ((r.size.w as f64 * self.scale.x).round() as i32, (r.size.h as f64 * self.scale.y).round() as i32).into())
    }
}

/// A window's frame (title bar included) in the global layout, at `loc`.
pub fn frame_rect(window: &Window, loc: Point<i32, Logical>) -> Rectangle<i32, Logical> {
    let size = window.geometry().size;
    let top = if shell::has_titlebar(window) { TITLEBAR_HEIGHT } else { 0 };
    Rectangle::new((loc.x, loc.y - top).into(), (size.w, size.h + top).into())
}

/// A window's pieces, with its top left (below the title bar) at `rel_loc` on
/// whatever is being drawn into (an output, or a picture of the window).
#[allow(clippy::too_many_arguments)]
fn window_parts(
    renderer: &mut GlesRenderer,
    shaders: &Option<Shaders>,
    theme: &Theme,
    window: &Window,
    rel_loc: Point<i32, Logical>,
    scale: Scale<f64>,
    target_size: Size<i32, Physical>,
    alpha: f32,
    motion: Option<Motion>,
) -> Vec<WindowElement> {
    let mut parts = Vec::new();
    let geo = window.geometry();
    let render_loc = (rel_loc - geo.loc).to_physical_precise_round(scale);
    let window_rect = Rectangle::new(rel_loc, geo.size);
    let fullscreen = shell::is_fullscreen(window);
    let maximized = WindowData::with(window, |d| d.maximized);
    let titlebar = shell::has_titlebar(window);
    let plain_shape = window.bbox().size == geo.size;
    let shaped = !fullscreen && (titlebar || plain_shape);
    let radius = if shaped && !maximized { theme.corner_radius } else { 0.0 };

    // Popups first (they sit above the window), then the window itself.
    if let Some(toplevel) = window.toplevel() {
        let surface = toplevel.wl_surface();
        for (popup, offset) in PopupManager::popups_for_surface(surface) {
            let off = (geo.loc + offset - popup.geometry().loc).to_physical_precise_round(scale);
            parts.extend(
                render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(renderer, popup.wl_surface(), render_loc + off, scale, alpha, Kind::Unspecified)
                    .into_iter()
                    .map(WindowElement::Surface),
            );
        }
        let surface_elements: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
            render_elements_from_surface_tree(renderer, surface, render_loc, scale, alpha, Kind::Unspecified);
        let phys_rect = window_rect.to_physical_precise_round(scale);
        let mut r = radius * scale.x as f32;
        let rect = match motion {
            Some(m) => {
                r *= m.scale.x.min(m.scale.y) as f32;
                m.rect(phys_rect)
            }
            None => phys_rect,
        };
        let radii = if titlebar { [0.0, 0.0, r, r] } else { [r; 4] };
        for e in surface_elements {
            match (shaders, r > 0.0) {
                (Some(s), true) => parts.push(WindowElement::Clipped(ClippedSurface { inner: e, program: s.clip.clone(), rect, radii, output_size: target_size })),
                _ => parts.push(WindowElement::Surface(e)),
            }
        }
    }

    // Title bar.
    if titlebar {
        if let Some(bar) = WindowData::with(window, |d| d.titlebar.as_ref().map(|t| t.buffer.clone())) {
            let bar_loc = Point::<i32, Logical>::from((window_rect.loc.x, window_rect.loc.y - TITLEBAR_HEIGHT));
            if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, bar_loc.to_f64().to_physical(scale), &bar, Some(alpha), None, None, Kind::Unspecified) {
                parts.push(WindowElement::Memory(e));
            }
        }
    }
    parts
}

/// A window drawn in motion: its pieces fitted into `target` (where its frame
/// `frame` goes this frame), at `alpha`. Both are global logical rectangles.
#[allow(clippy::too_many_arguments)]
fn moved_window(
    renderer: &mut GlesRenderer,
    shaders: &Option<Shaders>,
    theme: &Theme,
    window: &Window,
    loc: Point<i32, Logical>,
    output_loc: Point<i32, Logical>,
    scale: Scale<f64>,
    output_size: Size<i32, Physical>,
    frame: Rectangle<f64, Logical>,
    target: Rectangle<f64, Logical>,
    alpha: f32,
) -> Vec<OutputElement> {
    let s = Scale { x: target.size.w / frame.size.w.max(1.0), y: target.size.h / frame.size.h.max(1.0) };
    let origin = (frame.loc - output_loc.to_f64()).to_physical(scale);
    let offset = (target.loc - frame.loc).to_physical(scale);
    let motion = Motion { origin, scale: s, offset: Point::from((offset.x, offset.y)) };
    window_parts(renderer, shaders, theme, window, loc - output_loc, scale, output_size, alpha, Some(motion))
        .into_iter()
        .map(|p| {
            let rescaled = RescaleRenderElement::from_element(p, origin.to_i32_round(), s);
            OutputElement::Moved(RelocateRenderElement::from_element(rescaled, offset.to_i32_round(), Relocate::Relative))
        })
        .collect()
}

/// A picture of a window as it is now (title bar and all, no shadow), for
/// fading it out once the app has closed it. `frame` is its frame's place.
pub fn snapshot(renderer: &mut GlesRenderer, theme: &Theme, window: &Window, frame: Rectangle<i32, Logical>, scale: i32) -> Option<GlesTexture> {
    let shaders = Shaders::get(renderer);
    let scale_f = Scale::from(scale as f64);
    let size = frame.size.to_physical(scale);
    if size.w <= 0 || size.h <= 0 {
        return None;
    }
    let top = frame.size.h - window.geometry().size.h;
    let parts = window_parts(renderer, &shaders, theme, window, Point::from((0, top)), scale_f, size, 1.0, None);
    let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, size.to_logical(1).to_buffer(1, Transform::Normal)).ok()?;
    {
        let mut target = renderer.bind(&mut texture).ok()?;
        let full = Rectangle::from_size(size);
        let mut frame = renderer.render(&mut target, size, Transform::Normal).ok()?;
        frame.clear([0.0, 0.0, 0.0, 0.0].into(), &[full]).ok()?;
        draw_render_elements(&mut frame, scale_f, &parts, &[full]).ok()?;
        let _ = frame.finish().ok()?;
    }
    Some(texture)
}

/// A window's own content and its menus, for sharing the window: no title
/// bar, shadow or rounded corners, its top left at the picture's corner, at
/// `scale` picture pixels per logical pixel.
pub fn capture_parts(renderer: &mut GlesRenderer, window: &Window, scale: f64) -> Vec<WaylandSurfaceRenderElement<GlesRenderer>> {
    let mut parts = Vec::new();
    let Some(toplevel) = window.toplevel() else { return parts };
    let scale = Scale::from(scale);
    let geo = window.geometry();
    let render_loc = Point::<i32, Logical>::from((-geo.loc.x, -geo.loc.y)).to_physical_precise_round(scale);
    let surface = toplevel.wl_surface();
    for (popup, offset) in PopupManager::popups_for_surface(surface) {
        let off = (geo.loc + offset - popup.geometry().loc).to_physical_precise_round(scale);
        parts.extend(render_elements_from_surface_tree(renderer, popup.wl_surface(), render_loc + off, scale, 1.0, Kind::Unspecified));
    }
    parts.extend(render_elements_from_surface_tree(renderer, surface, render_loc, scale, 1.0, Kind::Unspecified));
    parts
}

/// A window's pieces for the dock's preview of it: the whole frame (title
/// bar, rounded corners, no shadow) with its top left at the corner of a
/// `size` picture, at `scale` picture pixels per logical pixel.
pub fn preview_parts(renderer: &mut GlesRenderer, theme: &Theme, window: &Window, scale: f64, size: Size<i32, Physical>) -> Vec<WindowElement> {
    let shaders = Shaders::get(renderer);
    let top = shell::top_decoration_height(window);
    window_parts(renderer, &shaders, theme, window, Point::from((0, top)), Scale::from(scale), size, 1.0, None)
}

pub fn output_elements(renderer: &mut GlesRenderer, scene: &mut Scene<'_>, output: &Output) -> Vec<OutputElement> {
    let mut elements: Vec<OutputElement> = Vec::new();
    let Some(output_geo) = scene.space.output_geometry(output) else { return elements };
    let scale = Scale::from(output.current_scale().fractional_scale());
    let output_size = output.current_mode().map(|m| output.current_transform().transform_size(m.size)).unwrap_or_default();
    let shaders = Shaders::get(renderer);

    // Pointer.
    if scene.show_cursor && output_geo.to_f64().contains(scene.pointer) {
        let pos = scene.pointer - output_geo.loc.to_f64();
        match scene.cursor_status {
            CursorImageStatus::Hidden => {}
            CursorImageStatus::Named(icon) => {
                let (buffer, hotspot) = scene.cursors.get(*icon, output.current_scale().integer_scale() as u32, scene.time);
                let loc = (pos - hotspot.to_f64()).to_physical(scale);
                if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, &buffer, None, None, None, Kind::Cursor) {
                    elements.push(OutputElement::Memory(e));
                }
            }
            CursorImageStatus::Surface(surface) => {
                let hotspot = with_states(surface, |states| {
                    states
                        .data_map
                        .get::<smithay::input::pointer::CursorImageSurfaceData>()
                        .map(|d| d.lock().unwrap().hotspot)
                        .unwrap_or_default()
                });
                let loc = (pos - hotspot.to_f64()).to_physical(scale).to_i32_round();
                elements.extend(
                    render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(renderer, surface, loc, scale, 1.0, Kind::Cursor)
                        .into_iter()
                        .map(OutputElement::Surface),
                );
            }
        }
        if let Some(icon) = scene.dnd_icon {
            let loc = pos.to_physical(scale).to_i32_round();
            elements.extend(
                render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(renderer, icon, loc, scale, 1.0, Kind::Unspecified)
                    .into_iter()
                    .map(OutputElement::Surface),
            );
        }
    }

    // Locked: the pointer and this screen's lock surface, nothing else (the
    // clear colour until the lock screen draws).
    if scene.lock.locked {
        if let Some(surface) = scene.lock.surface_for(output) {
            elements.extend(
                render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(renderer, surface, (0, 0), scale, 1.0, Kind::Unspecified)
                    .into_iter()
                    .map(OutputElement::Surface),
            );
        }
        return elements;
    }

    let map = layer_map_for_output(output);
    let layer_elements = |renderer: &mut GlesRenderer, layer: Layer| -> Vec<OutputElement> {
        let mut out = Vec::new();
        for surface in map.layers_on(layer).rev() {
            let Some(geo) = map.layer_geometry(surface) else { continue };
            let loc = layer_draw_loc(surface, geo).to_physical_precise_round(scale);
            out.extend(
                AsRenderElements::<GlesRenderer>::render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(surface, renderer, loc, scale, 1.0)
                    .into_iter()
                    .map(OutputElement::Surface),
            );
        }
        out
    };

    // Panels on top (overlay, then top unless a full-screen window covers them)
    // are added last, once what is below them is known, so glass panels can blur it.
    // Alt+Tab's panel, over everything but the pointer.
    if let Some(s) = scene.switcher.filter(|s| s.shown && s.output.as_ref().is_none_or(|o| o == output)) {
        elements.extend(switcher_elements(renderer, &shaders, scene.theme, s, output_geo.size, scale));
    }
    let upper = std::mem::take(&mut elements);

    // Windows, top first. A full-screen window on top hides the panels.
    let windows: Vec<&Window> = scene.space.elements_for_output(output).collect();
    let fullscreen_on_top = windows.iter().rev().find(|w| !shell::is_notification(w)).map(|w| shell::covers_screen(scene.space, w)).unwrap_or(false);
    let focused_window = windows.last().cloned();
    // Closed windows fading out, then windows shrinking into the dock, on top.
    for c in scene.closing {
        let loc = (c.frame.loc - output_geo.loc.to_f64()).to_physical(scale);
        let size = Size::<i32, Logical>::from((c.frame.size.w.round() as i32, c.frame.size.h.round() as i32));
        elements.push(OutputElement::Texture(TextureRenderElement::from_static_texture(
            c.id.clone(),
            renderer.context_id(),
            loc,
            c.texture.clone(),
            c.scale,
            Transform::Normal,
            Some(c.alpha()),
            None,
            Some(size),
            None,
            Kind::Unspecified,
        )));
    }
    for window in scene.minimizing {
        let Some(loc) = WindowData::with(window, |d| d.minimized_at) else { continue };
        let Some(anim) = WindowData::with(window, |d| d.anim.filter(|a| !a.done())) else { continue };
        let frame = frame_rect(window, loc).to_f64();
        let (target, alpha) = anim.present(frame);
        elements.extend(moved_window(renderer, &shaders, scene.theme, window, loc, output_geo.loc, scale, output_size, frame, target, alpha));
    }

    let mut snap_parts: Vec<OutputElement> = scene.snap.as_ref().and_then(|(zone, _)| snap_panel(&shaders, scene.theme, *zone, output_geo)).into_iter().collect();
    for (n, window) in windows.iter().rev().enumerate() {
        // The snap zone, under the window being dragged (the top one).
        if n == 1 {
            elements.append(&mut snap_parts);
        }
        let Some(loc) = scene.space.element_location(window) else { continue };
        let geo = window.geometry();
        let window_rect = Rectangle::new(loc - output_geo.loc, geo.size);
        let fullscreen = shell::is_fullscreen(window);
        let ssd = WindowData::with(window, |d| d.ssd);
        let titlebar = shell::has_titlebar(window);
        let maximized = shell::is_maximized(window);
        let plain_shape = window.bbox().size == geo.size;
        let shaped = !fullscreen && (titlebar || plain_shape);
        let radius = if shaped && !maximized { scene.theme.corner_radius } else { 0.0 };

        // In motion (opening, restoring, resizing): fitted to where it is
        // this frame, without its shadow.
        let anim = if fullscreen { None } else { WindowData::with(window, |d| d.anim.filter(|a| !a.done())) };
        if let Some(anim) = anim {
            let frame = frame_rect(window, loc).to_f64();
            let (target, alpha) = anim.present(frame);
            elements.extend(moved_window(renderer, &shaders, scene.theme, window, loc, output_geo.loc, scale, output_size, frame, target, alpha));
            continue;
        }

        elements.extend(
            window_parts(renderer, &shaders, scene.theme, window, loc - output_geo.loc, scale, output_size, 1.0, None)
                .into_iter()
                .map(OutputElement::Window),
        );

        // Shadow.
        if shaped && ssd_or_plain(ssd, plain_shape) {
            if let Some(s) = &shaders {
                let mut frame_rect = window_rect;
                if titlebar {
                    frame_rect.loc.y -= TITLEBAR_HEIGHT;
                    frame_rect.size.h += TITLEBAR_HEIGHT;
                }
                let focused = focused_window.map(|f| f == *window).unwrap_or(false);
                elements.push(OutputElement::Shader(shadow_element(window, s, scene.theme, frame_rect, radius, focused)));
            }
        }
    }

    // (Not yet placed when the dragged window is the only one here.)
    elements.append(&mut snap_parts);
    elements.extend(layer_elements(renderer, Layer::Bottom));
    elements.extend(layer_elements(renderer, Layer::Background));

    // Wallpaper, scaled to cover the screen.
    let screen = output_size;
    if let Some((buffer, image_size)) = scene.wallpaper.for_screen(screen) {
        let crop = cover_crop(image_size, screen);
        let logical = output_geo.size;
        if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, (0.0, 0.0), &buffer, None, Some(crop), Some(logical), Kind::Unspecified) {
            elements.push(OutputElement::Memory(e));
        }
    }

    // Now the panels, with blur under the glass ones.
    let lower = elements;
    let mut out = upper;
    let layers: &[Layer] = if fullscreen_on_top { &[Layer::Overlay] } else { &[Layer::Overlay, Layer::Top] };
    let mode = scene.theme.mode;
    let glass: Vec<(LayerSurface, crate::blur::Glass)> = layers
        .iter()
        .flat_map(|l| map.layers_on(*l))
        .filter(|s| map.layer_geometry(s).is_some_and(|g| g.size.w >= 2 && g.size.h >= 2))
        .filter_map(|s| crate::blur::glass_for_namespace(s.namespace(), mode).map(|g| (s.clone(), g)))
        .collect();
    let mut blurred = None;
    if let (false, Some(cache)) = (glass.is_empty(), scene.blur.as_deref_mut()) {
        if let Some(shaders) = crate::blur::BlurShaders::get(renderer) {
            let radius = glass.iter().map(|(_, g)| g.radius).fold(0.0, f32::max) * scale.x as f32;
            // Where the glass is, with room for the blur to reach in from
            // around it (and for the rim's bending).
            let margin = (radius * 2.0).ceil() as i32 + 16;
            let regions: Vec<Rectangle<i32, Physical>> = glass
                .iter()
                .filter_map(|(s, _)| {
                    let geo = map.layer_geometry(s)?;
                    let loc = layer_draw_loc(s, geo).to_physical_precise_round(scale);
                    let size = geo.size.to_physical_precise_round(scale);
                    let r = Rectangle::<i32, Physical>::new(loc, size);
                    Some(Rectangle::new((r.loc.x - margin, r.loc.y - margin).into(), (r.size.w + 2 * margin, r.size.h + 2 * margin).into()))
                })
                .collect();
            let ob = cache.entry(output.name()).or_default();
            match ob.blur(renderer, &shaders, output_size, scale, &lower, scene.theme.background, radius, &regions) {
                Ok(tex) => blurred = Some((tex, shaders)),
                Err(err) => tracing::warn!("blur failed: {err}"),
            }
            ob.retain(&glass.iter().map(|(s, _)| s.wl_surface().id()).collect::<Vec<_>>());
        }
    }
    for layer in layers {
        for surface in map.layers_on(*layer).rev() {
            let Some(geo) = map.layer_geometry(surface) else { continue };
            let loc = layer_draw_loc(surface, geo).to_physical_precise_round(scale);
            let surface_elements =
                AsRenderElements::<GlesRenderer>::render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(surface, renderer, loc, scale, 1.0);
            let root = Id::from_wayland_resource(surface.wl_surface());
            let blur_under = match (&blurred, glass.iter().find(|(s, _)| s == surface), scene.blur.as_deref_mut()) {
                (Some((tex, shaders)), Some((_, g)), Some(cache)) => surface_elements
                    .iter()
                    .find(|e| *e.id() == root)
                    .map(|e| cache.entry(output.name()).or_default().element(tex, shaders, e, surface.wl_surface().id(), scale, *g)),
                _ => None,
            };
            out.extend(surface_elements.into_iter().map(OutputElement::Surface));
            if let Some(b) = blur_under {
                out.push(OutputElement::Blur(b));
            }
        }
    }
    drop(map);
    out.extend(lower);
    out
}

fn ssd_or_plain(ssd: bool, plain: bool) -> bool {
    ssd || plain
}

/// The shadow element for a window, kept on the window so the damage tracker
/// sees the same element from frame to frame and only redraws it when it moves.
fn shadow_element(window: &Window, shaders: &Shaders, theme: &Theme, frame: Rectangle<i32, Logical>, radius: f32, focused: bool) -> PixelShaderElement {
    let reach = SHADOW_RADIUS;
    let area = Rectangle::new(
        Point::from((frame.loc.x - reach, frame.loc.y - reach)),
        Size::from((frame.size.w + 2 * reach, frame.size.h + 2 * reach + SHADOW_OFFSET_Y)),
    );
    let strength = if focused { 1.0 } else { 0.55 };
    let blur = if focused { reach as f32 } else { reach as f32 * 0.7 };
    let offset = if focused { SHADOW_OFFSET_Y } else { SHADOW_OFFSET_Y / 2 };
    let c = premul([theme.shadow[0], theme.shadow[1], theme.shadow[2], theme.shadow[3] * strength]);
    let uniforms = vec![
        Uniform::new("shadow_rect", (reach as f32, (reach + offset) as f32, frame.size.w as f32, frame.size.h as f32)),
        Uniform::new("window_rect", (reach as f32, reach as f32, frame.size.w as f32, frame.size.h as f32)),
        Uniform::new("corner", radius),
        Uniform::new("blur", blur),
        Uniform::new("shadow_color", (c[0], c[1], c[2], c[3])),
    ];
    let key = (area, (radius * 100.0) as i32, focused);
    WindowData::with(window, |d| {
        match &mut d.shadow {
            Some((k, e)) if *k == key => e.clone(),
            slot => {
                let element = match slot.take() {
                    Some((old_key, mut e)) => {
                        if old_key.0 != area {
                            e.resize(area, None);
                        }
                        e.update_uniforms(uniforms);
                        e
                    }
                    None => PixelShaderElement::new(shaders.shadow.clone(), area, None, 1.0, uniforms, Kind::Unspecified),
                };
                *slot = Some((key, element.clone()));
                element
            }
        }
    })
}

pub type ShadowKey = (Rectangle<i32, Logical>, i32, bool);

thread_local! {
    /// The snap zone's element, kept while the zone stays put so it isn't
    /// redrawn every frame of the drag.
    static SNAP_ELEMENT: std::cell::RefCell<Option<(Rectangle<i32, Logical>, PixelShaderElement)>> = const { std::cell::RefCell::new(None) };
}

/// The snap zone on this output: a rounded panel in the accent colour, a
/// little inset from the area the dragged window will fill. Drawn with the
/// shadow shader, with no blur and no cut-out.
fn snap_panel(shaders: &Option<Shaders>, theme: &Theme, zone: Rectangle<i32, Logical>, output_geo: Rectangle<i32, Logical>) -> Option<OutputElement> {
    let s = shaders.as_ref()?;
    let local = zone.intersection(output_geo)?;
    const INSET: i32 = 8;
    let area = Rectangle::new(local.loc - output_geo.loc + Point::from((INSET, INSET)), Size::from(((local.size.w - 2 * INSET).max(1), (local.size.h - 2 * INSET).max(1))));
    let accent = theme.mode.palette().accent.fill;
    let c = premul([accent.r, accent.g, accent.b, 0.28]);
    let element = SNAP_ELEMENT.with(|cell| {
        let mut cell = cell.borrow_mut();
        match &*cell {
            Some((key, e)) if *key == area => e.clone(),
            _ => {
                let uniforms = vec![
                    Uniform::new("shadow_rect", (0.0f32, 0.0f32, area.size.w as f32, area.size.h as f32)),
                    // Nothing cut out: the "window" is far away.
                    Uniform::new("window_rect", (-100000.0f32, -100000.0f32, 1.0f32, 1.0f32)),
                    Uniform::new("corner", theme.corner_radius + 4.0),
                    Uniform::new("blur", 1.0f32),
                    Uniform::new("shadow_color", (c[0], c[1], c[2], c[3])),
                ];
                let e = PixelShaderElement::new(s.shadow.clone(), area, None, 1.0, uniforms, Kind::Unspecified);
                *cell = Some((area, e.clone()));
                e
            }
        }
    });
    Some(OutputElement::Shader(element))
}

/// A rounded rectangle filled with one colour (straight alpha), on an
/// output (`area` in its logical coordinates).
fn rounded_fill(shaders: &Option<Shaders>, area: Rectangle<i32, Logical>, corner: f32, color: [f32; 4]) -> Option<OutputElement> {
    let s = shaders.as_ref()?;
    let c = premul(color);
    let uniforms = vec![
        Uniform::new("shadow_rect", (0.0f32, 0.0f32, area.size.w as f32, area.size.h as f32)),
        Uniform::new("window_rect", (-100000.0f32, -100000.0f32, 1.0f32, 1.0f32)),
        Uniform::new("corner", corner),
        Uniform::new("blur", 1.0f32),
        Uniform::new("shadow_color", (c[0], c[1], c[2], c[3])),
    ];
    Some(OutputElement::Shader(PixelShaderElement::new(s.shadow.clone(), area, None, 1.0, uniforms, Kind::Unspecified)))
}

/// Alt+Tab's panel, front first: each card's title and picture over its
/// highlight (the picked one), then the panel and its shadow.
fn switcher_elements(
    renderer: &mut GlesRenderer,
    shaders: &Option<Shaders>,
    theme: &Theme,
    s: &crate::switcher::Switcher,
    output_size: Size<i32, Logical>,
    scale: Scale<f64>,
) -> Vec<OutputElement> {
    use crate::switcher::{CARD_PAD, THUMB, TITLE_ROW};
    let mut out = Vec::new();
    let (panel, cards) = s.layout(output_size);
    let palette = theme.mode.palette();
    for (i, (card, rect)) in s.cards.iter().zip(&cards).enumerate() {
        if let Some((_, buffer)) = &card.title {
            let loc = Point::<i32, Logical>::from((rect.loc.x + CARD_PAD, rect.loc.y + CARD_PAD)).to_f64().to_physical(scale);
            if let Ok(e) = MemoryRenderBufferRenderElement::from_buffer(renderer, loc, buffer, None, None, Some(Size::from((THUMB.0, TITLE_ROW))), Kind::Unspecified) {
                out.push(OutputElement::Memory(e));
            }
        }
        if let Some((texture, size, id)) = &card.picture {
            // Fitted in the picture area, centred, at its logical size.
            let logical = Size::<f64, Logical>::from((size.w as f64 / scale.x, size.h as f64 / scale.y));
            let x = rect.loc.x as f64 + CARD_PAD as f64 + (THUMB.0 as f64 - logical.w) / 2.0;
            let y = rect.loc.y as f64 + CARD_PAD as f64 + TITLE_ROW as f64 + (THUMB.1 as f64 - logical.h) / 2.0;
            let loc = Point::<f64, Logical>::from((x, y)).to_physical(scale);
            out.push(OutputElement::Texture(TextureRenderElement::from_static_texture(
                id.clone(),
                renderer.context_id(),
                loc,
                texture.clone(),
                1,
                Transform::Normal,
                None,
                None,
                Some(Size::from((logical.w.round() as i32, logical.h.round() as i32))),
                None,
                Kind::Unspecified,
            )));
        }
        let fill = if i == s.index {
            let a = palette.accent.fill;
            Some([a.r, a.g, a.b, 0.45])
        } else {
            None
        };
        if let Some(c) = fill {
            out.extend(rounded_fill(shaders, *rect, theme.corner_radius, c));
        }
    }
    let surface = palette.surface[1];
    out.extend(rounded_fill(shaders, panel, theme.corner_radius + 6.0, [surface.r, surface.g, surface.b, 0.88]));
    // A soft shadow round the panel.
    let shadow = Rectangle::new(panel.loc - Point::from((24, 16)), panel.size + Size::from((48, 48)));
    if let Some(s) = shaders.as_ref() {
        let c = premul(theme.shadow);
        let uniforms = vec![
            Uniform::new("shadow_rect", (24.0f32, 24.0f32, panel.size.w as f32, panel.size.h as f32)),
            Uniform::new("window_rect", (24.0f32, 16.0f32, panel.size.w as f32, panel.size.h as f32)),
            Uniform::new("corner", theme.corner_radius + 6.0),
            Uniform::new("blur", 24.0f32),
            Uniform::new("shadow_color", (c[0], c[1], c[2], c[3])),
        ];
        out.push(OutputElement::Shader(PixelShaderElement::new(s.shadow.clone(), shadow, None, 1.0, uniforms, Kind::Unspecified)));
    }
    out
}

/// The clear colour behind everything: Kindling's base surface.
pub fn clear_color(theme: &Theme) -> [f32; 4] {
    premul(theme.background)
}

#[allow(dead_code)]
fn _assert_gl(_: ffi::types::GLuint) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wallpaper_crop_covers_without_stretching() {
        let img = Size::from((3840, 2160));
        // Same shape: the whole image.
        let c = cover_crop(img, Size::from((1920, 1080)));
        assert!((c.size.w - 3840.0).abs() < 0.5 && (c.size.h - 2160.0).abs() < 0.5);
        // Taller screen: crop the sides.
        let c = cover_crop(img, Size::from((1920, 1200)));
        assert!((c.size.h - 2160.0).abs() < 0.5);
        assert!((c.size.w / c.size.h - 1.6).abs() < 1e-6);
        assert!(c.loc.x > 0.0);
        // Wider screen: crop top and bottom.
        let c = cover_crop(img, Size::from((3440, 1440)));
        assert!((c.size.w - 3840.0).abs() < 0.5);
        assert!(c.loc.y > 0.0);
    }

    #[test]
    fn wallpaper_sizes_come_from_file_names() {
        assert_eq!(size_from_name(Path::new("/x/contents/images/3840x2160.jpg")), Some((3840, 2160)));
        assert_eq!(size_from_name(Path::new("/x/screenshot.png")), None);
    }
}
