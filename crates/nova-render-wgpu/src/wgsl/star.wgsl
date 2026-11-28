// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// A star of the wallpaper's dust: nova-render's STAR (shaders.rs), a soft
// white dot, premultiplied, one instance per star.

struct Star {
    // The element on the canvas, physical px (whole).
    dst: vec4<f32>,
    // xy: the element's size as the shader measures it; z: the radius
    // (physical px); w: px_scale.
    p0: vec4<f32>,
    // x: how bright.
    p1: vec4<f32>,
}

@group(0) @binding(1) var<storage, read> stars: array<Star>;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> Out {
    let d = stars[i].dst;
    var o: Out;
    o.pos = to_clip(d.xy + corner(vi) * d.zw);
    o.i = i;
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let u = stars[in.i];
    let v = (in.pos.xy - u.dst.xy) / u.dst.zw;
    let p = (v - vec2(0.5)) * u.p0.xy;
    let d = length(p);
    let r0 = u.p0.z;
    let s = u.p0.w;
    // GLSL's smoothstep(r0 + 0.8 s, r0 - 0.4 s, d), its edges the wrong way
    // round on purpose: written out, as WGSL leaves that case undefined.
    let t = clamp((d - (r0 + 0.8 * s)) / (-1.2 * s), 0.0, 1.0);
    let a = t * t * (3.0 - 2.0 * t);
    return vec4(a * u.p1.x);
}
