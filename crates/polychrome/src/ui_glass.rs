//! "Liquid glass" panels, after rdev/liquid-glass-react: the pixels behind a
//! rounded rectangle are blurred, saturated and bent along the rim (the edge
//! acts like a lens), then a bright specular rim is added. egui paints in
//! order, so a glass shape sees everything painted before it in the frame.
//!
//! Implemented as an egui_glow paint callback: copy the framebuffer region
//! behind the panel into a texture, build its mipmaps (cheap wide blur) and
//! draw a quad with a rounded-rect SDF shader. If the GL context is too old
//! for the shader, panels fall back to a plain translucent fill.

use eframe::egui::{self, Color32, CornerRadius, Rect, Shape, Stroke, StrokeKind};
use eframe::egui_glow;
use eframe::glow::{self, HasContext};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// 0 = not tried yet, 1 = shader works, 2 = unavailable (use the fallback).
static STATE: AtomicU8 = AtomicU8::new(0);

struct Gl {
    program: glow::Program,
    vao: glow::VertexArray,
    tex: glow::Texture,
    /// Allocated size of `tex` (the window's, in pixels).
    size: (i32, i32),
    u_tsize: Option<glow::UniformLocation>,
    u_rect: Option<glow::UniformLocation>,
    u_copy: Option<glow::UniformLocation>,
    u_tint: Option<glow::UniformLocation>,
    u_params: Option<glow::UniformLocation>,
    u_tex: Option<glow::UniformLocation>,
}

// glow handles are plain ids; they are only touched on the GL thread.
unsafe impl Send for Gl {}

static GL: Mutex<Option<Gl>> = Mutex::new(None);

const VERT: &str = r#"
out vec2 v_pos;
void main() {
    vec2 p = vec2(float(gl_VertexID & 1), float((gl_VertexID >> 1) & 1));
    v_pos = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAG: &str = r#"
in vec2 v_pos;
out vec4 o_color;
uniform sampler2D u_tex;
uniform vec4 u_rect;   // centre x, centre y, half w, half h (window px, bottom-left origin)
uniform vec4 u_copy;   // copied region: x, y, w, h (window px, same place in the texture)
uniform vec2 u_tsize;  // texture size (the window's)
uniform vec4 u_tint;   // premultiplied-free rgb + strength
uniform vec4 u_params; // radius px, refraction px, blur lod, pixels per point

float sdRound(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

vec3 sampleAt(vec2 frag, float lod) {
    vec2 q = clamp(frag, u_copy.xy + 1.0, u_copy.xy + u_copy.zw - 1.0);
    return textureLod(u_tex, q / u_tsize, lod).rgb;
}

void main() {
    vec2 frag = gl_FragCoord.xy;
    vec2 p = frag - u_rect.xy;
    float r = min(u_params.x, min(u_rect.z, u_rect.w));
    float d = sdRound(p, u_rect.zw, r);
    float aa = clamp(0.5 - d, 0.0, 1.0);
    if (aa <= 0.0) discard;

    // Outward normal from the SDF gradient.
    float e = 1.0;
    vec2 n = normalize(vec2(
        sdRound(p + vec2(e, 0.0), u_rect.zw, r) - sdRound(p - vec2(e, 0.0), u_rect.zw, r),
        sdRound(p + vec2(0.0, e), u_rect.zw, r) - sdRound(p - vec2(0.0, e), u_rect.zw, r)) + 1e-5);

    // Lens rim: inside a band near the edge, pull samples inwards
    // (convex edge), strongest right at the border.
    float band = max(14.0 * u_params.w, r * 0.9);
    float edge = clamp(1.0 + d / band, 0.0, 1.0);
    float bend = edge * edge * edge;
    vec2 off = -n * bend * u_params.y;

    float lod = u_params.z;
    // Slight chromatic split along the rim.
    float ca = bend * 2.5 * u_params.w;
    vec3 col;
    col.r = sampleAt(frag + off + n * ca, lod).r;
    col.g = sampleAt(frag + off, lod).g;
    col.b = sampleAt(frag + off - n * ca, lod).b;
    // A few extra taps smooth out mip blockiness.
    vec2 s = vec2(3.0 * u_params.w);
    col = col * 0.4
        + sampleAt(frag + off + vec2( s.x,  s.y), lod) * 0.15
        + sampleAt(frag + off + vec2(-s.x,  s.y), lod) * 0.15
        + sampleAt(frag + off + vec2( s.x, -s.y), lod) * 0.15
        + sampleAt(frag + off + vec2(-s.x, -s.y), lod) * 0.15;

    // Vibrancy, then darken toward the tint so text stays readable.
    float l = dot(col, vec3(0.299, 0.587, 0.114));
    col = mix(vec3(l), col, 1.45);
    col = mix(col, u_tint.rgb, u_tint.a);

    // Specular rim, lit from the top-left; a fainter one bottom-right.
    vec2 light = normalize(vec2(-0.6, 0.8));
    float rim = smoothstep(-2.2 * u_params.w, 0.0, d);
    float spec = max(dot(n, light), 0.0);
    float back = max(dot(n, -light), 0.0);
    col += rim * (0.28 * spec + 0.10 * back + 0.05);
    // Soft inner sheen near the top.
    float top = clamp((p.y / u_rect.w), 0.0, 1.0);
    col += 0.035 * top * top;

    o_color = vec4(clamp(col, 0.0, 1.0) * aa, aa);
}
"#;

const MAX_LEVEL: i32 = 3;

unsafe fn compile(gl: &glow::Context) -> Result<Gl, String> {
    let ver = egui_glow::ShaderVersion::get(gl);
    let header = match ver {
        egui_glow::ShaderVersion::Gl140 => "#version 140\n",
        egui_glow::ShaderVersion::Es300 => "#version 300 es\nprecision highp float;\n",
        _ => return Err(format!("{ver:?} is too old")),
    };
    let program = gl.create_program()?;
    let mut shaders = Vec::new();
    for (kind, src) in [(glow::VERTEX_SHADER, VERT), (glow::FRAGMENT_SHADER, FRAG)] {
        let sh = gl.create_shader(kind)?;
        gl.shader_source(sh, &format!("{header}{src}"));
        gl.compile_shader(sh);
        if !gl.get_shader_compile_status(sh) {
            return Err(gl.get_shader_info_log(sh));
        }
        gl.attach_shader(program, sh);
        shaders.push(sh);
    }
    gl.link_program(program);
    if !gl.get_program_link_status(program) {
        return Err(gl.get_program_info_log(program));
    }
    for sh in shaders {
        gl.detach_shader(program, sh);
        gl.delete_shader(sh);
    }
    let vao = gl.create_vertex_array()?;
    let tex = gl.create_texture()?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
    // The blur samples mip level 2 at most; fewer levels are cheaper to build.
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAX_LEVEL, MAX_LEVEL);
    Ok(Gl {
        u_rect: gl.get_uniform_location(program, "u_rect"),
        u_copy: gl.get_uniform_location(program, "u_copy"),
        u_tint: gl.get_uniform_location(program, "u_tint"),
        u_params: gl.get_uniform_location(program, "u_params"),
        u_tex: gl.get_uniform_location(program, "u_tex"),
        u_tsize: gl.get_uniform_location(program, "u_tsize"),
        size: (0, 0),
        program,
        vao,
        tex,
    })
}

/// How a glass panel looks.
#[derive(Clone, Copy)]
pub struct Glass {
    pub radius: f32,
    /// Darkening colour and how much of it (0..1).
    pub tint: Color32,
    pub tint_amount: f32,
    /// Rim refraction in points.
    pub refraction: f32,
    /// Mip level to sample: ~2.5 frosted, ~4 very frosted.
    pub blur: f32,
}

impl Glass {
    pub fn panel(radius: f32) -> Glass {
        Glass {
            radius,
            tint: Color32::from_rgb(0x10, 0x12, 0x18),
            tint_amount: 0.22,
            refraction: 22.0,
            blur: 1.1,
        }
    }
    pub fn card(radius: f32) -> Glass {
        Glass {
            tint_amount: 0.16,
            refraction: 12.0,
            blur: 0.8,
            ..Glass::panel(radius)
        }
    }
}

/// The shape for a glass panel over `rect`. Use as the first shape of a
/// container (or through a placeholder from `Painter::add(Shape::Noop)`).
pub fn shape(rect: Rect, g: Glass) -> Shape {
    let fallback = || {
        Shape::Vec(vec![
            Shape::rect_filled(rect, g.radius, Color32::from_rgba_unmultiplied(0x1B, 0x1E, 0x25, 230)),
            Shape::rect_stroke(rect, g.radius, Stroke::new(1.0_f32, Color32::from_white_alpha(22)), StrokeKind::Inside),
        ])
    };
    if STATE.load(Ordering::Relaxed) == 2 || rect.width() < 2.0 || rect.height() < 2.0 {
        return fallback();
    }
    let cb = egui_glow::CallbackFn::new(move |info, painter| {
        let gl: &Arc<glow::Context> = painter.gl();
        let mut slot = GL.lock().unwrap();
        if slot.is_none() {
            if STATE.load(Ordering::Relaxed) != 0 {
                return;
            }
            match unsafe { compile(gl) } {
                Ok(g) => {
                    *slot = Some(g);
                    STATE.store(1, Ordering::Relaxed);
                }
                Err(e) => {
                    log::warn!("liquid glass unavailable: {e}");
                    STATE.store(2, Ordering::Relaxed);
                    return;
                }
            }
        }
        let s = slot.as_mut().unwrap();
        let vp = info.viewport_in_pixels();
        let [sw, sh] = info.screen_size_px;
        let ppp = info.pixels_per_point;
        // Copy the panel's area plus a margin for the rim refraction and blur.
        let m = ((g.refraction + 24.0) * ppp) as i32;
        let x0 = (vp.left_px - m).max(0);
        let y0 = (vp.from_bottom_px - m).max(0);
        let x1 = (vp.left_px + vp.width_px + m).min(sw as i32);
        let y1 = (vp.from_bottom_px + vp.height_px + m).min(sh as i32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (cw, ch) = (x1 - x0, y1 - y0);
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(s.tex));
            // One window-sized texture, allocated once: each panel copies its
            // region into the same place in it (reallocating per panel per
            // frame cost most of a CPU core in the driver).
            let (tw, th) = (sw as i32, sh as i32);
            if s.size != (tw, th) {
                for lvl in 0..=MAX_LEVEL {
                    gl.tex_image_2d(glow::TEXTURE_2D, lvl, glow::RGBA8 as i32, (tw >> lvl).max(1), (th >> lvl).max(1), 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                }
                s.size = (tw, th);
            }
            gl.copy_tex_sub_image_2d(glow::TEXTURE_2D, 0, x0, y0, x0, y0, cw, ch);
            gl.generate_mipmap(glow::TEXTURE_2D);
            gl.use_program(Some(s.program));
            gl.bind_vertex_array(Some(s.vao));
            gl.uniform_1_i32(s.u_tex.as_ref(), 0);
            gl.uniform_2_f32(s.u_tsize.as_ref(), tw as f32, th as f32);
            let hw = vp.width_px as f32 / 2.0;
            let hh = vp.height_px as f32 / 2.0;
            gl.uniform_4_f32(s.u_rect.as_ref(), vp.left_px as f32 + hw, vp.from_bottom_px as f32 + hh, hw, hh);
            gl.uniform_4_f32(s.u_copy.as_ref(), x0 as f32, y0 as f32, cw as f32, ch as f32);
            let [r, gg, b, _] = g.tint.to_normalized_gamma_f32();
            gl.uniform_4_f32(s.u_tint.as_ref(), r, gg, b, g.tint_amount);
            gl.uniform_4_f32(s.u_params.as_ref(), g.radius * ppp, g.refraction * ppp, g.blur + (ppp - 1.0).max(0.0), ppp);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
        }
    });
    Shape::Callback(egui::PaintCallback {
        rect,
        callback: Arc::new(cb),
    })
}

/// Paint a glass panel behind content shown by `add`, sized to that content
/// plus `margin`.
pub fn frame<R>(
    ui: &mut egui::Ui,
    g: Glass,
    margin: impl Into<egui::Margin>,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let slot = ui.painter().add(Shape::Noop);
    let r = egui::Frame::new()
        .inner_margin(margin)
        .corner_radius(CornerRadius::same(g.radius as u8))
        .show(ui, add);
    ui.painter().set(slot, shape(r.response.rect, g));
    r
}
