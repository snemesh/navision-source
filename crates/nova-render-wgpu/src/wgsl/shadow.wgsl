// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// CSS `box-shadow` of a rounded rect, cut out where the casting shape is:
// nova-render's SHADOW (shaders.rs) in WGSL, evaluated where it lands
// instead of baked into slices (the same values; see shadow.rs).

struct Shadow {
    // Where it is drawn on the canvas, physical px (whole).
    dst: vec4<f32>,
    // The origin the shape is measured from (xy), physical px.
    origin: vec4<f32>,
    // The shadow's box and the casting shape, relative to `origin`.
    bx: vec4<f32>,
    cut: vec4<f32>,
    color: vec4<f32>,
    // radius, cut_radius, sigma, alpha
    p0: vec4<f32>,
}

@group(0) @binding(1) var<storage, read> shadows: array<Shadow>;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> Out {
    let d = shadows[i].dst;
    var o: Out;
    o.pos = to_clip(d.xy + corner(vi) * d.zw);
    o.i = i;
    return o;
}

fn gauss(x: f32, s: f32) -> f32 { return exp(-(x * x) / (2.0 * s * s)) / (2.5066283 * s); }

fn erf2(x0: vec2<f32>) -> vec2<f32> {
    let s = sign(x0);
    let a = abs(x0);
    var x = 1.0 + (0.278393 + (0.230389 + 0.078108 * (a * a)) * a) * a;
    x *= x;
    return s - s / (x * x);
}

fn shadow_x(x: f32, y: f32, s: f32, c: f32, hs: vec2<f32>) -> f32 {
    let delta = min(hs.y - c - abs(y), 0.0);
    let curved = hs.x - c + sqrt(max(0.0, c * c - delta * delta));
    let integral = 0.5 + 0.5 * erf2((x + vec2(-curved, curved)) * (sqrt(0.5) / s));
    return integral.y - integral.x;
}

fn shadow_box(p: vec2<f32>, s: f32, c: f32, hs: vec2<f32>) -> f32 {
    let lo = p.y - hs.y;
    let hi = p.y + hs.y;
    let start = clamp(-3.0 * s, lo, hi);
    let end = clamp(3.0 * s, lo, hi);
    let st = (end - start) / 4.0;
    var y = start + st * 0.5;
    var v = 0.0;
    for (var i = 0; i < 4; i++) {
        v += shadow_x(p.x, p.y - y, s, c, hs) * gauss(y, s) * st;
        y += st;
    }
    return v;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let u = shadows[in.i];
    let radius = u.p0.x;
    let cut_radius = u.p0.y;
    let sigma = u.p0.z;
    let alpha = u.p0.w;
    let p = in.pos.xy - u.origin.xy;
    // Under the casting shape the shadow is cut out whole.
    let dc = rbox(p - (u.cut.xy + u.cut.zw * 0.5), u.cut.zw * 0.5, cut_radius);
    if (dc < -0.5) { discard; }
    let hs = u.bx.zw * 0.5;
    let q = p - (u.bx.xy + hs);
    var a: f32;
    if (sigma < 0.5) {
        a = clamp(0.5 - rbox(q, hs, radius), 0.0, 1.0);
    } else {
        a = shadow_box(q, sigma, min(radius, min(hs.x, hs.y)), hs);
    }
    a *= clamp(dc + 0.5, 0.0, 1.0);
    return u.color * a * alpha;
}
