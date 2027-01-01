//! Background blur behind Kindling's glass panels (the bar, dock, menus).
//!
//! Kindling's glass is a translucent tint that "relies on compositor blur"
//! (tokens.rs). Panels opt in through their layer-shell namespace: anything
//! named `kindling-*` (or the test panels' `brasa-kindling-*`) is glass. Each
//! frame with such a panel on screen, the compositor:
//!
//! 1. draws everything below the panels (windows, wallpaper) into a texture,
//! 2. blurs it with a dual-Kawase filter (a few half-size steps down and back
//!    up: cheap, and smooth for large radii),
//! 3. draws the blurred texture under each glass panel, masked by the panel's
//!    own pixels (blur only where the panel draws glass, none in its transparent
//!    corners or around its shadow), as "liquid glass": saturated, toned into
//!    the material's brightness range (so the panel's light tint keeps text
//!    readable over a white window), bent near the edges like the rim of a
//!    thick lens, with light catching the edges that face up and left.
//!
//! Everything comes from Kindling's glass tokens. Software GPUs skip it, and
//! panels then use the heavier solid tint (they know from `KINDLING_GLASS`,
//! which the compositor sets only when it blurs).

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{surface::WaylandSurfaceRenderElement, Element, Id, Kind, RenderElement, UnderlyingStorage},
            gles::{ffi, GlesError, GlesFrame, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType},
            utils::{draw_render_elements, CommitCounter},
            Bind, Frame, Offscreen, Renderer, Texture,
        },
    },
    utils::{Buffer, Physical, Rectangle, Scale, Size, Transform},
};

use crate::theme::Rgba;

/// Blur strength for a panel, from Kindling's glass material.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// Blur radius in logical px (Kindling `Glass::blur`).
    pub radius: f32,
    /// Saturation of the blurred backdrop (Kindling `Glass::saturation`).
    pub saturation: f32,
    /// Backdrop brightness range, floor and ceiling (`Glass::backdrop`).
    pub backdrop: [f32; 2],
    /// Width of the bending band along the edges, logical px (`Glass::refraction`).
    pub refraction: f32,
    /// The rim light's colour and strength (`Glass::highlight`).
    pub highlight: [f32; 4],
}

/// Which panels are glass, and which material: decided by namespace.
pub fn glass_for_namespace(namespace: &str, mode: kindling::Mode) -> Option<Glass> {
    use kindling::Material;
    let name = namespace.strip_prefix("brasa-").unwrap_or(namespace);
    let rest = name.strip_prefix("kindling")?;
    let material = if rest.contains("dock") {
        Material::Clear
    } else if rest.contains("bar") || rest.contains("pill") {
        Material::Thin
    } else {
        Material::Regular
    };
    let g = mode.palette().glass(material);
    let h = g.highlight;
    Some(Glass { radius: g.blur, saturation: g.saturation, backdrop: g.backdrop, refraction: g.refraction, highlight: [h.r, h.g, h.b, h.a] })
}

const DOWN_SHADER: &str = r#"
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
uniform vec2 halfpixel;
uniform float offset;
void main() {
    vec2 o = halfpixel * offset;
    vec4 sum = texture2D(tex, v_coords) * 4.0;
    sum += texture2D(tex, v_coords - o);
    sum += texture2D(tex, v_coords + o);
    sum += texture2D(tex, v_coords + vec2(o.x, -o.y));
    sum += texture2D(tex, v_coords - vec2(o.x, -o.y));
    gl_FragColor = sum / 8.0 * alpha;
}
"#;

const UP_SHADER: &str = r#"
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
uniform vec2 halfpixel;
uniform float offset;
void main() {
    vec2 o = halfpixel * offset;
    vec4 sum = texture2D(tex, v_coords + vec2(-o.x * 2.0, 0.0));
    sum += texture2D(tex, v_coords + vec2(-o.x, o.y)) * 2.0;
    sum += texture2D(tex, v_coords + vec2(0.0, o.y * 2.0));
    sum += texture2D(tex, v_coords + vec2(o.x, o.y)) * 2.0;
    sum += texture2D(tex, v_coords + vec2(o.x * 2.0, 0.0));
    sum += texture2D(tex, v_coords + vec2(o.x, -o.y)) * 2.0;
    sum += texture2D(tex, v_coords + vec2(0.0, -o.y * 2.0));
    sum += texture2D(tex, v_coords + vec2(-o.x, -o.y)) * 2.0;
    gl_FragColor = sum / 12.0 * alpha;
}
"#;

/// Draws the blurred backdrop under a panel as liquid glass, masked by the
/// panel's alpha.
const MASK_SHADER: &str = r#"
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
uniform sampler2D mask;
// The panel's rectangle in framebuffer pixels; flip_y when the framebuffer
// runs bottom-up relative to the panel's buffer.
uniform vec4 mask_rect;
uniform float flip_y;
uniform float use_mask;
uniform float saturation;
// Backdrop brightness floor and ceiling.
uniform vec2 tone;
// Width of the bending band along the edges, in framebuffer pixels.
uniform float refraction;
// Rim light: colour, and strength in a.
uniform vec4 highlight;
// One framebuffer pixel in the backdrop texture's coordinates.
uniform vec2 tex_px;

// How much of the panel at uv is glass: liquid glass tints start at 20%
// alpha; the soft shadows around panels stay fainter, so they get none.
// Past the panel's buffer counts as more of the same, so glass that runs
// into the screen edge (the bar) gets no edge there.
float glass_at(vec2 uv) {
    return smoothstep(0.12, 0.18, texture2D(mask, clamp(uv, 0.0, 1.0)).a);
}

// Points into the glass, longer the closer an edge is within `d` pixels.
vec2 inward(vec2 uv, vec2 px, float d) {
    vec2 sx = vec2(px.x * d, 0.0);
    vec2 sy = vec2(0.0, px.y * d);
    return vec2(glass_at(uv + sx) - glass_at(uv - sx), glass_at(uv + sy) - glass_at(uv - sy));
}

vec3 backdrop(vec2 at) {
    vec3 c = texture2D(tex, at).rgb;
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = clamp(mix(vec3(luma), c, saturation), 0.0, 1.0);
    return tone.x + c * (tone.y - tone.x);
}

void main() {
    if (use_mask < 0.5) {
        gl_FragColor = vec4(backdrop(v_coords), 1.0) * alpha;
        return;
    }
    vec2 uv = (gl_FragCoord.xy - mask_rect.xy) / mask_rect.zw;
    if (flip_y > 0.5) { uv.y = 1.0 - uv.y; }
    float m = glass_at(uv);
    if (m < 0.003) {
        gl_FragColor = vec4(0.0);
        return;
    }
    vec2 px = 1.0 / mask_rect.zw;

    // The lens: within `refraction` pixels of an edge the backdrop is drawn
    // from further out, the more so the nearer the edge (three distances give
    // a smooth ramp), and red, green and blue bend slightly apart.
    vec2 wide = inward(uv, px, refraction) + inward(uv, px, refraction * 0.5) + inward(uv, px, refraction * 0.25);
    float edge = clamp(length(wide) / 3.0, 0.0, 1.0);
    vec2 out_dir = edge > 0.001 ? -normalize(wide) : vec2(0.0);
    if (flip_y > 0.5) { out_dir.y = -out_dir.y; }
    vec2 bend = out_dir * edge * edge * refraction * tex_px;
    vec3 c = vec3(backdrop(v_coords + bend * 1.06).r, backdrop(v_coords + bend).g, backdrop(v_coords + bend * 0.94).b);

    // Light catching the rim: on edges facing up, fading round the corners,
    // none on the sides and bottom (so it never reads as an outline).
    vec2 thin = inward(uv, px, 1.5);
    float rim = clamp(length(thin), 0.0, 1.0);
    if (rim > 0.001) {
        vec2 n = -normalize(thin);
        float facing = max(dot(n, normalize(vec2(-0.35, -1.0))), 0.0);
        c = mix(c, highlight.rgb, clamp(rim * facing * facing * highlight.a * 1.2, 0.0, 1.0));
    }
    gl_FragColor = vec4(c, 1.0) * m * alpha;
}
"#;

#[derive(Clone)]
pub struct BlurShaders {
    down: GlesTexProgram,
    up: GlesTexProgram,
    mask: GlesTexProgram,
}

impl BlurShaders {
    pub fn get(renderer: &mut GlesRenderer) -> Option<BlurShaders> {
        if let Some(s) = renderer.egl_context().user_data().get::<BlurShaders>() {
            return Some(s.clone());
        }
        let pass = [UniformName::new("halfpixel", UniformType::_2f), UniformName::new("offset", UniformType::_1f)];
        let compiled = (|| {
            Ok::<_, GlesError>(BlurShaders {
                down: renderer.compile_custom_texture_shader(DOWN_SHADER, &pass)?,
                up: renderer.compile_custom_texture_shader(UP_SHADER, &pass)?,
                mask: renderer.compile_custom_texture_shader(
                    MASK_SHADER,
                    &[
                        UniformName::new("mask", UniformType::_1i),
                        UniformName::new("mask_rect", UniformType::_4f),
                        UniformName::new("flip_y", UniformType::_1f),
                        UniformName::new("use_mask", UniformType::_1f),
                        UniformName::new("saturation", UniformType::_1f),
                        UniformName::new("tone", UniformType::_2f),
                        UniformName::new("refraction", UniformType::_1f),
                        UniformName::new("highlight", UniformType::_4f),
                        UniformName::new("tex_px", UniformType::_2f),
                    ],
                )?,
            })
        })();
        match compiled {
            Ok(s) => {
                renderer.egl_context().user_data().insert_if_missing(|| s.clone());
                Some(s)
            }
            Err(err) => {
                tracing::warn!("could not compile blur shaders ({err}); glass panels drawn without blur");
                None
            }
        }
    }
}

/// Number of half-size steps, and the sample offset per step, for a radius in
/// physical px. Dual-Kawase reaches roughly offset * 2^(steps+1).
pub fn passes_for(radius_px: f32) -> (usize, f32) {
    let r = radius_px.max(1.0);
    let steps = ((r / 3.0).log2().ceil() as i32).clamp(1, 5) as usize;
    let offset = (r / (1 << (steps + 1)) as f32 * 1.5).clamp(1.0, 4.0);
    (steps, offset)
}

/// Per-output textures, kept between frames.
#[derive(Default)]
pub struct OutputBlur {
    size: Size<i32, Physical>,
    /// levels[0] is full size (the backdrop), each next one half the size.
    levels: Vec<GlesTexture>,
    /// Stable identities for each panel's blur element, by surface.
    ids: std::collections::HashMap<smithay::reexports::wayland_server::backend::ObjectId, Id>,
    commit: CommitCounter,
    /// What changed below the panels since the last frame.
    damage: Option<OutputDamageTracker>,
    /// The areas the backdrop was last drawn for (the glass, with a margin).
    drawn: Vec<Rectangle<i32, Physical>>,
    scale: Option<Scale<f64>>,
}

fn clamp_texture(renderer: &mut GlesRenderer, tex: &GlesTexture) {
    let id = tex.tex_id();
    let _ = renderer.with_context(|gl| unsafe {
        gl.BindTexture(ffi::TEXTURE_2D, id);
        gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_S, ffi::CLAMP_TO_EDGE as i32);
        gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_WRAP_T, ffi::CLAMP_TO_EDGE as i32);
        gl.BindTexture(ffi::TEXTURE_2D, 0);
    });
}

impl OutputBlur {
    fn ensure(&mut self, renderer: &mut GlesRenderer, size: Size<i32, Physical>, steps: usize) -> Result<(), GlesError> {
        if self.size == size && self.levels.len() == steps + 1 {
            return Ok(());
        }
        self.levels.clear();
        self.drawn.clear();
        for i in 0..=steps {
            let s = Size::<i32, Buffer>::from(((size.w >> i).max(1), (size.h >> i).max(1)));
            let tex: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, s)?;
            clamp_texture(renderer, &tex);
            self.levels.push(tex);
        }
        self.size = size;
        Ok(())
    }

    /// Draw `below` (everything under the panels) and blur it. Returns the
    /// blurred texture (half the output size) to sample under each panel.
    ///
    /// Only `regions` (where glass is, with a margin for the blur's reach)
    /// are drawn, and only when something below changed there: otherwise the
    /// last texture is reused and the blur elements stay undamaged, so the
    /// panels aren't repainted. Before, every frame redrew every window into a
    /// full-screen texture and repainted the glass, roughly doubling the cost
    /// of a frame whenever the bar or dock was on screen (even for a pointer
    /// move or a window changing far from them).
    #[allow(clippy::too_many_arguments)]
    pub fn blur<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        shaders: &BlurShaders,
        size: Size<i32, Physical>,
        scale: Scale<f64>,
        below: &[E],
        clear: Rgba,
        radius_px: f32,
        regions: &[Rectangle<i32, Physical>],
    ) -> Result<GlesTexture, GlesError> {
        let (steps, offset) = passes_for(radius_px);
        self.ensure(renderer, size, steps)?;
        let full = Rectangle::from_size(size);
        let regions: Vec<_> = regions.iter().filter_map(|r| r.intersection(full)).collect();

        // What changed below since the last frame (None: nothing).
        if self.scale != Some(scale) || self.damage.is_none() {
            self.damage = Some(OutputDamageTracker::new(size, scale, Transform::Normal));
            self.scale = Some(scale);
            self.drawn.clear();
        }
        let tracker = self.damage.as_mut().unwrap();
        let changed = match tracker.damage_output(1, below) {
            Ok((Some(damage), _)) => damage.iter().any(|d| regions.iter().any(|r| r.overlaps(*d))),
            Ok((None, _)) => false,
            Err(_) => true,
        };
        if !changed && self.drawn == regions && !regions.is_empty() {
            return Ok(self.levels[1.min(steps)].clone());
        }
        self.commit.increment();

        // 1. The backdrop, where the glass is.
        {
            let mut target = renderer.bind(&mut self.levels[0])?;
            let mut frame = renderer.render(&mut target, size, Transform::Normal)?;
            frame.clear(clear.into(), &regions)?;
            draw_render_elements(&mut frame, scale, below, &regions)?;
            // Same GL context: later passes are ordered after this one.
            let _ = frame.finish()?;
        }
        self.drawn = regions;

        // 2. Down, then back up to level 1.
        for i in 1..=steps {
            let src = self.levels[i - 1].clone();
            self.pass(renderer, &src, i, &shaders.down, offset)?;
        }
        for i in (1..steps).rev() {
            let src = self.levels[i + 1].clone();
            self.pass(renderer, &src, i, &shaders.up, offset)?;
        }
        Ok(self.levels[1.min(steps)].clone())
    }

    fn pass(&mut self, renderer: &mut GlesRenderer, src: &GlesTexture, dst: usize, program: &GlesTexProgram, offset: f32) -> Result<(), GlesError> {
        let src_size = src.size();
        let dst_size = self.levels[dst].size();
        let dst_phys = Size::<i32, Physical>::from((dst_size.w, dst_size.h));
        let mut target = renderer.bind(&mut self.levels[dst])?;
        let mut frame = renderer.render(&mut target, dst_phys, Transform::Normal)?;
        let full = Rectangle::from_size(dst_phys);
        frame.render_texture_from_to(
            src,
            Rectangle::from_size(src_size.to_f64()),
            full,
            &[full],
            &[],
            Transform::Normal,
            1.0,
            Some(program),
            &[
                Uniform::new("halfpixel", (0.5 / src_size.w as f32, 0.5 / src_size.h as f32)),
                Uniform::new("offset", offset),
            ],
        )?;
        let _ = frame.finish()?;
        Ok(())
    }

    /// The element drawing the blur under one panel surface.
    pub fn element(
        &mut self,
        blurred: &GlesTexture,
        shaders: &BlurShaders,
        surface: &WaylandSurfaceRenderElement<GlesRenderer>,
        surface_id: smithay::reexports::wayland_server::backend::ObjectId,
        scale: Scale<f64>,
        glass: Glass,
    ) -> BlurElement {
        let geometry = surface.geometry(scale);
        let mask = match surface.texture() {
            smithay::backend::renderer::element::surface::WaylandSurfaceTexture::Texture(t) => Some(t.clone()),
            _ => None,
        };
        let id = self.ids.entry(surface_id).or_insert_with(Id::new).clone();
        // The blurred texture covers the whole output at a fraction of its size.
        let bs = blurred.size();
        let fx = bs.w as f64 / self.size.w.max(1) as f64;
        let fy = bs.h as f64 / self.size.h.max(1) as f64;
        let src = Rectangle::<f64, Buffer>::new(
            (geometry.loc.x as f64 * fx, geometry.loc.y as f64 * fy).into(),
            (geometry.size.w as f64 * fx, geometry.size.h as f64 * fy).into(),
        );
        BlurElement {
            id,
            commit: self.commit,
            geometry,
            src,
            texture: blurred.clone(),
            mask,
            program: shaders.mask.clone(),
            glass: Glass { refraction: glass.refraction * scale.x as f32, ..glass },
            output_size: self.size,
        }
    }

    /// Forget panels that are gone.
    pub fn retain(&mut self, alive: &[smithay::reexports::wayland_server::backend::ObjectId]) {
        self.ids.retain(|k, _| alive.contains(k));
    }
}

#[derive(Debug)]
pub struct BlurElement {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
    src: Rectangle<f64, Buffer>,
    texture: GlesTexture,
    mask: Option<GlesTexture>,
    program: GlesTexProgram,
    /// The material, with `refraction` in physical px.
    glass: Glass,
    output_size: Size<i32, Physical>,
}

impl Element for BlurElement {
    fn id(&self) -> &Id {
        &self.id
    }
    fn current_commit(&self) -> CommitCounter {
        // What is behind the panel may change any frame.
        self.commit
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.src
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }
    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

impl RenderElement<GlesRenderer> for BlurElement {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let transform = frame.transformation();
        let rect = transform.transform_rect_in(self.geometry, &self.output_size);
        let flip = matches!(transform, Transform::Flipped180 | Transform::_180);
        let mask_id = self.mask.as_ref().map(|m| m.tex_id());
        if let Some(id) = mask_id {
            frame.with_context(|gl| unsafe {
                gl.ActiveTexture(ffi::TEXTURE1);
                gl.BindTexture(ffi::TEXTURE_2D, id);
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
                gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
                gl.ActiveTexture(ffi::TEXTURE0);
            })?;
        }
        let result = frame.render_texture_from_to(
            &self.texture,
            src,
            dst,
            damage,
            &[],
            Transform::Normal,
            1.0,
            Some(&self.program),
            &[
                Uniform::new("mask", 1i32),
                Uniform::new("mask_rect", (rect.loc.x as f32, rect.loc.y as f32, rect.size.w as f32, rect.size.h as f32)),
                Uniform::new("flip_y", if flip { 1.0f32 } else { 0.0 }),
                Uniform::new("use_mask", if mask_id.is_some() { 1.0f32 } else { 0.0 }),
                Uniform::new("saturation", self.glass.saturation),
                Uniform::new("tone", (self.glass.backdrop[0], self.glass.backdrop[1])),
                Uniform::new("refraction", self.glass.refraction),
                Uniform::new("highlight", (self.glass.highlight[0], self.glass.highlight[1], self.glass.highlight[2], self.glass.highlight[3])),
                // The backdrop texture spans the whole output.
                Uniform::new("tex_px", (1.0 / self.output_size.w.max(1) as f32, 1.0 / self.output_size.h.max(1) as f32)),
            ],
        );
        if mask_id.is_some() {
            frame.with_context(|gl| unsafe {
                gl.ActiveTexture(ffi::TEXTURE1);
                gl.BindTexture(ffi::TEXTURE_2D, 0);
                gl.ActiveTexture(ffi::TEXTURE0);
            })?;
        }
        result
    }

    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kindling_panels_are_glass_others_are_not() {
        let dark = kindling::Mode::Dark;
        assert!(glass_for_namespace("kindling-bar", dark).is_some());
        assert!(glass_for_namespace("brasa-kindling-panel-test", dark).is_some());
        assert!(glass_for_namespace("waybar", dark).is_none());
        assert!(glass_for_namespace("", dark).is_none());
    }

    #[test]
    fn materials_follow_the_tokens() {
        let p = kindling::Mode::Dark.palette();
        let dock = glass_for_namespace("kindling-dock", kindling::Mode::Dark).unwrap();
        assert_eq!(dock.radius, p.glass(kindling::Material::Clear).blur);
        assert_eq!(dock.saturation, p.glass(kindling::Material::Clear).saturation);
        let menu = glass_for_namespace("kindling-menu", kindling::Mode::Dark).unwrap();
        assert_eq!(menu.radius, p.glass(kindling::Material::Regular).blur);
    }

    #[test]
    fn passes_reach_the_radius() {
        for r in [8.0f32, 24.0, 32.0, 48.0, 96.0] {
            let (steps, offset) = passes_for(r);
            let reach = offset * (1 << (steps + 1)) as f32;
            assert!(reach >= r * 0.9 && reach <= r * 3.0, "radius {r}: {steps} steps x {offset} reaches {reach}");
            assert!((1..=5).contains(&steps));
        }
    }
}
