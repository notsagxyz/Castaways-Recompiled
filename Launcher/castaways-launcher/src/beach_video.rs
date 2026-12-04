//! Plays the beach behind the launcher: a seamless loop recorded from our own beach shader (see
//! `background::record_loop`), stored as a small AV1 video and decoded on a background thread.
//! Running the 3D shader live took a large share of a mid-range GPU; showing the recorded loop
//! costs a texture upload per frame.

use std::ptr::NonNull;
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex};

use eframe::egui;
use eframe::egui_glow::{self, ShaderVersion};
use eframe::glow::{self, HasContext};
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib as dav1d;

/// The recorded loop (AV1 in an IVF file, 24 fps, BT.709 limited range).
static LOOP_IVF: &[u8] = include_bytes!("../ui/beach_loop.ivf");
pub const FPS: f32 = 24.0;

/// One decoded picture, 4:2:0, planes packed without padding.
struct Frame {
    width: usize,
    height: usize,
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
}

/// The frames of an IVF file, in order.
fn ivf_frames(file: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    if file.len() < 32 || &file[0..4] != b"DKIF" {
        return frames;
    }
    let mut at = u16::from_le_bytes([file[6], file[7]]) as usize;
    while at + 12 <= file.len() {
        let size = u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        at += 12;
        if at + size > file.len() {
            break;
        }
        frames.push(&file[at..at + size]);
        at += size;
    }
    frames
}

const EAGAIN: i32 = -11;

/// Decodes the loop over and over into `out`, which holds only a couple of frames, so the
/// thread waits whenever the launcher is not taking any (window in the background, beach
/// switched off). Ends when the launcher drops the receiving side.
fn decode_forever(out: SyncSender<Frame>) {
    let packets = ivf_frames(LOOP_IVF);
    if packets.is_empty() {
        return;
    }
    // SAFETY: the dav1d C API as rav1d exposes it: settings and context are only used here, every
    // picture is unreferenced after copying it out, and the context is closed before returning.
    unsafe {
        let mut settings = std::mem::MaybeUninit::<Dav1dSettings>::uninit();
        dav1d::dav1d_default_settings(NonNull::new_unchecked(settings.as_mut_ptr()));
        let mut settings = settings.assume_init();
        settings.n_threads = 2;
        settings.max_frame_delay = 1;
        let mut context: Option<Dav1dContext> = None;
        if dav1d::dav1d_open(Some(NonNull::from(&mut context)), Some(NonNull::from(&mut settings))).0 != 0 {
            return;
        }
        let mut alive = true;
        'outer: while alive {
            for packet in &packets {
                let mut data = Dav1dData::default();
                let buf = dav1d::dav1d_data_create(Some(NonNull::from(&mut data)), packet.len());
                if buf.is_null() {
                    break 'outer;
                }
                std::ptr::copy_nonoverlapping(packet.as_ptr(), buf, packet.len());
                while data.sz > 0 {
                    let sent = dav1d::dav1d_send_data(context.clone(), Some(NonNull::from(&mut data))).0;
                    if sent != 0 && sent != EAGAIN {
                        dav1d::dav1d_data_unref(Some(NonNull::from(&mut data)));
                        break 'outer;
                    }
                    if !take_pictures(&context, &out) {
                        alive = false;
                        break;
                    }
                }
                if !alive {
                    dav1d::dav1d_data_unref(Some(NonNull::from(&mut data)));
                    break 'outer;
                }
            }
            // Back to the first frame, a key frame, for the next round.
            while alive {
                let mut picture = Dav1dPicture::default();
                let got = dav1d::dav1d_get_picture(context.clone(), Some(NonNull::from(&mut picture))).0;
                if got != 0 {
                    break;
                }
                alive = send_picture(&mut picture, &out);
            }
            dav1d::dav1d_flush(context.clone().unwrap());
        }
        dav1d::dav1d_close(Some(NonNull::from(&mut context)));
    }
}

/// Hands every picture the decoder has ready to the launcher; false once the launcher is gone.
unsafe fn take_pictures(context: &Option<Dav1dContext>, out: &SyncSender<Frame>) -> bool {
    loop {
        let mut picture = Dav1dPicture::default();
        // SAFETY: see `decode_forever`.
        let got = unsafe { dav1d::dav1d_get_picture(context.clone(), Some(NonNull::from(&mut picture))).0 };
        if got != 0 {
            return true;
        }
        if !unsafe { send_picture(&mut picture, out) } {
            return false;
        }
    }
}

/// Copies an 8-bit 4:2:0 picture out of the decoder and releases it.
unsafe fn send_picture(picture: &mut Dav1dPicture, out: &SyncSender<Frame>) -> bool {
    let (w, h) = (picture.p.w as usize, picture.p.h as usize);
    let plane = |index: usize, width: usize, height: usize, stride: isize| -> Vec<u8> {
        let mut bytes = Vec::with_capacity(width * height);
        if let Some(base) = picture.data[index] {
            for row in 0..height {
                // SAFETY: dav1d's planes hold `height` rows of `stride` bytes, `width` used.
                let line = unsafe { std::slice::from_raw_parts((base.as_ptr() as *const u8).offset(row as isize * stride), width) };
                bytes.extend_from_slice(line);
            }
        }
        bytes
    };
    let ok = picture.p.bpc == 8 && picture.data.iter().all(Option::is_some);
    let frame = ok.then(|| {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        Frame {
            width: w,
            height: h,
            y: plane(0, w, h, picture.stride[0]),
            u: plane(1, cw, ch, picture.stride[1]),
            v: plane(2, cw, ch, picture.stride[1]),
        }
    });
    // SAFETY: the picture came from dav1d_get_picture and is not used after this.
    unsafe { dav1d::dav1d_picture_unref(Some(NonNull::from(&mut *picture))) };
    match frame {
        Some(frame) => out.send(frame).is_ok(),
        None => true,
    }
}

const VERTEX: &str = r#"
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = vec2(p.x, 1.0 - p.y);   // the video's first row is the top
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const FRAGMENT: &str = r#"
in vec2 v_uv;
out vec4 frag_color;
uniform sampler2D u_y;
uniform sampler2D u_u;
uniform sampler2D u_v;
uniform vec4 u_crop;   // the part of the video that covers the window: offset, size
void main() {
    vec2 uv = u_crop.xy + v_uv * u_crop.zw;
    float y = (texture(u_y, uv).r - 16.0 / 255.0) * (255.0 / 219.0);
    float cb = (texture(u_u, uv).r - 128.0 / 255.0) * (255.0 / 224.0);
    float cr = (texture(u_v, uv).r - 128.0 / 255.0) * (255.0 / 224.0);
    vec3 rgb = vec3(y + 1.5748 * cr, y - 0.1873 * cb - 0.4681 * cr, y + 1.8556 * cb);
    frag_color = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}
"#;

/// The GL side: three single-channel textures holding the frame on screen.
struct Gl {
    program: glow::Program,
    vertex_array: glow::VertexArray,
    planes: Option<([glow::Texture; 3], usize, usize)>,
}

pub struct BeachVideo {
    frames: Receiver<Frame>,
    /// A frame taken from the decoder that has not reached the GPU yet.
    pending: Arc<Mutex<Option<Frame>>>,
    gl: Arc<Mutex<Gl>>,
    /// Time not yet spent on frames, so playback keeps 24 fps whatever the repaint rate.
    behind: f32,
    showing: bool,
}

impl BeachVideo {
    /// None when the OpenGL context is too old; the window then keeps a plain fill.
    pub fn new(gl: &glow::Context) -> Option<BeachVideo> {
        let version = ShaderVersion::get(gl);
        if !version.is_new_shader_interface() {
            return None;
        }
        let precision = if version.is_embedded() { "precision mediump float;\n" } else { "" };
        // SAFETY: plain OpenGL calls on the context eframe gave us, on its thread.
        let (program, vertex_array) = unsafe {
            let program = gl.create_program().ok()?;
            let mut shaders = Vec::new();
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let shader = gl.create_shader(kind).ok()?;
                gl.shader_source(shader, &format!("{}{precision}{source}", version.version_declaration()));
                gl.compile_shader(shader);
                if !gl.get_shader_compile_status(shader) {
                    eprintln!("beach shader: {}", gl.get_shader_info_log(shader));
                    return None;
                }
                gl.attach_shader(program, shader);
                shaders.push(shader);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                eprintln!("beach shader: {}", gl.get_program_info_log(program));
                return None;
            }
            for shader in shaders {
                gl.detach_shader(program, shader);
                gl.delete_shader(shader);
            }
            (program, gl.create_vertex_array().ok()?)
        };
        let (send, frames) = sync_channel(2);
        std::thread::Builder::new().name("beach".into()).spawn(move || decode_forever(send)).ok()?;
        Some(BeachVideo {
            frames,
            pending: Arc::new(Mutex::new(None)),
            gl: Arc::new(Mutex::new(Gl { program, vertex_array, planes: None })),
            behind: 0.0,
            showing: false,
        })
    }

    /// Moves the loop on by `dt` seconds (0 keeps it still). Returns false until the first frame
    /// is in, so the caller keeps repainting until there is something to show.
    pub fn advance(&mut self, dt: f32) -> bool {
        if !self.showing {
            match self.frames.try_recv() {
                Ok(frame) => {
                    *self.pending.lock().unwrap() = Some(frame);
                    self.showing = true;
                }
                Err(_) => return false,
            }
            return true;
        }
        self.behind = (self.behind + dt.clamp(0.0, 0.25)).min(0.25);
        while self.behind >= 1.0 / FPS {
            match self.frames.try_recv() {
                Ok(frame) => {
                    *self.pending.lock().unwrap() = Some(frame);
                    self.behind -= 1.0 / FPS;
                }
                // The decoder is behind: show this frame a little longer.
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        true
    }

    /// Paints the current frame over `rect`, cropped to fill it.
    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect) {
        let pending = self.pending.clone();
        let gl_state = self.gl.clone();
        let callback = egui_glow::CallbackFn::new(move |info, glow_painter| {
            let gl = glow_painter.gl();
            let mut state = gl_state.lock().unwrap();
            if let Some(frame) = pending.lock().unwrap().take() {
                upload(gl, &mut state, &frame);
            }
            let Some((planes, w, h)) = state.planes else { return };
            let viewport = info.viewport_in_pixels();
            // Fill the window, cutting what sticks out on the longer side.
            let (vw, vh) = (viewport.width_px.max(1) as f32, viewport.height_px.max(1) as f32);
            let (video, window) = (w as f32 / h as f32, vw / vh);
            let crop = if window > video {
                let height = video / window;
                [0.0, (1.0 - height) * 0.5, 1.0, height]
            } else {
                let width = window / video;
                [(1.0 - width) * 0.5, 0.0, width, 1.0]
            };
            // SAFETY: plain OpenGL calls on eframe's context; egui_glow restores its own state.
            unsafe {
                gl.use_program(Some(state.program));
                for (unit, (texture, name)) in planes.iter().zip(["u_y", "u_u", "u_v"]).enumerate() {
                    gl.active_texture(glow::TEXTURE0 + unit as u32);
                    gl.bind_texture(glow::TEXTURE_2D, Some(*texture));
                    gl.uniform_1_i32(gl.get_uniform_location(state.program, name).as_ref(), unit as i32);
                }
                gl.uniform_4_f32(gl.get_uniform_location(state.program, "u_crop").as_ref(), crop[0], crop[1], crop[2], crop[3]);
                gl.bind_vertex_array(Some(state.vertex_array));
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.active_texture(glow::TEXTURE0);
            }
        });
        painter.add(egui::PaintCallback { rect, callback: Arc::new(callback) });
    }
}

fn upload(gl: &glow::Context, state: &mut Gl, frame: &Frame) {
    let (cw, ch) = (frame.width.div_ceil(2), frame.height.div_ceil(2));
    let sizes = [(frame.width, frame.height), (cw, ch), (cw, ch)];
    let data = [&frame.y, &frame.u, &frame.v];
    // SAFETY: plain OpenGL calls on eframe's context, on its thread.
    unsafe {
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        let fresh = !matches!(state.planes, Some((_, w, h)) if w == frame.width && h == frame.height);
        if fresh {
            if let Some((old, _, _)) = state.planes.take() {
                for texture in old {
                    gl.delete_texture(texture);
                }
            }
            let mut textures = Vec::new();
            for ((w, h), bytes) in sizes.iter().zip(data) {
                let Ok(texture) = gl.create_texture() else { return };
                gl.bind_texture(glow::TEXTURE_2D, Some(texture));
                for (key, value) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, key, value as i32);
                }
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::R8 as i32, *w as i32, *h as i32, 0, glow::RED, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(bytes)));
                textures.push(texture);
            }
            state.planes = Some(([textures[0], textures[1], textures[2]], frame.width, frame.height));
        } else if let Some((textures, _, _)) = state.planes {
            for ((texture, (w, h)), bytes) in textures.iter().zip(sizes).zip(data) {
                gl.bind_texture(glow::TEXTURE_2D, Some(*texture));
                gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, w as i32, h as i32, glow::RED, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(bytes)));
            }
        }
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The embedded loop decodes to full frames, fast enough to play (run with --release
    /// --nocapture to see the time per frame).
    #[test]
    fn loop_decodes() {
        let frames = ivf_frames(LOOP_IVF).len();
        assert!(frames > 0);
        let (send, receive) = sync_channel(2);
        std::thread::spawn(move || decode_forever(send));
        let start = std::time::Instant::now();
        for _ in 0..frames {
            let frame = receive.recv().expect("decoder stopped");
            assert_eq!(frame.y.len(), frame.width * frame.height);
            assert_eq!(frame.u.len(), frame.width.div_ceil(2) * frame.height.div_ceil(2));
        }
        let per_frame = start.elapsed().as_secs_f64() * 1000.0 / frames as f64;
        println!("{frames} frames, {per_frame:.2} ms each");
    }
}
