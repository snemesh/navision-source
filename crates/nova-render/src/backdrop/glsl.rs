// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The GLSL of glass: the blur along one axis, and the finish that rounds
//! the blurred backdrop off, saturates it and bends its edge.

/// Texture shader: a gaussian blur of `sigma` texels along `dir` (one
/// texel, texture coordinates), taps up to `reach` texels out.
pub(super) const BLUR: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform vec2 dir;
uniform float sigma;
uniform float reach;

void main() {
    vec4 sum = vec4(0.0);
    float total = 0.0;
    for (int i = -12; i <= 12; i++) {
        float x = float(i);
        if (abs(x) > reach) continue;
        float w = exp(-0.5 * x * x / (sigma * sigma));
        sum += texture2D(tex, v_coords + dir * x) * w;
        total += w;
    }
    gl_FragColor = sum / total * alpha;
}
"#;

/// Texture shader: the blurred backdrop with its colours `saturate` times
/// as strong, only inside the glass (`inner`: x0 y0 x1 y1 in texture
/// coordinates, `clip_size` physical px), its corners rounded by
/// `clip_radius`. With a `lens` (physical px), within 0.9 of half its
/// height from the edge each point shows what lies further in along the
/// edge's normal, `lens` at the edge itself, on the profile of a circle:
/// the kit's `lensURL` displacement map. Over it, in `veil_box` (x0 y0 x1
/// y1, pixels of the glass), the colour `veil` (premultiplied): the fill
/// of a plate that leaves that middle out.
pub(super) const FINISH: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform vec4 inner;
uniform vec2 clip_size;
uniform float clip_radius;
// Not `saturate`: NVIDIA's compiler keeps that name for its own built-in.
uniform float satur;
uniform float lens;
uniform vec4 veil;
uniform vec4 veil_box;

void main() {
    vec2 half_size = clip_size * 0.5;
    vec2 per_px = (inner.zw - inner.xy) / clip_size;
    // The glass is drawn 1:1: at the centre of its pixel, whatever part of
    // it is drawn again (a damaged rect gives the coordinates other last bits).
    vec2 p = floor((v_coords - inner.xy) / per_px) + 0.5 - half_size;
    vec2 q = abs(p) - (half_size - vec2(clip_radius));
    float m = max(q.x, q.y);
    // Within the straight edges the distance needs no root: the same value.
    float d = m < 0.0 ? m - clip_radius : length(max(q, 0.0)) + min(m, 0.0) - clip_radius;
    vec2 uv = inner.xy + (p + half_size) * per_px;
    if (lens > 0.0) {
        float band = 0.9 * min(half_size.x, half_size.y);
        float t = clamp(1.0 + d / band, 0.0, 1.0);
        float m = 1.0 - sqrt(1.0 - t * t);
        vec2 n = (q.x > 0.0 && q.y > 0.0) ? normalize(q) : (q.x > q.y ? vec2(1.0, 0.0) : vec2(0.0, 1.0));
        uv -= sign(p) * n * m * lens * per_px;
    }
    vec4 c = texture2D(tex, uv);
    float l = dot(c.rgb, vec3(0.2126, 0.7152, 0.0722));
    c.rgb = clamp(mix(vec3(l), c.rgb, satur), 0.0, c.a);
    // The fill of the plate over the glass, in the middle that plate
    // leaves out (whole pixels: `p + half_size` is a pixel's centre).
    vec2 at = p + half_size;
    if (veil.a > 0.0 && alpha >= 1.0 && at.x > veil_box.x && at.x < veil_box.z && at.y > veil_box.y && at.y < veil_box.w) {
        c = veil + c * (1.0 - veil.a);
    }
    gl_FragColor = c * alpha * clamp(0.5 - d, 0.0, 1.0);
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

/// Texture shader: a pane finished once ([`FINISH`] into a texture of its
/// own size) drawn 1:1 as it was made.
pub(super) const COPY: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif

void main() {
    gl_FragColor = texture2D(tex, v_coords) * alpha;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;
