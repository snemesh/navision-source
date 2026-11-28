// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// NovaOS's wallpapers, «Атлас» (satin) and «Холмы» (hills): the GLSL of
// nova-render's shaders.rs (wallpaper_satin!) and painter/wallpaper/hills.rs
// (wallpaper_hills!) line for line in WGSL. Each entry point fills a
// texture of `px_size` texels; `uv` runs 0..1 over it, y down.

struct Wall {
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    c3: vec4<f32>,
    c4: vec4<f32>,
    // px_size (the screen's or the miniature's, for the aspect), time, dark
    p0: vec4<f32>,
    // radius (physical px; 0: square), grain (1: add it), the texture's own size
    p1: vec4<f32>,
}

@group(0) @binding(0) var<uniform> wall: Wall;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

fn rbox(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

// ---- «Атлас» ----

fn satin_h(p: vec2<f32>, tt: f32) -> f32 {
    let r = vec2(p.x * 0.8 - p.y * 0.6, p.x * 0.6 + p.y * 0.8);
    let w = 0.9 * sin(r.y * 0.8 + tt * 0.06) + 0.45 * sin(r.y * 1.7 - tt * 0.09 + 1.3);
    return 0.55 * sin(r.x * 2.3 + w + tt * 0.04)
         + 0.30 * sin(r.x * 4.7 + w * 1.6 + 0.8 - tt * 0.05)
         + 0.12 * sin(r.x * 1.1 - r.y * 0.6 + tt * 0.04);
}

fn satin_sq(v: vec2<f32>) -> f32 { return dot(v, v); }

fn satin_albedo(uv: vec2<f32>, asp: f32, dark: f32) -> vec3<f32> {
    let p = (uv - 0.5) * vec2(asp, 1.0);
    var col = mix(wall.c0.rgb, wall.c2.rgb, smoothstep(-0.7, 0.7, p.x * 0.9 - p.y * 0.35));
    col = mix(col, wall.c1.rgb, smoothstep(-0.2, 0.55, p.y * 0.9 + p.x * 0.15) * 0.75);
    col = mix(col, wall.c3.rgb, exp(-satin_sq(p - vec2(-0.55, 0.38)) / 0.12) * 0.6);
    col = mix(col, wall.c4.rgb, exp(-satin_sq(p - vec2(0.35, -0.1)) / 0.08) * 0.45);
    return col * mix(1.0, 1.65, dark);
}

fn satin_ggx(ndh: f32, r: f32) -> f32 {
    let a = r * r;
    let a2 = a * a;
    let d = ndh * ndh * (a2 - 1.0) + 1.0;
    return a2 / (3.14159 * d * d);
}

fn satin(uv: vec2<f32>, time: f32, px_size: vec2<f32>, dark: f32) -> vec3<f32> {
    let tt = time * 1.5;
    let asp = px_size.x / px_size.y;
    let p = (uv - 0.5) * vec2(asp, 1.0) * 3.0;
    let e = 0.01;
    let h = satin_h(p, tt);
    let hx = satin_h(p + vec2(e, 0.0), tt);
    let hy = satin_h(p + vec2(0.0, e), tt);
    let n = normalize(vec3(-(hx - h) / e, -(hy - h) / e, 1.0));
    let alb = satin_albedo(uv, asp, dark);
    let a = tt * 0.03;
    let l = normalize(vec3(-0.55 + 0.22 * sin(a), -0.6 + 0.14 * cos(a * 1.3), 0.62));
    let lc = mix(vec3(1.0, 0.97, 0.93), vec3(0.82, 0.86, 1.0), dark);
    let wrap = max((dot(n, l) + 0.15) / 1.15, 0.0);
    let ao = mix(0.6, 1.0, smoothstep(-1.1, 0.9, h));
    let deep = alb * alb * mix(0.92, 0.7, dark);
    var col = mix(deep, alb * mix(1.1, 1.05, dark), smoothstep(0.08, 0.95, wrap * ao));
    col += lc * satin_ggx(max(dot(n, normalize(l + vec3(0.0, 0.0, 1.0))), 0.0), 0.45) * 0.02 * mix(1.0, 0.75, dark);
    let fr = pow(1.0 - max(n.z, 0.0), 3.0);
    col += mix(alb, vec3(1.0), 0.6) * fr * 0.18;
    let fill = max(dot(n, normalize(vec3(0.6, 0.5, 0.5))), 0.0);
    col += alb * fill * mix(0.10, 0.18, dark) * vec3(0.9, 0.95, 1.1);
    let c = uv - 0.5;
    return col * (1.0 - dot(c, c) * mix(0.22, 0.42, dark));
}

// ---- «Холмы» ----

const HILL_Q: f32 = 0.6;
const HILL_R2: f32 = 0.002025;
const HILL_RQ: f32 = 0.024202;
const HILL_N: f32 = 0.645392;

fn hill_light(col: vec3<f32>, a: f32, dark: f32) -> vec3<f32> {
    return mix(col, vec3(1.0), a * mix(1.0, 0.45, dark));
}

fn hill_over(col0: vec3<f32>, uv: vec2<f32>, top: vec2<f32>, s: vec2<f32>, hi: vec3<f32>, lo: vec3<f32>, asp: f32, px_size: vec2<f32>, dark: f32) -> vec3<f32> {
    var col = col0;
    let px = max(px_size.y / 1080.0, 0.5);
    if ((top.y - uv.y) * px_size.y > 12.0 * px) { return col; }
    let dx = (uv.x - top.x) * asp;
    let k = select(s.y, s.x, dx < 0.0) / HILL_N;
    let r = dx * dx + HILL_R2;
    let p = pow(r, HILL_Q - 1.0);
    let y = top.y + k * (p * r - HILL_RQ);
    let slope = k * HILL_Q * p * 2.0 * dx;
    let d = (y - uv.y) * inverseSqrt(1.0 + slope * slope) * px_size.y;
    let ad = abs(d) / px;
    let t = clamp((uv.y - top.y) / max(1.0 - top.y, 0.05), 0.0, 1.0);
    let inside = clamp(0.5 - d / px, 0.0, 1.0);
    let glass = mix(hi, lo * mix(1.0, 0.8, dark), smoothstep(0.0, 0.85, t));
    col = mix(col, glass, mix(0.55, 0.62, dark) * inside);
    if (ad > 60.0) { return col; }
    let edge = select(0.0, exp(-ad / 10.0), d < 0.0);
    col = hill_light(col, edge * 0.10 * (1.0 - 0.7 * t), dark);
    let rim = clamp(1.0 - ad / 1.1, 0.0, 1.0) + exp(-ad / 1.8) * 0.18;
    return hill_light(col, clamp(rim, 0.0, 1.0) * 0.85 * (1.0 - 0.7 * smoothstep(0.05, 1.0, t)), dark);
}

fn hills_sky(uv: vec2<f32>, dark: f32) -> vec3<f32> {
    var col = mix(hill_light(wall.c0.rgb, 0.3, dark), hill_light(mix(wall.c3.rgb, wall.c2.rgb, 0.5), 0.25, dark), smoothstep(0.05, 1.0, uv.x * 0.9 + uv.y * 0.1));
    col = mix(col, wall.c4.rgb, exp(-dot(uv - vec2(0.45, -0.05), uv - vec2(0.45, -0.05)) / 0.12) * 0.85);
    col = mix(col, hill_light(wall.c1.rgb, 0.3, dark), smoothstep(0.3, 1.0, uv.y) * 0.5);
    return col * mix(1.0, 0.55, dark);
}

fn hills(uv: vec2<f32>, px_size: vec2<f32>, dark: f32) -> vec3<f32> {
    let asp = px_size.x / px_size.y;
    let c0 = wall.c0.rgb;
    let c1 = wall.c1.rgb;
    let c2 = wall.c2.rgb;
    let c3 = wall.c3.rgb;
    var col = hills_sky(uv, dark);
    col = hill_over(col, uv, vec2(0.475, 0.073), vec2(1.6, 0.68), hill_light(c0, 0.3, dark), mix(c0, c1, 0.35), asp, px_size, dark);
    col = hill_over(col, uv, vec2(0.2525, 0.155), vec2(1.48, 0.68), hill_light(c1, 0.4, dark), c1, asp, px_size, dark);
    col = hill_over(col, uv, vec2(0.6825, 0.247), vec2(1.36, 0.6), hill_light(c3, 0.35, dark), mix(c3, c1, 0.4), asp, px_size, dark);
    col = hill_over(col, uv, vec2(0.875, 0.382), vec2(1.06, 0.6), hill_light(mix(c1, c3, 0.5), 0.4, dark), mix(c1, c3, 0.4), asp, px_size, dark);
    col = hill_over(col, uv, vec2(0.1725, 0.41), vec2(1.47, 0.65), c2, mix(c2, c1, 0.6), asp, px_size, dark);
    let c = uv - 0.5;
    return col * (1.0 - dot(c, c) * mix(0.04, 0.3, dark));
}

// ---- entry points ----

fn uv_of(pos: vec4<f32>) -> vec2<f32> { return pos.xy / wall.p1.zw; }

// The miniature's rounded corners (WALLPAPER_PREVIEW and WALLPAPER_HILLS).
fn corners(uv: vec2<f32>) -> f32 {
    let px_size = wall.p1.zw;
    let h = px_size * 0.5;
    return clamp(0.5 - rbox(uv * px_size - h, h, wall.p1.x), 0.0, 1.0);
}

fn hash(p: vec2<f32>) -> f32 { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

@fragment
fn fs_satin(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = uv_of(pos);
    return vec4(satin(uv, wall.p0.z, wall.p0.xy, wall.p0.w), 1.0) * corners(uv);
}

@fragment
fn fs_hills(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = uv_of(pos);
    return vec4(hills(uv, wall.p0.xy, wall.p0.w), 1.0) * corners(uv);
}

// The desktop's satin at the screen's resolution from its own smaller
// texture, with the grain over it (WALLPAPER_FINISH, without the stars).
@group(0) @binding(1) var low: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

@fragment
fn fs_grain(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = uv_of(pos);
    var col = textureSampleLevel(low, smp, uv, 0.0).rgb;
    let g = (hash(floor(uv * wall.p1.zw)) - 0.5) * 0.025;
    col = clamp(col + vec3(g), vec3(0.0), vec3(1.0));
    return vec4(col, 1.0);
}
