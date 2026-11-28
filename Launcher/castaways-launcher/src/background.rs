//! The animated beach behind the launcher, seen from the sand looking out to sea: sand in the
//! foreground, surf washing up and back, the sea with sun glitter out to the horizon, and sky.
//! Drawn by our own GLSL shader over the whole window (no game art: the launcher is distributed,
//! so nothing from the game may be in it).

use std::sync::Arc;

use eframe::egui;
use eframe::egui_glow::{self, ShaderVersion};
use eframe::glow::{self, HasContext};

const VERTEX: &str = r#"
out vec2 v_uv;
void main() {
    // One triangle that covers the screen.
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAGMENT: &str = r#"
in vec2 v_uv;
out vec4 frag_color;
uniform float u_time;
uniform vec2 u_size;     // window size in pixels
uniform vec2 u_origin;   // where the window's bottom-left pixel is in the viewport

// A beach seen from the sand at eye height, looking out to sea: every pixel's ray is followed to
// the ground plane, so sand, surf and sea all shrink with distance up to the horizon.

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

float noise(vec2 p) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}

// Ridged sine layers: bright, thin, slowly moving lines like light on a shallow sea floor.
float ripples(vec2 p, float t) {
    float v = sin(p.x * 1.7 + t * 0.9 + 1.5 * sin(p.y * 1.3 + t * 0.7));
    v += sin(p.y * 2.1 - t * 0.8 + 1.7 * sin(p.x * 1.1 - t * 0.5));
    v += sin((p.x + p.y) * 1.3 + t * 0.6 + 1.2 * sin(p.x * 0.7 + t));
    return pow(1.0 - abs(v / 3.0), 7.0);
}

vec3 sky(vec3 rd, vec3 sun) {
    float up = max(rd.y, 0.0);
    vec3 c = mix(vec3(0.78, 0.90, 0.96), vec3(0.22, 0.52, 0.86), pow(up, 0.55));
    float s = max(dot(rd, sun), 0.0);
    c += vec3(1.0, 0.92, 0.70) * (pow(s, 12.0) * 0.35 + pow(s, 400.0) * 2.0);
    // Soft clouds drifting along.
    if (rd.y > 0.0) {
        vec2 q = rd.xz / (rd.y + 0.12) * 1.4 + vec2(u_time * 0.02, 0.0);
        float cloud = noise(q) * 0.6 + noise(q * 2.1) * 0.3 + noise(q * 4.3) * 0.1;
        c = mix(c, vec3(1.0), smoothstep(0.55, 0.85, cloud) * 0.7 * smoothstep(0.0, 0.15, rd.y));
    }
    return c;
}

void main() {
    vec2 frag = gl_FragCoord.xy - u_origin;
    vec2 uv = (frag - 0.5 * u_size) / u_size.y;   // centred, y up
    float t = u_time;

    vec3 ro = vec3(0.0, 1.7, 0.0);                 // eyes 1.7 m above the sand
    vec3 rd = normalize(vec3(uv.x, uv.y - 0.14, 1.25)); // looking out to sea, slightly down
    vec3 sun = normalize(vec3(0.35, 0.28, 1.0));

    vec3 color;
    if (rd.y >= -0.0005) {
        color = sky(rd, sun);
    } else {
        float dist = -ro.y / rd.y;
        vec2 p = (ro + rd * dist).xz;              // x across the beach, y out to sea

        // The waterline washes up the sand and back.
        float wash = 0.9 * sin(t * 0.55) + 0.35 * sin(t * 0.9 + 1.7);
        float shore = 4.6 + 0.6 * sin(p.x * 0.22 + 0.5) + 0.3 * sin(p.x * 0.7 - t * 0.3) + wash;

        if (p.y < shore) {
            // Sand: darker where the last wave wet it, with grain that fades with distance.
            vec3 dry = vec3(0.93, 0.82, 0.60);
            vec3 wet = vec3(0.70, 0.55, 0.36);
            float wetLine = 4.6 + 0.6 * sin(p.x * 0.22 + 0.5) + 1.25;   // the highest wash
            color = mix(dry, wet, smoothstep(wetLine - 2.2, wetLine - 0.2, p.y));
            float grain = noise(p * 18.0) * 0.5 + noise(p * 5.0) * 0.5;
            color *= 0.92 + 0.12 * grain * exp(-dist * 0.08);
            // A shine of water left on the sand just behind the wave.
            float film = smoothstep(1.2, 0.0, shore - p.y) * 0.35;
            color = mix(color, vec3(0.80, 0.88, 0.90), film);
            // Lace of foam the wave leaves behind.
            float lace = smoothstep(0.55, 0.75, noise(p * vec2(1.3, 3.0) + vec2(0.0, t * 0.2)));
            color = mix(color, vec3(1.0), lace * smoothstep(0.9, 0.0, shore - p.y) * 0.6);
        } else {
            // The water of the first version (turquoise with bright light ripples), now laid on
            // the ground plane so the ripples shrink towards the horizon.
            float depth = p.y - shore;
            vec3 shallow = vec3(0.20, 0.72, 0.78);
            vec3 mid = vec3(0.07, 0.45, 0.66);
            vec3 deep = vec3(0.03, 0.22, 0.40);
            color = mix(shallow, mid, smoothstep(0.0, 6.0, depth));
            color = mix(color, deep, smoothstep(6.0, 70.0, depth));
            vec2 q = p * 0.55;
            float light = ripples(q * 1.6, t * 0.55) * 0.75 + ripples(q * 2.9 + 3.7, t * 0.75) * 0.45;
            color += vec3(0.75, 0.95, 1.0) * light * exp(-dist * 0.035);
            // A little sun glitter far out.
            float glint = noise(p * vec2(0.6, 0.25) + vec2(t * 0.4, 0.0));
            color += vec3(1.0, 0.95, 0.8) * smoothstep(0.78, 0.95, glint) * 0.5 * smoothstep(8.0, 40.0, dist) * max(1.0 - abs(rd.x - sun.x) * 2.5, 0.0);
            // Foam where the wave reaches the sand, broken up so it is not a clean line, and a
            // second line of surf a little further out.
            float breakup = 0.55 + 0.45 * noise(vec2(p.x * 1.2, t * 0.6));
            float foam = smoothstep(0.6, 0.0, depth) * breakup;
            float crest = 1.8 + 0.5 * sin(t * 0.55 + 1.2);
            foam += smoothstep(0.35, 0.0, abs(depth - crest)) * (0.35 + 0.5 * noise(vec2(p.x * 0.9, t))) * 0.7;
            color = mix(color, vec3(0.98, 0.99, 1.0), clamp(foam, 0.0, 1.0));
        }
        // Haze towards the horizon.
        color = mix(color, vec3(0.76, 0.88, 0.95), 1.0 - exp(-dist * 0.012));
    }

    // A soft darkening at the corners keeps the panels readable.
    vec2 c = frag / u_size - 0.5;
    color *= 1.0 - 0.25 * dot(c, c);
    frag_color = vec4(pow(color, vec3(0.95)), 1.0);
}
"#;

pub struct SeaBackground {
    program: glow::Program,
    vertex_array: glow::VertexArray,
}

impl SeaBackground {
    /// None when the OpenGL context is too old for the shader; the window then keeps a plain fill.
    pub fn new(gl: &glow::Context) -> Option<SeaBackground> {
        let version = ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return None;
        }
        let precision = if version.is_embedded() { "precision mediump float;\n" } else { "" };
        // SAFETY: plain OpenGL calls on the context eframe gave us, on its thread.
        unsafe {
            let program = gl.create_program().ok()?;
            let mut shaders = Vec::new();
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let shader = gl.create_shader(kind).ok()?;
                let source = format!("{}{precision}{source}", version.version_declaration());
                gl.shader_source(shader, &source);
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    eprintln!("sea shader: {}", gl.get_shader_info_log(shader));
                    return None;
                }
                gl.attach_shader(program, shader);
                shaders.push(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                eprintln!("sea shader: {}", gl.get_program_info_log(program));
                return None;
            }
            for shader in shaders {
                gl.detach_shader(program, shader);
                gl.delete_shader(shader);
            }
            let vertex_array = gl.create_vertex_array().ok()?;
            Some(SeaBackground { program, vertex_array })
        }
    }

    fn draw(&self, gl: &glow::Context, info: &egui::PaintCallbackInfo, time: f32) {
        let viewport = info.viewport_in_pixels();
        // SAFETY: as above; egui_glow restores its own state after the callback.
        unsafe {
            gl.use_program(Some(self.program));
            gl.uniform_1_f32(gl.get_uniform_location(self.program, "u_time").as_ref(), time);
            gl.uniform_2_f32(
                gl.get_uniform_location(self.program, "u_size").as_ref(),
                viewport.width_px as f32,
                viewport.height_px as f32,
            );
            gl.uniform_2_f32(
                gl.get_uniform_location(self.program, "u_origin").as_ref(),
                viewport.left_px as f32,
                viewport.from_bottom_px as f32,
            );
            gl.bind_vertex_array(Some(self.vertex_array));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

/// Paints the beach over `rect` (normally the whole window).
pub fn paint(painter: &egui::Painter, rect: egui::Rect, sea: &Arc<SeaBackground>, time: f32) {
    let sea = sea.clone();
    let callback = egui_glow::CallbackFn::new(move |info, glow_painter| {
        sea.draw(glow_painter.gl(), &info, time);
    });
    painter.add(egui::PaintCallback { rect, callback: Arc::new(callback) });
}
