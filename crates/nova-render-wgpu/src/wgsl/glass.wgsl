// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// The glass drawn on the canvas from its blurred backdrop: nova-render's
// FINISH (backdrop/glsl.rs) in WGSL, one instance per pane.

struct Glass {
    // The glass on the canvas, physical px (whole).
    dst: vec4<f32>,
    // Its part of the blurred texture, texture coordinates x0 y0 x1 y1.
    inner: vec4<f32>,
    veil: vec4<f32>,
    // x0 y0 x1 y1 in pixels of the glass.
    veil_box: vec4<f32>,
    // clip_radius, saturate, lens (physical px), alpha
    p0: vec4<f32>,
}

@group(0) @binding(1) var<storage, read> glasses: array<Glass>;
@group(1) @binding(0) var blurred: texture_2d<f32>;
@group(1) @binding(1) var lin: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> Out {
    let d = glasses[i].dst;
    var o: Out;
    o.pos = to_clip(d.xy + corner(vi) * d.zw);
    o.i = i;
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let u = glasses[in.i];
    let clip_size = u.dst.zw;
    let clip_radius = u.p0.x;
    let saturate = u.p0.y;
    let lens = u.p0.z;
    let alpha = u.p0.w;
    let half_size = clip_size * 0.5;
    let per_px = (u.inner.zw - u.inner.xy) / clip_size;
    // At the centre of its pixel, 1:1.
    let p = floor(in.pos.xy - u.dst.xy) + 0.5 - half_size;
    let q = abs(p) - (half_size - vec2(clip_radius));
    let m = max(q.x, q.y);
    let d = select(length(max(q, vec2(0.0))) + min(m, 0.0) - clip_radius, m - clip_radius, m < 0.0);
    var uv = u.inner.xy + (p + half_size) * per_px;
    if (lens > 0.0) {
        let band = 0.9 * min(half_size.x, half_size.y);
        let t = clamp(1.0 + d / band, 0.0, 1.0);
        let mm = 1.0 - sqrt(1.0 - t * t);
        let n = select(select(vec2(0.0, 1.0), vec2(1.0, 0.0), q.x > q.y), normalize(q), q.x > 0.0 && q.y > 0.0);
        uv -= sign(p) * n * mm * lens * per_px;
    }
    var c = textureSampleLevel(blurred, lin, uv, 0.0);
    let l = dot(c.rgb, vec3(0.2126, 0.7152, 0.0722));
    c = vec4(clamp(mix(vec3(l), c.rgb, saturate), vec3(0.0), vec3(c.a)), c.a);
    let at = p + half_size;
    let vb = u.veil_box;
    if (u.veil.a > 0.0 && alpha >= 1.0 && at.x > vb.x && at.x < vb.z && at.y > vb.y && at.y < vb.w) {
        c = u.veil + c * (1.0 - u.veil.a);
    }
    return c * alpha * clamp(0.5 - d, 0.0, 1.0);
}
