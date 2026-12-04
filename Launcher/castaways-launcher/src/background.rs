//! The animated beach behind the launcher, seen from the sand looking out to sea: sand in the
//! foreground, surf washing up and back, the sea with sun glitter out to the horizon, and sky.
//! Our own GLSL shader (no game art: the launcher is distributed, so nothing from the game may be
//! in it). The launcher does not run it: it is too heavy for weak GPUs, so it is recorded once as
//! a seamless loop (`CASTAWAYS_RECORD_BEACH`, see `record_loop`) and `beach_video` plays that.

use eframe::egui_glow::ShaderVersion;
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
uniform float u_scale;   // pixels per output pixel (2 when recording supersampled)

// A beach seen from the sand at eye height, looking out to sea: every pixel's ray is followed to
// the ground plane, so sand, surf and sea all shrink with distance up to the horizon.

// Everything moves in whole cycles of LOOP seconds, so the beach can be recorded once as a
// seamless loop (see recorder.rs). Speeds are written as whole numbers of cycles per loop (W).
const float PI = 3.14159265;
const float LOOP = 20.0;
const float W = 2.0 * PI / LOOP;

float hash(vec2 p) {
    p = fract(p * vec2(123.34, 456.21));
    p += dot(p, p + 45.32);
    return fract(p.x * p.y);
}

// Value noise that repeats every `period` cells, so noise scrolled by a whole number of cells per
// loop comes back to where it started.
float noiseP(vec2 p, vec2 period) {
    vec2 i = floor(p);
    vec2 f = fract(p);
    f = f * f * (3.0 - 2.0 * f);
    vec2 j = mod(i + 1.0, period);
    i = mod(i, period);
    return mix(mix(hash(i), hash(vec2(j.x, i.y)), f.x), mix(hash(vec2(i.x, j.y)), hash(j), f.x), f.y);
}

float noise(vec2 p) { return noiseP(p, vec2(1.0e4)); }

// Ridged sine layers: bright, thin, slowly moving lines like light on a shallow sea floor.
float ripples(vec2 p, float t, vec3 a, vec3 b) {
    float v = sin(p.x * 1.7 + t * a.x + 1.5 * sin(p.y * 1.3 + t * b.x));
    v += sin(p.y * 2.1 - t * a.y + 1.7 * sin(p.x * 1.1 - t * b.y));
    v += sin((p.x + p.y) * 1.3 + t * a.z + 1.2 * sin(p.x * 0.7 + t * b.z));
    return pow(1.0 - abs(v / 3.0), 7.0);
}

vec3 sky(vec3 rd, vec3 sun) {
    float up = max(rd.y, 0.0);
    vec3 c = mix(vec3(0.78, 0.90, 0.96), vec3(0.22, 0.52, 0.86), pow(up, 0.55));
    float s = max(dot(rd, sun), 0.0);
    c += vec3(1.0, 0.92, 0.70) * (pow(s, 12.0) * 0.35 + pow(s, 400.0) * 2.0);
    // Soft clouds drifting along.
    if (rd.y > 0.0) {
        // Two copies a loop's drift apart, cross-faded, so the loop closes without a jump.
        float lt = mod(u_time, LOOP);
        vec2 q = rd.xz / (rd.y + 0.12) * 1.4 + vec2(lt * 0.02, 0.0);
        vec2 q2 = q - vec2(LOOP * 0.02, 0.0);
        float cloud = noise(q) * 0.6 + noise(q * 2.1) * 0.3 + noise(q * 4.3) * 0.1;
        float cloud2 = noise(q2) * 0.6 + noise(q2 * 2.1) * 0.3 + noise(q2 * 4.3) * 0.1;
        float cover = mix(smoothstep(0.55, 0.85, cloud), smoothstep(0.55, 0.85, cloud2), lt / LOOP);
        c = mix(c, vec3(1.0), cover * 0.7 * smoothstep(0.0, 0.15, rd.y));
    }
    return c;
}

// ---- Palms, ferns and rocks along the sides: real 3D shapes, ray-marched like the sand and sea
// are ray-cast, and moved by the same clock, so the palms sway and their fronds flutter. ----

// Where each thing stands (x across, y up, z out to sea, metres from the eyes' foot).
const vec3 PALM_A = vec3(2.45, 0.0, 4.7);   // right edge
const vec3 PALM_B = vec3(-2.35, 0.0, 4.3);  // left edge
const vec3 PALM_C = vec3(4.6, 0.0, 10.0);   // further back on the right
const float PALM_A_H = 3.7; const vec2 PALM_A_LEAN = vec2(-0.95, 0.25);
const float PALM_B_H = 3.3; const vec2 PALM_B_LEAN = vec2(-0.75, 0.2);
const float PALM_C_H = 4.6; const vec2 PALM_C_LEAN = vec2(0.6, 0.0);
const vec3 FERN_A = vec3(1.95, 0.0, 3.65);
const vec3 FERN_B = vec3(2.85, 0.0, 4.15);
const vec3 FERN_C = vec3(-0.95, 0.0, 3.7);
const vec3 ROCK_A = vec3(1.35, 0.0, 3.95);
const vec3 ROCK_B = vec3(-0.55, 0.0, 3.95);
const vec3 ROCK_C = vec3(3.25, 0.0, 5.3);

float g_detail;   // along-the-frond position (or trunk height) of the last thing hit, for colour

// A steady sway plus the odd stronger gust.
float wind(float t, float phase) {
    float gust = smoothstep(0.55, 1.0, noiseP(vec2(t * 3.0 / LOOP + phase, phase * 1.7), vec2(3.0, 1.0e4)));
    return 0.08 * sin(t * 3.0 * W + phase) + 0.04 * sin(t * 7.0 * W + phase * 2.0) + 0.22 * gust;
}

// One frond: a rib that rises then droops, with leaflets hanging off both sides of it.
float sdFrond(vec3 p, vec3 root, float ang, float len, float lift, float droop, float flutter, float width) {
    vec3 q = p - root;
    vec2 dir = vec2(cos(ang), sin(ang));
    float along = dot(q.xz, dir);
    float s = clamp(along, 0.0, len);
    float s01 = s / len;
    float rib = lift * s - droop * s * s + flutter * s01 * s01;
    float across = dot(q.xz, vec2(-dir.y, dir.x));
    // Separate leaflets slanting towards the tip, along a thin rib that stays whole.
    float leaflet = fract(s01 * 13.0 - abs(across) / len * 9.0);
    float w = width * sin(PI * pow(s01, 0.6)) * smoothstep(0.0, 0.2, leaflet) * smoothstep(1.0, 0.6, leaflet);
    w = max(w, 0.012 * (1.0 - s01));
    float vy = q.y - rib + 0.6 * abs(across);
    float d = max(max(abs(across) - w, abs(vy) - 0.012), abs(along - s));
    if (d < 0.05) g_detail = s01 + 10.0 * step(abs(across), 0.03);
    return d;
}

float sdPalm(vec3 p, vec3 base, float height, vec2 lean, float phase, float t, out float mat) {
    float bound = length(p - base - vec3(lean.x * 0.5, height * 0.75, lean.y * 0.5)) - (height * 0.6 + 2.8);
    mat = 2.0;
    if (bound > 0.4) return bound;
    float sway = wind(t, phase);
    vec2 bend = lean + vec2(sway, sway * 0.3);
    // The trunk: a tapering column bent more the higher it goes.
    float k = clamp(p.y / height, 0.0, 1.0);
    vec2 axis = base.xz + bend * k * k;
    float radius = mix(0.17, 0.09, k) * (1.0 + 0.06 * sin(k * height * 26.0));
    float trunk = max(length(p.xz - axis) - radius, max(-p.y, p.y - height)) * 0.75;
    float d = trunk;
    mat = 1.0;
    float detail = k;
    vec3 top = vec3(base.x + bend.x, height, base.z + bend.y);
    // Coconuts under the crown.
    for (int i = 0; i < 3; i++) {
        float a = float(i) * 2.1 + phase;
        float c = length(p - top - vec3(0.13 * cos(a), -0.14, 0.13 * sin(a))) - 0.1;
        if (c < d) { d = c; mat = 3.0; }
    }
    // The crown.
    for (int i = 0; i < 11; i++) {
        float fi = float(i);
        float ang = fi * (2.0 * PI / 11.0) + phase + 0.3 * sin(fi * 3.7);
        float len = 2.1 + 0.5 * hash(vec2(fi, phase));
        float flutter = (0.18 + 0.5 * max(sway, 0.0)) * sin(t * 8.0 * W + fi * 1.3 + phase);
        g_detail = 0.0;
        float f = sdFrond(p, top, ang, len, 0.5, 0.34 + 0.01 * fi, flutter, 0.38) * 0.5;
        if (f < d) { d = f; mat = 2.0; detail = g_detail; }
    }
    g_detail = detail;
    return d;
}

float sdFern(vec3 p, vec3 base, float size, float phase, float t, out float detail) {
    detail = 0.0;
    float bound = length(p - base - vec3(0.0, 0.3 * size, 0.0)) - 1.1 * size;
    if (bound > 0.3) return bound;
    float d = 1e3;
    for (int i = 0; i < 8; i++) {
        float fi = float(i);
        float ang = fi * (2.0 * PI / 8.0) + phase;
        float flutter = 0.08 * size * sin(t * 5.0 * W + fi * 1.9 + phase) + 0.1 * size * wind(t, phase + fi);
        g_detail = 0.0;
        float f = sdFrond(p, base + vec3(0.0, 0.02, 0.0), ang, 0.85 * size, 1.6, 1.3 / size, flutter, 0.2 * size) * 0.5;
        if (f < d) { d = f; detail = g_detail; }
    }
    return d;
}

float sdRock(vec3 p, vec3 base, vec3 r) {
    vec3 q = (p - base - vec3(0.0, r.y * 0.45, 0.0)) / r;
    float bound = length(p - base) - max(r.x, max(r.y, r.z)) * 1.3;
    if (bound > 0.3) return bound;
    float bumps = noise(p.xz * 5.0 + p.y * 3.0) * 0.06 + noise(p.xz * 13.0) * 0.02;
    return (length(q) - 1.0) * min(r.x, min(r.y, r.z)) * 0.8 + bumps;
}

// The nearest prop: x = distance, y = what it is (1 trunk, 2 frond, 3 coconut, 4 fern, 5 rock).
vec2 props(vec3 p, float t) {
    vec2 best = vec2(1e3, 0.0);
    float mat; float detail; float d;
    d = sdPalm(p, PALM_A, PALM_A_H, PALM_A_LEAN, 0.0, t, mat);   if (d < best.x) { best = vec2(d, mat); detail = g_detail; }
    d = sdPalm(p, PALM_B, PALM_B_H, PALM_B_LEAN, 2.3, t, mat);    if (d < best.x) { best = vec2(d, mat); detail = g_detail; }
    d = sdPalm(p, PALM_C, PALM_C_H, PALM_C_LEAN, 4.1, t, mat);      if (d < best.x) { best = vec2(d, mat); detail = g_detail; }
    float fd;
    d = sdFern(p, FERN_A, 0.6, 0.4, t, fd);  if (d < best.x) { best = vec2(d, 4.0); detail = fd; }
    d = sdFern(p, FERN_B, 0.75, 1.7, t, fd);  if (d < best.x) { best = vec2(d, 4.0); detail = fd; }
    d = sdFern(p, FERN_C, 0.6, 3.1, t, fd);  if (d < best.x) { best = vec2(d, 4.0); detail = fd; }
    d = sdRock(p, ROCK_A, vec3(0.34, 0.24, 0.28)); if (d < best.x) { best = vec2(d, 5.0); }
    d = sdRock(p, ROCK_B, vec3(0.26, 0.17, 0.22)); if (d < best.x) { best = vec2(d, 5.0); }
    d = sdRock(p, ROCK_C, vec3(0.5, 0.32, 0.4));   if (d < best.x) { best = vec2(d, 5.0); }
    g_detail = detail;
    return best;
}

// March the props along one ray. Returns the hit distance (or -1) and how close the ray passed
// to a shape it missed, which becomes the painted outline.
// Widens [near, far] to where the ray crosses one bounding sphere.
void spanSphere(vec3 ro, vec3 rd, vec3 c, float r, inout float near, inout float far) {
    vec3 oc = ro - c;
    float b = dot(oc, rd);
    float h = b * b - dot(oc, oc) + r * r;
    if (h < 0.0) return;
    h = sqrt(h);
    near = min(near, max(-b - h, 0.0));
    far = max(far, -b + h);
}

// Where along the ray anything could be: one sphere round each crown, trunk, fern and rock.
// Most of the window (sky, open sea, the middle of the beach) crosses none and skips the march.
vec2 propSpan(vec3 ro, vec3 rd) {
    float near = 1e3;
    float far = -1.0;
    spanSphere(ro, rd, PALM_A + vec3(PALM_A_LEAN.x, PALM_A_H, PALM_A_LEAN.y), 3.0, near, far);
    spanSphere(ro, rd, PALM_A + vec3(PALM_A_LEAN.x * 0.4, PALM_A_H * 0.5, PALM_A_LEAN.y * 0.4), PALM_A_H * 0.55 + 0.4, near, far);
    spanSphere(ro, rd, PALM_B + vec3(PALM_B_LEAN.x, PALM_B_H, PALM_B_LEAN.y), 3.0, near, far);
    spanSphere(ro, rd, PALM_B + vec3(PALM_B_LEAN.x * 0.4, PALM_B_H * 0.5, PALM_B_LEAN.y * 0.4), PALM_B_H * 0.55 + 0.4, near, far);
    spanSphere(ro, rd, PALM_C + vec3(PALM_C_LEAN.x, PALM_C_H, PALM_C_LEAN.y), 3.0, near, far);
    spanSphere(ro, rd, PALM_C + vec3(PALM_C_LEAN.x * 0.4, PALM_C_H * 0.5, PALM_C_LEAN.y * 0.4), PALM_C_H * 0.55 + 0.4, near, far);
    spanSphere(ro, rd, FERN_A + vec3(0.0, 0.25, 0.0), 0.8, near, far);
    spanSphere(ro, rd, FERN_B + vec3(0.0, 0.3, 0.0), 0.95, near, far);
    spanSphere(ro, rd, FERN_C + vec3(0.0, 0.25, 0.0), 0.8, near, far);
    spanSphere(ro, rd, ROCK_A, 0.6, near, far);
    spanSphere(ro, rd, ROCK_B, 0.45, near, far);
    spanSphere(ro, rd, ROCK_C, 0.8, near, far);
    return vec2(near, far);
}

float marchProps(vec3 ro, vec3 rd, float maxDist, float t, out vec2 hit, out float detail, out float closest) {
    vec2 span = propSpan(ro, rd);
    maxDist = min(maxDist, span.y);
    float dist = max(span.x, 0.5);
    closest = 1e3;
    hit = vec2(0.0);
    detail = 0.0;
    for (int i = 0; i < 110; i++) {
        if (dist > maxDist) break;
        vec3 p = ro + rd * dist;
        vec2 h = props(p, t);
        closest = min(closest, h.x / dist);
        if (h.x < 0.0015 * dist) { hit = h; detail = g_detail; return dist; }
        dist += h.x;
        if (dist > maxDist) break;
    }
    return -1.0;
}

vec3 propNormal(vec3 p, float t) {
    vec2 e = vec2(0.004, 0.0);
    return normalize(vec3(
        props(p + e.xyy, t).x - props(p - e.xyy, t).x,
        props(p + e.yxy, t).x - props(p - e.yxy, t).x,
        props(p + e.yyx, t).x - props(p - e.yyx, t).x));
}

// Painted-looking shading: a light from behind the viewer, two soft tone bands and dark edges.
vec3 shadeProp(vec3 p, vec3 rd, vec2 hit, float detail, float t) {
    vec3 n = propNormal(p, t);
    if (dot(n, rd) > 0.0) n = -n;                     // fronds are seen from both sides
    vec3 light = normalize(vec3(-0.45, 0.85, -0.4));
    float dif = max(dot(n, light), 0.0);
    float tone = 0.58 + 0.42 * smoothstep(0.15, 0.45, dif);
    vec3 base;
    if (hit.y < 1.5) {
        // Trunk: warm brown with darker rings.
        float ring = smoothstep(0.35, 0.65, fract(detail * 14.0));
        base = mix(vec3(0.42, 0.28, 0.16), vec3(0.58, 0.42, 0.25), ring);
    } else if (hit.y < 2.5 || hit.y > 3.5 && hit.y < 4.5) {
        // Fronds: darker at the stem, lighter towards the tips, a pale rib down the middle.
        float along = fract(detail);
        vec3 deep = hit.y < 2.5 ? vec3(0.13, 0.42, 0.13) : vec3(0.10, 0.36, 0.14);
        vec3 tip = hit.y < 2.5 ? vec3(0.45, 0.74, 0.20) : vec3(0.34, 0.66, 0.22);
        base = mix(deep, tip, along);
        if (detail >= 10.0) base = mix(base, vec3(0.70, 0.78, 0.35), 0.6);
    } else if (hit.y < 3.5) {
        base = vec3(0.36, 0.24, 0.12);                // coconut
    } else {
        // Rock: grey-brown with a little lichen-coloured mottling.
        float m = noise(p.xz * 9.0 + p.y * 7.0);
        base = mix(vec3(0.56, 0.50, 0.42), vec3(0.70, 0.64, 0.52), m);
    }
    vec3 c = base * tone + vec3(0.10, 0.12, 0.14) * (0.5 + 0.5 * n.y);
    float rim = 1.0 - max(dot(n, -rd), 0.0);
    c *= 1.0 - 0.5 * smoothstep(0.55, 0.95, rim);
    return c;
}

// Soft shade on the sand at the foot of each thing.
float contactShade(vec2 p) {
    float s = 1.0;
    s *= 1.0 - 0.35 * smoothstep(0.9, 0.0, length(p - PALM_A.xz));
    s *= 1.0 - 0.35 * smoothstep(0.9, 0.0, length(p - PALM_B.xz));
    s *= 1.0 - 0.30 * smoothstep(1.0, 0.0, length(p - PALM_C.xz));
    s *= 1.0 - 0.30 * smoothstep(0.7, 0.0, length(p - FERN_A.xz));
    s *= 1.0 - 0.30 * smoothstep(0.8, 0.0, length(p - FERN_B.xz));
    s *= 1.0 - 0.30 * smoothstep(0.8, 0.0, length(p - FERN_C.xz));
    s *= 1.0 - 0.40 * smoothstep(0.55, 0.0, length(p - ROCK_A.xz));
    s *= 1.0 - 0.40 * smoothstep(0.45, 0.0, length(p - ROCK_B.xz));
    s *= 1.0 - 0.40 * smoothstep(0.75, 0.0, length(p - ROCK_C.xz));
    return s;
}

// Where the sea meets the sand at rest, across the beach: a gentle curve, and on the right a
// point of sand running out to sea for the far palm to stand on.
float coast(float x) {
    float d = (x - PALM_C.x) / 2.2;
    return 4.6 + 0.6 * sin(x * 0.22 + 0.5) + 7.5 * exp(-d * d);
}

void main() {
    vec2 frag = gl_FragCoord.xy - u_origin;
    vec2 uv = (frag - 0.5 * u_size) / u_size.y;   // centred, y up
    float t = mod(u_time, LOOP);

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
        float wash = 0.9 * sin(t * 2.0 * W) + 0.35 * sin(t * 3.0 * W + 1.7);
        float shore = coast(p.x) + 0.3 * sin(p.x * 0.7 - t * W) + wash;

        if (p.y < shore) {
            // Sand: darker where the last wave wet it, with grain that fades with distance.
            vec3 dry = vec3(0.93, 0.82, 0.60);
            vec3 wet = vec3(0.70, 0.55, 0.36);
            float wetLine = coast(p.x) + 1.25;   // the highest wash
            color = mix(dry, wet, smoothstep(wetLine - 2.2, wetLine - 0.2, p.y));
            float grain = noise(p * 18.0) * 0.5 + noise(p * 5.0) * 0.5;
            color *= 0.92 + 0.12 * grain * exp(-dist * 0.08);
            // A shine of water left on the sand just behind the wave.
            float film = smoothstep(1.2, 0.0, shore - p.y) * 0.35;
            color = mix(color, vec3(0.80, 0.88, 0.90), film);
            color *= contactShade(p);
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
            float light = ripples(q * 1.6, t, vec3(2.0, 1.0, 1.0) * W, vec3(1.0, 1.0, 2.0) * W) * 0.75
                + ripples(q * 2.9 + 3.7, t, vec3(2.0, 2.0, 2.0) * W, vec3(2.0, 1.0, 2.0) * W) * 0.45;
            color += vec3(0.75, 0.95, 1.0) * light * exp(-dist * 0.035);
            // A little sun glitter far out.
            float glint = noiseP(p * vec2(0.6, 0.25) + vec2(t * 8.0 / LOOP, 0.0), vec2(8.0, 1.0e4));
            color += vec3(1.0, 0.95, 0.8) * smoothstep(0.78, 0.95, glint) * 0.5 * smoothstep(8.0, 40.0, dist) * max(1.0 - abs(rd.x - sun.x) * 2.5, 0.0);
            // Foam where the wave reaches the sand, broken up so it is not a clean line, and a
            // second line of surf a little further out.
            float breakup = 0.55 + 0.45 * noiseP(vec2(p.x * 1.2, t * 12.0 / LOOP), vec2(1.0e4, 12.0));
            float foam = smoothstep(0.6, 0.0, depth) * breakup;
            float crest = 1.8 + 0.5 * sin(t * 2.0 * W + 1.2);
            foam += smoothstep(0.35, 0.0, abs(depth - crest)) * (0.35 + 0.5 * noiseP(vec2(p.x * 0.9, t), vec2(1.0e4, LOOP))) * 0.7;
            color = mix(color, vec3(0.98, 0.99, 1.0), clamp(foam, 0.0, 1.0));
        }
        // Haze towards the horizon.
        color = mix(color, vec3(0.76, 0.88, 0.95), 1.0 - exp(-dist * 0.012));
    }

    // The palms, ferns and rocks stand in front of whatever the ray reached.
    float behind = rd.y < -0.0005 ? -ro.y / rd.y : 40.0;
    vec2 hit;
    float detail;
    float closest;
    float hitDist = marchProps(ro, rd, min(behind, 40.0), t, hit, detail, closest);
    if (hitDist > 0.0) {
        vec3 p = ro + rd * hitDist;
        vec3 prop = shadeProp(p, rd, hit, detail, t);
        color = mix(prop, vec3(0.76, 0.88, 0.95), 1.0 - exp(-hitDist * 0.02));
    } else {
        // A thin dark line where the ray only grazed a shape: the painted outline.
        float pixel = u_scale / u_size.y;
        color = mix(color, vec3(0.16, 0.12, 0.07), (1.0 - smoothstep(pixel * 0.6, pixel * 2.2, closest)) * 0.85);
    }

    // A soft darkening at the corners keeps the panels readable.
    vec2 c = frag / u_size - 0.5;
    color *= 1.0 - 0.25 * dot(c, c);
    frag_color = vec4(pow(color, vec3(0.95)), 1.0);
}
"#;

/// Length of the seamless loop in seconds (LOOP in the shader).
pub const LOOP_SECONDS: u32 = 20;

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

    /// Draws the beach into the current framebuffer, over `size` pixels starting at `origin`.
    fn draw(&self, gl: &glow::Context, origin: [f32; 2], size: [f32; 2], time: f32, scale: f32) {
        // SAFETY: plain OpenGL calls on eframe's context, on its thread; egui_glow restores its
        // own state after a paint callback.
        unsafe {
            gl.use_program(Some(self.program));
            gl.uniform_1_f32(gl.get_uniform_location(self.program, "u_time").as_ref(), time);
            gl.uniform_1_f32(gl.get_uniform_location(self.program, "u_scale").as_ref(), scale);
            gl.uniform_2_f32(gl.get_uniform_location(self.program, "u_size").as_ref(), size[0], size[1]);
            gl.uniform_2_f32(gl.get_uniform_location(self.program, "u_origin").as_ref(), origin[0], origin[1]);
            gl.bind_vertex_array(Some(self.vertex_array));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
}

/// Developer tool, not used by players: renders one whole loop of the beach and pipes it to
/// ffmpeg as a lossless master (`CASTAWAYS_RECORD_BEACH=<file.mkv>`, ffmpeg on PATH). The launcher
/// plays the encoded loop instead of running this shader, which is far too heavy for weak GPUs.
/// After changing the shader, record again and encode `ui/beach_loop.ivf` with:
///
/// ```text
/// ffmpeg -i master.mkv -vf "scale=out_color_matrix=bt709:out_range=tv,format=yuv420p"
///   -color_primaries bt709 -color_trc bt709 -colorspace bt709 -color_range tv
///   -c:v libsvtav1 -preset 4 -crf 44 -g 480 -svtav1-params "tune=0:enable-tf=0:fast-decode=2"
///   -f ivf ui/beach_loop.ivf
/// ```
pub fn record_loop(gl: &glow::Context, sea: &SeaBackground, out: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    const FPS: u32 = 24;
    const OUT_W: i32 = 1280;
    const OUT_H: i32 = 836;
    const SS: i32 = 2; // rendered at twice the size and shrunk, for smooth edges
    let (w, h) = (OUT_W * SS, OUT_H * SS);
    let mut ffmpeg = std::process::Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgba"])
        .args(["-s", &format!("{w}x{h}"), "-r", &FPS.to_string(), "-i", "-"])
        .args(["-vf", &format!("vflip,scale={OUT_W}:{OUT_H}:flags=lanczos"), "-c:v", "ffv1", "-pix_fmt", "rgb24"])
        .arg(out)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("ffmpeg: {e}"))?;
    let mut stdin = ffmpeg.stdin.take().ok_or("ffmpeg stdin")?;
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    // SAFETY: as in `draw`; this runs once at startup, before eframe paints anything.
    unsafe {
        let texture = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(texture));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        let fbo = gl.create_framebuffer()?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(texture), 0);
        gl.viewport(0, 0, w, h);
        gl.disable(glow::BLEND);
        gl.disable(glow::SCISSOR_TEST);
        gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
        for frame in 0..LOOP_SECONDS * FPS {
            sea.draw(gl, [0.0, 0.0], [w as f32, h as f32], frame as f32 / FPS as f32, SS as f32);
            gl.read_pixels(0, 0, w, h, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut pixels)));
            stdin.write_all(&pixels).map_err(|e| format!("ffmpeg: {e}"))?;
        }
        gl.bind_framebuffer(glow::FRAMEBUFFER, None);
        gl.delete_framebuffer(fbo);
        gl.delete_texture(texture);
    }
    drop(stdin);
    let status = ffmpeg.wait().map_err(|e| format!("ffmpeg: {e}"))?;
    if status.success() { Ok(()) } else { Err(format!("ffmpeg failed: {status}")) }
}
