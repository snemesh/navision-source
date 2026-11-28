// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// Gaussian convolution, sigma in physical texels, support three sigma.
// Separable as Skia's GPU blur; decal sampling keeps ink out of the border.
struct Data { kernel: vec4<f32>, mapping: vec4<f32> }
@group(0) @binding(0) var<uniform> u: Data;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var smp: sampler;
@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}
fn decal(uv: vec2<f32>, size: vec2<f32>) -> vec4<f32> {
    let half_texel = 0.5 / size;
    let edge = clamp(min(uv, 1.0 - uv) * size + 0.5, vec2(0.0), vec2(1.0));
    return textureSampleLevel(tex, smp, clamp(uv, half_texel, 1.0 - half_texel), 0.0) * edge.x * edge.y;
}
@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(tex));
    let uv = (pos.xy - u.mapping.zw) / size;
    var sum = decal(uv, size);
    var total = 1.0;
    let reach = i32(u.kernel.w);
    // Adjacent taps combine exactly under linear sampling.
    for (var i = 1; i <= reach; i += 2) {
        let x = f32(i);
        let variance = u.kernel.z * u.kernel.z;
        let w1 = exp(-0.5 * x * x / variance);
        var w2 = 0.0;
        if (i + 1 <= reach) { w2 = exp(-0.5 * (x + 1.0) * (x + 1.0) / variance); }
        let weight = w1 + w2;
        if (weight == 0.0) { continue; }
        let offset = u.kernel.xy * (x + w2 / weight) / size;
        sum += (decal(uv + offset, size) + decal(uv - offset, size)) * weight;
        total += 2.0 * weight;
    }
    return sum / total;
}
