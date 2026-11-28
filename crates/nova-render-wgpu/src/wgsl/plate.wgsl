// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// A glass plate: nova-render's PLATE (shaders.rs), the same arithmetic in
// WGSL, one instance per plate read from a storage buffer.

struct Plate {
    // The element on the canvas, physical px (whole).
    dst: vec4<f32>,
    // xy: the element's size as the shader measures it (logical size × scale).
    span: vec4<f32>,
    // The shape inside the element, physical px.
    bx: vec4<f32>,
    // Left out (x0 y0 x1 y1 on the canvas): the middle the glass's veil fills.
    hole: vec4<f32>,
    fill_top: vec4<f32>,
    fill_bottom: vec4<f32>,
    rim: vec4<f32>,
    edge_in: vec4<f32>,
    ring: vec4<f32>,
    sheen: vec4<f32>,
    shade: vec4<f32>,
    lit: vec4<f32>,
    bloom: vec4<f32>,
    glow: vec4<f32>,
    spot: vec4<f32>,
    spot_mid: vec4<f32>,
    outline: vec4<f32>,
    // radius, across, rim_w, edge_w
    p0: vec4<f32>,
    // ring_w, glow_w, spot_at
    p1: vec4<f32>,
    // px_scale, alpha
    p2: vec4<f32>,
}

@group(0) @binding(1) var<storage, read> plates: array<Plate>;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> Out {
    let d = plates[i].dst;
    var o: Out;
    o.pos = to_clip(d.xy + corner(vi) * d.zw);
    o.i = i;
    return o;
}

fn sd(p: vec2<f32>, h: vec2<f32>, r: f32) -> f32 { return rbox(p - h, h, r); }
fn cov(d: f32) -> f32 { return clamp(0.5 - d, 0.0, 1.0); }

// The standard normal CDF (erf after Abramowitz and Stegun, as in SHADOW).
fn phi(x: f32) -> f32 {
    let a = abs(x) * 0.7071068;
    var t = 1.0 + (0.278393 + (0.230389 + 0.078108 * a * a) * a) * a;
    t *= t;
    return 0.5 + 0.5 * sign(x) * (1.0 - 1.0 / (t * t));
}

// Outward normal of the rounded box at `c`, measured from its centre.
fn normal_at(c: vec2<f32>, h: vec2<f32>, r: f32) -> vec2<f32> {
    let s = vec2(select(1.0, -1.0, c.x < 0.0), select(1.0, -1.0, c.y < 0.0));
    let q = abs(c) - h + vec2(r);
    if (q.x > 0.0 && q.y > 0.0) { return normalize(q) * s; }
    return select(vec2(0.0, s.y), vec2(s.x, 0.0), q.x > q.y);
}

// How bright the rim is where the edge faces `n`.
fn facing(n: vec2<f32>) -> f32 {
    var a = max(dot(n, vec2(-0.7071068)), 0.0);
    var b = max(dot(n, vec2(0.7071068)), 0.0);
    a *= a;
    b *= b;
    return 0.18 + 0.82 * a * a + 0.6 * b * b;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let u = plates[in.i];
    let hole = u.hole;
    if (in.pos.x > hole.x && in.pos.x < hole.z && in.pos.y > hole.y && in.pos.y < hole.w) { discard; }
    let radius = u.p0.x;
    let across = u.p0.y;
    let rim_w = u.p0.z;
    let edge_w = u.p0.w;
    let ring_w = u.p1.x;
    let glow_w = u.p1.y;
    let spot_at = u.p1.zw;
    let px_scale = u.p2.x;
    let alpha = u.p2.y;

    let sz = u.bx.zw;
    let p = (in.pos.xy - u.dst.xy) / u.dst.zw * u.span.xy - u.bx.xy;
    let y = clamp(p.y / sz.y, 0.0, 1.0);
    let h = sz * 0.5;
    let r = min(radius, min(h.x, h.y));
    let d = sd(p, h, r);
    let inside = cov(d);
    var col = mix(u.fill_top, u.fill_bottom, mix(y, clamp(p.x / sz.x, 0.0, 1.0), across));
    if (any(u.sheen != vec4(0.0))) { col = over(u.sheen * pow(max(1.0 - 2.0 * y, 0.0), 1.6), col); }
    if (any(u.shade != vec4(0.0))) { col = over(u.shade * pow(max(2.0 * y - 1.0, 0.0), 1.6), col); }
    let bands = max(max(abs(ring_w), abs(edge_w)), abs(rim_w)) * px_scale + 1.0;
    let lights = u.lit.a + u.bloom.a + u.glow.a + u.spot.a;
    if (d < -bands && lights == 0.0) {
        return col * alpha;
    }
    col = over(u.ring * (1.0 - cov(d + ring_w * px_scale)), col);
    col = over(u.edge_in * (1.0 - cov(sd(p + vec2(0.0, edge_w * px_scale), h, r))), col);
    col = over(u.rim * (1.0 - cov(sd(p - vec2(0.0, rim_w * px_scale), h, r))), col);
    if (lights > 0.0) {
        let hh = min(sz.x, sz.y);
        let x = -d;
        let f = facing(normal_at(p - h, h, r));
        let t = length(p - spot_at * sz) / (1.5 * hh);
        col = over(select(mix(u.spot_mid, vec4(0.0), min((t - 0.45) / 0.55, 1.0)), mix(u.spot, u.spot_mid, t / 0.45), t < 0.45), col);
        let gs = max(glow_w * 0.5 * px_scale, 0.001);
        col = over(u.glow * phi(-(x + 0.04 * hh) / gs), col);
        let bs = 0.065 * hh;
        col = over(u.bloom * f * (phi((0.09 * hh - x) / bs) - phi(-x / bs)), col);
        col = over(u.lit * f * (1.0 - cov(d + px_scale)), col);
    }
    let ring_out = clamp(0.5 + 0.5 * px_scale - d, 0.0, 1.0) * clamp(d + 0.5, 0.0, 1.0);
    return over(col * inside, u.outline * ring_out) * alpha;
}
