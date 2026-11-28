// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// A texture drawn into a rect: pictures (premultiplied RGBA), text (white
// coverage in any ink) and other programs' windows (their bottom corners
// rounded, as nova-render's CLIP_TEXTURE does).

struct Image {
    // Where on the canvas, physical px.
    dst: vec4<f32>,
    // The part of the texture, in texture coordinates (x y w h).
    src: vec4<f32>,
    // Premultiplied colour of the coverage; a < 0: the texture's own colours.
    ink: vec4<f32>,
    // alpha, bottom corner radius (physical px), opaque (1: ignore the texture's alpha)
    p0: vec4<f32>,
    // A circle that cuts it, physical px (x y radius side): side 1 shows
    // its inside, -1 its outside, 0 no cut (a new tab's screen opening).
    cut: vec4<f32>,
}

@group(0) @binding(1) var<storage, read> images: array<Image>;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var smp: sampler;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> Out {
    let d = images[i].dst;
    var o: Out;
    o.pos = to_clip(d.xy + corner(vi) * d.zw);
    o.i = i;
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let u = images[in.i];
    let t = (in.pos.xy - u.dst.xy) / u.dst.zw;
    var c = textureSampleLevel(tex, smp, u.src.xy + t * u.src.zw, 0.0);
    if (u.p0.z > 0.0) { c = vec4(c.rgb, 1.0); }
    if (u.ink.a >= 0.0) { c = u.ink * c.a; }
    var cover = 1.0;
    let radius = u.p0.y;
    if (radius > 0.0) {
        let p = t * u.dst.zw;
        let q = vec2(min(p.x, u.dst.z - p.x), u.dst.w - p.y);
        if (q.x < radius && q.y < radius) {
            let d = length(vec2(radius - q.x, radius - q.y)) - radius;
            cover = clamp(0.5 - d, 0.0, 1.0);
        }
    }
    if (u.cut.w != 0.0) {
        // A pixel of soft edge, as nova-render's circle.
        let d = length(in.pos.xy - u.cut.xy) - u.cut.z;
        cover *= clamp(0.5 - d * u.cut.w, 0.0, 1.0);
    }
    return c * u.p0.x * cover;
}
