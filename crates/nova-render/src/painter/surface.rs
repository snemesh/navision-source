// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Client surfaces drawn through shaders of NovaOS: a dialog rounded to its
//! window geometry inside its buffer (the client's own shadow cut away, the
//! shell's drawn under it instead), and a window darkened under the scrim of
//! a modal dialog, only where it has pixels (its own rounded corners and
//! shadow stay its own).

use super::Painter;
use crate::Clipped;
use nova_theme::Color;
use smithay::{
    backend::renderer::{element::Element, gles::Uniform},
    utils::{Physical, Rectangle, Scale},
};

/// Texture shader: only what is inside `clip_rect` of the element, its
/// corners rounded by `clip_radius` (physical px, element relative).
pub(super) const ROUND_INSIDE: &str = r#"#version 100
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
uniform vec2 clip_size;
uniform vec4 clip_rect;
uniform float clip_radius;

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    vec2 half_size = clip_rect.zw * 0.5;
    vec2 p = v_coords * clip_size - clip_rect.xy - half_size;
    vec2 q = abs(p) - (half_size - vec2(clip_radius));
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - clip_radius;
    gl_FragColor = color * alpha * clamp(0.5 - d, 0.0, 1.0);
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

/// Texture shader: the pixels under a scrim `shade` (premultiplied, its
/// alpha how much it takes), within each pixel's own coverage.
pub(super) const SHADE: &str = r#"#version 100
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
uniform vec4 shade;

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    color.rgb = color.rgb * (1.0 - shade.a) + shade.rgb * color.a;
    gl_FragColor = color * alpha;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

impl Painter {
    /// `inner` cut to `rect` (element relative, physical px) with its
    /// corners rounded by `radius` logical px.
    pub fn round_inside<E: Element>(&self, inner: E, rect: Rectangle<i32, Physical>, radius: f32, scale: f64) -> Clipped<E> {
        let size = inner.geometry(Scale::from(scale)).size;
        let r = radius * scale as f32;
        let rect_f = (rect.loc.x as f32, rect.loc.y as f32, rect.size.w as f32, rect.size.h as f32);
        let uniforms = vec![
            Uniform::new("clip_size", (size.w as f32, size.h as f32)),
            Uniform::new("clip_rect", rect_f),
            Uniform::new("clip_radius", r.min(rect_f.2 / 2.0).min(rect_f.3 / 2.0)),
        ];
        Clipped::inside(inner, self.programs.round.clone(), uniforms, rect, r.ceil() as i32)
    }

    /// `inner` under `scrim` taken at `level` (0 to 1) of its strength.
    pub fn shade<E: Element>(&self, inner: E, scrim: Color, level: f32) -> Clipped<E> {
        let k = (scrim.a * level).clamp(0.0, 1.0);
        let uniforms = vec![Uniform::new("shade", (scrim.r * k, scrim.g * k, scrim.b * k, k))];
        Clipped::new(inner, self.programs.shade.clone(), uniforms, 0)
    }
}
