// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A frame drawn only outside a circle: the screen as it was before the
//! theme changed, over the new one growing through its hole.

use super::Painter;
use crate::Clipped;
use smithay::{
    backend::renderer::{element::Element, gles::Uniform},
    utils::Scale,
};

/// Texture shader: what lies outside the circle at `centre` of `radius`
/// (physical px, element relative), its edge smoothed over a pixel.
pub(super) const REVEAL: &str = r#"#version 100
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
uniform vec2 centre;
uniform float radius;

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    float d = length(v_coords * clip_size - centre) - radius;
    gl_FragColor = color * alpha * clamp(d + 0.5, 0.0, 1.0);
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

impl Painter {
    /// `inner` with the circle at `centre` of `radius` (logical px, element
    /// relative) cut out of it.
    pub fn reveal<E: Element>(&self, inner: E, centre: (f32, f32), radius: f32, scale: f64) -> Clipped<E> {
        let size = inner.geometry(Scale::from(scale)).size;
        let s = scale as f32;
        let uniforms = vec![
            Uniform::new("clip_size", (size.w as f32, size.h as f32)),
            Uniform::new("centre", (centre.0 * s, centre.1 * s)),
            Uniform::new("radius", radius.max(0.0) * s),
        ];
        Clipped::new(inner, self.programs.reveal.clone(), uniforms, 0)
    }
}
