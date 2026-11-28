// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
// Rects filled with one colour, replacing what was there: the damaged part
// of the canvas cleared before it is drawn again.

struct Fill {
    dst: vec4<f32>,
    color: vec4<f32>,
}

@group(0) @binding(1) var<storage, read> fills: array<Fill>;

struct Out {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) i: u32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @builtin(instance_index) i: u32) -> Out {
    let d = fills[i].dst;
    var o: Out;
    o.pos = to_clip(d.xy + corner(vi) * d.zw);
    o.i = i;
    return o;
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return fills[in.i].color;
}
