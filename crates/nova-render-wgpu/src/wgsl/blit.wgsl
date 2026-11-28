// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// The canvas onto the caller's target, as it is. A target that encodes
// sRGB on write gets the canvas decoded first, so its bytes stay the
// canvas's: NovaOS blends in the encoded values, and so does the canvas.
// While a new theme opens over the old one, the old frame (`old`) is
// still drawn over the canvas outside a growing circle, with the edge
// NovaOS's `reveal` shader gives it, or all of it fading.

struct Blit {
    // 1: the target encodes sRGB.
    srgb: vec4<f32>,
    // x, y, radius (physical px) and the kind: 0 none, 1 circle, 2 fade
    // (the old frame's opacity in the radius).
    uncover: vec4<f32>,
}

@group(0) @binding(0) var<uniform> blit: Blit;
@group(0) @binding(1) var canvas: texture_2d<f32>;
@group(0) @binding(2) var old: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    // One triangle over the whole target.
    let uv = vec2(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

fn decode(c: f32) -> f32 {
    return select(pow((c + 0.055) / 1.055, 2.4), c / 12.92, c <= 0.04045);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    var c = textureLoad(canvas, vec2<i32>(pos.xy), 0);
    let kind = blit.uncover.w;
    if (kind > 0.5) {
        var a = blit.uncover.z;
        if (kind < 1.5) {
            a = clamp(length(pos.xy - blit.uncover.xy) - blit.uncover.z + 0.5, 0.0, 1.0);
        }
        let o = textureLoad(old, vec2<i32>(pos.xy), 0);
        c = o * a + c * (1.0 - a);
    }
    if (blit.srgb.x > 0.0) {
        return vec4(decode(c.r), decode(c.g), decode(c.b), c.a);
    }
    return c;
}
