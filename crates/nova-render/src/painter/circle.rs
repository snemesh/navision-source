// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window's surface drawn only inside or only outside a circle, its
//! bottom corners rounded as a window's content is: a new tab's screen
//! opening over the one before (`nova-comp/src/render/tab_reveal.rs`).
//! Neither claims to hide what is under it, whatever the client marked
//! opaque: the circle's edge moves every frame.

use super::Painter;
use crate::Clipped;
use smithay::{
    backend::renderer::{element::Element, gles::Uniform},
    utils::Scale,
};

/// Texture shader: what lies inside (`inside` 1) or outside (0) the circle
/// at `centre` of `radius` (physical px, element relative), its edge
/// smoothed over a pixel, the element's bottom corners rounded by
/// `clip_radius`.
pub(super) const CIRCLE: &str = r#"#version 100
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
uniform float inside;
uniform float clip_radius;

void main() {
    vec4 color = texture2D(tex, v_coords);
#if defined(NO_ALPHA)
    color = vec4(color.rgb, 1.0);
#endif
    vec2 p = v_coords * clip_size;
    float out_of = clamp(length(p - centre) - radius + 0.5, 0.0, 1.0);
    float cover = mix(out_of, 1.0 - out_of, inside);
    vec2 q = vec2(min(p.x, clip_size.x - p.x), clip_size.y - p.y);
    if (q.x < clip_radius && q.y < clip_radius) {
        float d = length(vec2(clip_radius - q.x, clip_radius - q.y)) - clip_radius;
        cover *= clamp(0.5 - d, 0.0, 1.0);
    }
    gl_FragColor = color * alpha * cover;
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

/// Which side of the circle is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircleSide {
    Inside,
    Outside,
}

impl Painter {
    /// `inner` only on `side` of the circle at `centre` of `radius`
    /// (physical px, element relative), its bottom corners rounded by
    /// `corner` logical px.
    pub fn circle<E: Element>(&self, inner: E, centre: (f32, f32), radius: f32, side: CircleSide, corner: f32, scale: f64) -> Clipped<E> {
        let size = inner.geometry(Scale::from(scale)).size;
        let uniforms = vec![
            Uniform::new("clip_size", (size.w as f32, size.h as f32)),
            Uniform::new("centre", centre),
            Uniform::new("radius", radius.max(0.0)),
            Uniform::new("inside", if side == CircleSide::Inside { 1.0f32 } else { 0.0 }),
            Uniform::new("clip_radius", corner * scale as f32),
        ];
        Clipped::clear(inner, self.programs.circle.clone(), uniforms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shader_takes_every_uniform_the_painter_gives_it() {
        for name in ["clip_size", "centre", "radius", "inside", "clip_radius"] {
            assert!(CIRCLE.lines().any(|l| l.starts_with("uniform ") && l.trim_end_matches(';').ends_with(name)), "{name}");
        }
    }

    #[test]
    fn inside_and_outside_are_the_two_halves_of_one_edge() {
        assert!(CIRCLE.contains("mix(out_of, 1.0 - out_of, inside)"), "the same soft edge on both sides: nothing shows through it, nothing is lost");
    }
}
