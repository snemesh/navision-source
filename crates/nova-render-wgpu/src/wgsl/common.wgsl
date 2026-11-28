// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// Shared by every shape: the canvas size, the quad an instance covers and
// the helpers the GLSL of nova-render has in its HEADER, line for line.

struct Globals {
    // The canvas, physical px.
    size: vec2<f32>,
    pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> globals: Globals;

// Corner `vi` of a quad drawn as two triangles.
fn corner(vi: u32) -> vec2<f32> {
    var c = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    return c[vi];
}

// A point of the canvas (physical px, y down) in clip space.
fn to_clip(px: vec2<f32>) -> vec4<f32> {
    return vec4(px.x / globals.size.x * 2.0 - 1.0, 1.0 - px.y / globals.size.y * 2.0, 0.0, 1.0);
}

// Signed distance to a rounded box of half size `b` and corner `r` about the origin.
fn rbox(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2(r);
    return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

// Premultiplied `s` over `d`.
fn over(s: vec4<f32>, d: vec4<f32>) -> vec4<f32> {
    return s + d * (1.0 - s.a);
}
