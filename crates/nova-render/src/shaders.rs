// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! GLSL ES 1.00 sources. Every shape is computed analytically (signed distance
//! fields), so edges stay crisp at any scale and no textures are uploaded.

pub const HEADER: &str = r#"
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
varying vec2 v_coords;
uniform vec2 size;
uniform float alpha;
// Smithay passes the element size in logical units; geometry uniforms are
// physical pixels, so everything is scaled by the output scale.
uniform float px_scale;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

float rbox(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}
vec4 over(vec4 s, vec4 d) { return s + d * (1.0 - s.a); }
"#;

pub const DEBUG_TAIL: &str = r#"
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.3, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
"#;

/// Glass plate, painted like the prototype's CSS: a gradient fill top to
/// bottom (left to right with `across`), the thin-glass light and shade
/// bands, plus three inset box-shadows:
/// `inset 0 Npx 0 rim` (top light), `inset 0 -Npx 0 edge_in` (bottom edge)
/// and `inset 0 0 0 .5px ring`.
///
/// Liquid Glass (buttons, the kit's `.btn`) adds light that follows the
/// edge: a 1 px rim as bright as the edge faces the light, the same rim
/// blurred inward, a glow along the thickness, light from within where it
/// is touched or hovered, and a 0.5 px outline outside. Its sizes are
/// shares of the plate's height, as in the kit's CSS.
///
/// The shape is `box` inside the element (physical px), so a pressed
/// button grows smoothly instead of a whole pixel at a time; at rest the
/// box is the whole element, or 1 px in from its edge for the outline.
pub const PLATE: &str = r#"
uniform vec4 box;
uniform float radius;
uniform vec4 fill_top;
uniform vec4 fill_bottom;
uniform float across;
uniform vec4 rim;
uniform vec4 edge_in;
uniform vec4 ring;
uniform vec4 sheen;
uniform vec4 shade;
uniform float rim_w;
uniform float edge_w;
uniform float ring_w;
uniform vec4 lit;
uniform vec4 bloom;
uniform vec4 glow;
uniform float glow_w;
uniform vec4 spot;
uniform vec4 spot_mid;
uniform vec2 spot_at;
uniform vec4 outline;

float sd(vec2 p, vec2 h, float r) { return rbox(p - h, h, r); }
float cov(float d) { return clamp(0.5 - d, 0.0, 1.0); }

// The standard normal CDF (erf after Abramowitz and Stegun, as in SHADOW).
float phi(float x) {
    float a = abs(x) * 0.7071068;
    float t = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
    t *= t;
    return 0.5 + 0.5 * sign(x) * (1.0 - 1.0 / (t * t));
}
// Outward normal of the rounded box at `c`, measured from its centre.
vec2 normal_at(vec2 c, vec2 h, float r) {
    vec2 s = vec2(c.x < 0.0 ? -1.0 : 1.0, c.y < 0.0 ? -1.0 : 1.0);
    vec2 q = abs(c) - h + vec2(r);
    if (q.x > 0.0 && q.y > 0.0) return normalize(q) * s;
    return q.x > q.y ? vec2(s.x, 0.0) : vec2(0.0, s.y);
}
// How bright the rim is where the edge faces `n`: 0.18 everywhere, the
// light top left, a counter light of 0.6 bottom right, in cos^4 lobes.
float facing(vec2 n) {
    float a = max(dot(n, vec2(-0.7071068)), 0.0);
    float b = max(dot(n, vec2(0.7071068)), 0.0);
    a *= a;
    b *= b;
    return 0.18 + 0.82 * a * a + 0.6 * b * b;
}

void main() {
    vec2 sz = box.zw;
    vec2 p = v_coords * size * px_scale - box.xy;
    float y = clamp(p.y / sz.y, 0.0, 1.0);
    vec2 h = sz * 0.5;
    float r = min(radius, min(h.x, h.y));
    float d = sd(p, h, r);
    float inside = cov(d);
    // Top to bottom, or left to right across a slider's fill.
    vec4 col = mix(fill_top, fill_bottom, mix(y, clamp(p.x / sz.x, 0.0, 1.0), across));
    // Light under the top edge and shade over the bottom one, each gone by
    // mid-height: the falloff of a low glass dome lit from above.
    // A plate without them (a window's frame) skips their powers: over
    // nothing, the colour stays as it is.
    if (sheen != vec4(0.0)) col = over(sheen * pow(max(1.0 - 2.0 * y, 0.0), 1.6), col);
    if (shade != vec4(0.0)) col = over(shade * pow(max(2.0 * y - 1.0, 0.0), 1.6), col);
    // Further in than the edge's widest band and with no light of a
    // button, every band below adds nothing (each `over` of a zero colour)
    // and the shape covers the pixel whole: the fill is the colour, the
    // same bits without the cost. Most of a window's frame is such pixels.
    float bands = max(max(abs(ring_w), abs(edge_w)), abs(rim_w)) * px_scale + 1.0;
    if (d < -bands && lit.a + bloom.a + glow.a + spot.a == 0.0) {
        gl_FragColor = col * alpha;
    } else {
    col = over(ring * (1.0 - cov(d + ring_w * px_scale)), col);
    col = over(edge_in * (1.0 - cov(sd(p + vec2(0.0, edge_w * px_scale), h, r))), col);
    col = over(rim * (1.0 - cov(sd(p - vec2(0.0, rim_w * px_scale), h, r))), col);
    if (lit.a + bloom.a + glow.a + spot.a > 0.0) {
        float hh = min(sz.x, sz.y);
        float x = -d;
        float f = facing(normal_at(p - h, h, r));
        // Radial from spot_at: spot there, spot_mid at 0.45 of the reach, none at 1.5 h.
        float t = length(p - spot_at * sz) / (1.5 * hh);
        col = over(t < 0.45 ? mix(spot, spot_mid, t / 0.45) : mix(spot_mid, vec4(0.0), min((t - 0.45) / 0.55, 1.0)), col);
        // An inset shadow with a spread of -4 % h: the edge of its hole sits
        // that far outside, blurred by half of glow_w.
        float gs = max(glow_w * 0.5 * px_scale, 0.001);
        col = over(glow * phi(-(x + 0.04 * hh) / gs), col);
        // A band 9 % h wide inside the edge, blurred by 6.5 % h.
        float bs = 0.065 * hh;
        col = over(bloom * f * (phi((0.09 * hh - x) / bs) - phi(-x / bs)), col);
        col = over(lit * f * (1.0 - cov(d + px_scale)), col);
    }
    // The outline: what a 0.5 px spread box-shadow paints outside the shape, under it.
    float ring_out = clamp(0.5 + 0.5 * px_scale - d, 0.0, 1.0) * clamp(d + 0.5, 0.0, 1.0);
    gl_FragColor = over(col * inside, outline * ring_out) * alpha;
    }
"#;

/// CSS `box-shadow: 0 offset blur spread color` of a rounded rect, clipped
/// to the outside of the casting shape (CSS never paints an outer shadow
/// under its box). Blur uses Evan Wallace's closed-form rounded-box
/// Gaussian; a zero blur gives a crisp, anti-aliased line.
pub const SHADOW: &str = r#"
uniform vec4 box;
uniform vec4 cut;
uniform float radius;
uniform float cut_radius;
uniform float sigma;
uniform vec4 color;

float gauss(float x, float s) { return exp(-(x * x) / (2.0 * s * s)) / (2.5066283 * s); }
vec2 erf2(vec2 x) {
    vec2 s = sign(x), a = abs(x);
    x = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}
float shadow_x(float x, float y, float s, float c, vec2 hs) {
    float delta = min(hs.y - c - abs(y), 0.0);
    float curved = hs.x - c + sqrt(max(0.0, c * c - delta * delta));
    vec2 integral = 0.5 + 0.5 * erf2((x + vec2(-curved, curved)) * (sqrt(0.5) / s));
    return integral.y - integral.x;
}
float shadow_box(vec2 p, float s, float c, vec2 hs) {
    float lo = p.y - hs.y;
    float hi = p.y + hs.y;
    float start = clamp(-3.0 * s, lo, hi);
    float end = clamp(3.0 * s, lo, hi);
    float st = (end - start) / 4.0;
    float y = start + st * 0.5;
    float v = 0.0;
    for (int i = 0; i < 4; i++) {
        v += shadow_x(p.x, p.y - y, s, c, hs) * gauss(y, s) * st;
        y += st;
    }
    return v;
}

void main() {
    vec2 p = v_coords * size * px_scale;
    vec2 hs = box.zw * 0.5;
    vec2 q = p - (box.xy + hs);
    float a;
    if (sigma < 0.5) {
        a = clamp(0.5 - rbox(q, hs, radius), 0.0, 1.0);
    } else {
        a = shadow_box(q, sigma, min(radius, min(hs.x, hs.y)), hs);
    }
    float dc = rbox(p - (cut.xy + cut.zw * 0.5), cut.zw * 0.5, cut_radius);
    a *= clamp(dc + 0.5, 0.0, 1.0);
    gl_FragColor = color * a * alpha;
"#;

/// GLSL of the wallpaper's soft color fields over its base color (uniforms
/// `base`, `c0`–`c2`), for pixel shaders: it takes `size` and `over` from
/// [`HEADER`].
macro_rules! wallpaper_fields {
    () => {
        r#"
vec4 blob(vec2 uv, vec2 c, float r, vec4 col) {
    vec2 d = (uv - c) * vec2(size.x / size.y, 1.0);
    float a = exp(-dot(d, d) / (r * r));
    return col * a;
}

vec4 fields(vec2 uv) {
    vec4 col = base;
    col = over(blob(uv, vec2(0.08, 0.05), 0.55, c0) * 0.75, col);
    col = over(blob(uv, vec2(0.95, 0.10), 0.45, c2) * 0.65, col);
    col = over(blob(uv, vec2(0.55, 0.75), 0.55, c1) * 0.6, col);
    return col;
}
"#
    };
}

/// GLSL of the wallpaper «Атлас»: satin lying in long meandering folds
/// under a soft light from the upper left, drawn as a photograph would
/// show it — shade a deeper tone of the same colour, a soft sheen where a
/// fold turns away, a faint cool fill from below right, a vignette.
/// Uniforms `c0`–`c4` (the palette), `px_size`, `dark`. The folds drift
/// and the light moves slowly with `time`, the drift phase.
macro_rules! wallpaper_satin {
    () => {
        r#"
// Height of the cloth: folds running diagonally, each one meandering.
float satin_h(vec2 p, float tt) {
    vec2 r = vec2(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8);
    float w = 0.9 * sin(r.y * 0.8 + tt * 0.06) + 0.45 * sin(r.y * 1.7 - tt * 0.09 + 1.3);
    return 0.55 * sin(r.x * 2.3 + w + tt * 0.04)
         + 0.30 * sin(r.x * 4.7 + w * 1.6 + 0.8 - tt * 0.05)
         + 0.12 * sin(r.x * 1.1 - r.y * 0.6 + tt * 0.04);
}

float satin_sq(vec2 v) { return dot(v, v); }

// The palette spread over the screen in large soft fields.
vec3 satin_albedo(vec2 uv, float asp) {
    vec2 p = (uv - 0.5) * vec2(asp, 1.0);
    vec3 col = mix(c0.rgb, c2.rgb, smoothstep(-0.7, 0.7, p.x * 0.9 - p.y * 0.35));
    col = mix(col, c1.rgb, smoothstep(-0.2, 0.55, p.y * 0.9 + p.x * 0.15) * 0.75);
    col = mix(col, c3.rgb, exp(-satin_sq(p - vec2(-0.55, 0.38)) / 0.12) * 0.6);
    col = mix(col, c4.rgb, exp(-satin_sq(p - vec2(0.35, -0.1)) / 0.08) * 0.45);
    return col * mix(1.0, 1.65, dark);
}

float satin_ggx(float ndh, float r) {
    float a = r * r;
    float a2 = a * a;
    float d = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / (3.14159 * d * d);
}

vec3 satin(vec2 uv, float time) {
    float tt = time * 1.5;
    float asp = px_size.x / px_size.y;
    vec2 p = (uv - 0.5) * vec2(asp, 1.0) * 3.0;
    float e = 0.01;
    float h = satin_h(p, tt);
    float hx = satin_h(p + vec2(e, 0.0), tt);
    float hy = satin_h(p + vec2(0.0, e), tt);
    // Screen x right, y down, z toward the viewer.
    vec3 n = normalize(vec3(-(hx - h) / e, -(hy - h) / e, 1.0));
    vec3 alb = satin_albedo(uv, asp);
    float a = tt * 0.03;
    vec3 l = normalize(vec3(-0.55 + 0.22 * sin(a), -0.6 + 0.14 * cos(a * 1.3), 0.62));
    vec3 lc = mix(vec3(1.0, 0.97, 0.93), vec3(0.82, 0.86, 1.0), dark);
    float wrap = max((dot(n, l) + 0.15) / 1.15, 0.0);
    float ao = mix(0.6, 1.0, smoothstep(-1.1, 0.9, h));
    // Shade keeps its colour: a deeper, richer tone of the cloth.
    vec3 deep = alb * alb * mix(0.92, 0.7, dark);
    vec3 col = mix(deep, alb * mix(1.1, 1.05, dark), smoothstep(0.08, 0.95, wrap * ao));
    col += lc * satin_ggx(max(dot(n, normalize(l + vec3(0.0, 0.0, 1.0))), 0.0), 0.45) * 0.02 * mix(1.0, 0.75, dark);
    float fr = pow(1.0 - max(n.z, 0.0), 3.0);
    col += mix(alb, vec3(1.0), 0.6) * fr * 0.18;
    float fill = max(dot(n, normalize(vec3(0.6, 0.5, 0.5))), 0.0);
    col += alb * fill * mix(0.10, 0.18, dark) * vec3(0.9, 0.95, 1.1);
    vec2 c = uv - 0.5;
    return col * (1.0 - dot(c, c) * mix(0.22, 0.42, dark));
}
"#
    };
}

/// The part of the wallpaper that never drifts: the base color and three
/// soft color fields, and the still stars. Alpha 0 adds the fields onto
/// the stars, drawn first as black coverage, so one texture holds both;
/// [`WALLPAPER_FINISH`] takes the stars from it (see there).
pub const WALLPAPER_STILL: &str = concat!(
    r#"
uniform vec4 base;
uniform vec4 c0;
uniform vec4 c1;
uniform vec4 c2;
"#,
    wallpaper_fields!(),
    r#"
void main() {
    gl_FragColor = vec4(fields(v_coords).rgb, 0.0) * alpha;
"#
);

/// The drifting part of the wallpaper, the satin alone, at a resolution of
/// its own (`painter/wallpaper/satin.rs`); `px_size` is the screen's, for
/// its aspect. Unclamped: the light over 1 is clamped after the grain, as
/// [`WALLPAPER_FINISH`] does.
pub const WALLPAPER_SATIN: &str = concat!(
    r#"
uniform vec2 px_size;
uniform vec4 c0;
uniform vec4 c1;
uniform vec4 c2;
uniform vec4 c3;
uniform vec4 c4;
uniform float time;
uniform float dark;
"#,
    wallpaper_satin!(),
    r#"
void main() {
    gl_FragColor = vec4(satin(v_coords, time), 1.0) * alpha;
"#
);

/// The wallpaper at the screen's resolution: the satin from its texture
/// (`satin`, filtered), then grain, then the still stars on top, read from
/// the still texture (`tex`: still-star coverage in A; its color fields are
/// not used here).
pub const WALLPAPER_FINISH: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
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
uniform sampler2D satin;
uniform vec2 px_size;

float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

void main() {
    vec2 uv = v_coords;
    vec4 still = texture2D(tex, uv);
    vec3 col = texture2D(satin, uv).rgb;
    float g = (hash(floor(uv * px_size)) - 0.5) * 0.025;
    col = clamp(col + vec3(g), 0.0, 1.0);
    // The still stars: white, premultiplied, over the finished wallpaper.
    col = col * (1.0 - still.a) + vec3(still.a);
    gl_FragColor = vec4(col, 1.0) * alpha;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.3, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

/// A wallpaper in miniature (Settings' previews), in one pass: the satin
/// at rest and rounded corners of `radius` physical pixels. No stars and
/// no grain: at this size they would only be noise.
pub const WALLPAPER_PREVIEW: &str = concat!(
    r#"
uniform vec2 px_size;
uniform vec4 c0;
uniform vec4 c1;
uniform vec4 c2;
uniform vec4 c3;
uniform vec4 c4;
uniform float dark;
uniform float radius;
"#,
    wallpaper_satin!(),
    r#"
void main() {
    vec2 uv = v_coords;
    vec3 col = satin(uv, 0.0);
    vec2 h = px_size * 0.5;
    float a = clamp(0.5 - rbox(uv * px_size - h, h, radius), 0.0, 1.0);
    gl_FragColor = vec4(col, 1.0) * a * alpha;
"#
);

/// One star of the wallpaper dust: a soft dot (premultiplied color).
pub const STAR: &str = r#"
uniform float r0;
uniform vec4 color;

void main() {
    vec2 p = (v_coords - 0.5) * size * px_scale;
    float d = length(p);
    float a = smoothstep(r0 + 0.8 * px_scale, r0 - 0.4 * px_scale, d);
    gl_FragColor = color * a * alpha;
"#;

/// Texture shader that rounds the bottom corners of window content.
pub const CLIP_TEXTURE: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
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
uniform vec2 clip_size;
uniform float clip_radius;

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    vec2 p = v_coords * clip_size;
    vec2 q = vec2(min(p.x, clip_size.x - p.x), clip_size.y - p.y);
    float cover = 1.0;
    if (q.x < clip_radius && q.y < clip_radius) {
        float d = length(vec2(clip_radius - q.x, clip_radius - q.y)) - clip_radius;
        cover = clamp(0.5 - d, 0.0, 1.0);
    }
    gl_FragColor = color * alpha * cover;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

/// Join the shared header, a body and the debug tail into a full pixel shader.
pub fn pixel(body: &str) -> String {
    format!("{HEADER}\n{body}\n{DEBUG_TAIL}\n}}\n")
}

#[cfg(test)]
mod tests {
    use nova_theme::{Color, Theme, WallStyle};

    const PROTOTYPE: &str = include_str!("../../../design/prototype/index.html");

    /// The prototype draws «Атлас» with this same GLSL, pasted verbatim: a
    /// change to the one is a change to the other.
    #[test]
    fn the_prototype_draws_the_same_satin() {
        assert!(PROTOTYPE.contains(wallpaper_satin!()), "design/prototype/index.html: SATIN_GLSL is not wallpaper_satin! verbatim");
    }

    /// ...and with the palettes of the tokens, in the satin's order.
    #[test]
    fn the_prototype_has_the_tokens_wallpapers() {
        let theme = Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        let hexes = |cs: &[Color]| cs.iter().map(|c| { let [r, g, b, _] = c.to_rgba8(); format!("'#{r:02X}{g:02X}{b:02X}'") }).collect::<Vec<_>>().join(",");
        for w in &theme.wallpapers {
            let style = match w.style {
                WallStyle::Satin => "",
                WallStyle::Hills => ",style:'hills'",
            };
            let js = format!("{}:{{name:'{}',light:[{}],dark:[{}]{style}}}", w.id, w.name, hexes(&w.light), hexes(&w.dark));
            assert!(PROTOTYPE.contains(&js), "design/prototype/index.html: WALLS has no {js}");
        }
    }
}
