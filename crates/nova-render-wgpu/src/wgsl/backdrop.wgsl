// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// Frosted glass: what lies under it gathered small over its opaque
// ground, halved, blurred across and down (nova-render's backdrop/glsl.rs
// BLUR), then drawn back rounded, richer and bent at the edge (FINISH).

struct Step {
    // gather: the area on the canvas (x y w h, physical px), then the canvas size;
    // blur: dir (texels, texture coordinates), sigma, reach.
    a: vec4<f32>,
    b: vec4<f32>,
    // The ground under it all (premultiplied, opaque), for gather.
    ground: vec4<f32>,
    // The size of the texture drawn into, texels.
    out: vec4<f32>,
}

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var src: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

// What is under the glass, a texel per `pre`×`pre` pixels of the area, over
// the ground; outside the canvas only the ground (nothing was drawn there).
@fragment
fn fs_gather(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let area = step.a;
    let canvas = step.b.xy;
    let at = area.xy + pos.xy / step.out.xy * area.zw;
    if (at.x < 0.0 || at.y < 0.0 || at.x > canvas.x || at.y > canvas.y) { return step.ground; }
    let c = textureSampleLevel(src, smp, at / canvas, 0.0);
    return c + step.ground * (1.0 - c.a);
}

// Each texel the mean of the four under it.
@fragment
fn fs_half(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return textureSampleLevel(src, smp, pos.xy / step.out.xy, 0.0);
}

// A gaussian of `sigma` texels along `dir`, taps up to `reach` out.
@fragment
fn fs_blur(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / step.out.xy;
    let dir = step.a.xy;
    let sigma = step.a.z;
    let reach = step.a.w;
    var sum = vec4(0.0);
    var total = 0.0;
    for (var i = -12; i <= 12; i++) {
        let x = f32(i);
        if (abs(x) > reach) { continue; }
        let w = exp(-0.5 * x * x / (sigma * sigma));
        sum += textureSampleLevel(src, smp, uv + dir * x, 0.0) * w;
        total += w;
    }
    return sum / total;
}
