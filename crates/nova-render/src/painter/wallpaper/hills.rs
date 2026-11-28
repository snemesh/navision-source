// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper «Холмы»: overlapping glass hills with lit rims over a
//! pastel sky, after the sample the user chose (a macOS lock screen). Still:
//! it is baked whole once per look, per pixel, so its rims stay a sharp
//! pixel on any screen; its GLSL is shared with Settings' miniature.

use super::*;

/// GLSL of the hills: `vec3 hills(vec2 uv)` from `c0`–`c4` (blue, violet,
/// peach, pink, the pale light at the top), `px_size` and `dark`. Each
/// hill's outline is a curve, its rim a distance from it: vector, not a
/// picture. Where the hills stand and how their sides fall were fitted by
/// least squares to points on the sample's outlines (peaks at shares of
/// the width and height; sides as heights per height).
macro_rules! wallpaper_hills {
    () => {
        r#"
// How the sides of a hill fall away from its peak: rounded over HILL_R
// (a share of the height), then steepening as a power HILL_Q of the
// distance. Fitted by least squares to the outlines of the sample.
const float HILL_Q = 0.6;
const float HILL_R = 0.045;
// HILL_R squared, HILL_R to the power 2 HILL_Q, and the scale that makes a
// side fall about k heights per height near the peak: 2 HILL_Q HILL_R^(2 HILL_Q - 1).
const float HILL_R2 = 0.002025;
const float HILL_RQ = 0.024202;
const float HILL_N = 0.645392;

// White over col by a (light: less of it in the dark).
vec3 hill_light(vec3 col, float a) {
    return mix(col, vec3(1.0), a * mix(1.0, 0.45, dark));
}

// One glass hill over col: its rounded peak at top (x a share of the
// width, y of the height), its sides falling at s (left, right).
// Frosted glass from hi at the peak to lo at the bottom, a soft light
// inside its edge and a thin bright rim, about a pixel at 1080p and
// sharp at any size: the outline is a distance, not a picture.
vec3 hill_over(vec3 col, vec2 uv, vec2 top, vec2 s, vec3 hi, vec3 lo, float asp) {
    float px = max(px_size.y / 1080.0, 0.5);
    // Far enough above the peak that not even its rim's glow reaches.
    if ((top.y - uv.y) * px_size.y > 12.0 * px) return col;
    float dx = (uv.x - top.x) * asp;
    float k = (dx < 0.0 ? s.x : s.y) / HILL_N;
    float r = dx * dx + HILL_R2;
    float p = pow(r, HILL_Q - 1.0);
    // The outline and its slope, one power for both.
    float y = top.y + k * (p * r - HILL_RQ);
    float slope = k * HILL_Q * p * 2.0 * dx;
    // Signed distance to the outline in pixels, negative inside.
    float d = (y - uv.y) * inversesqrt(1.0 + slope * slope) * px_size.y;
    float ad = abs(d) / px;
    float t = clamp((uv.y - top.y) / max(1.0 - top.y, 0.05), 0.0, 1.0);
    float inside = clamp(0.5 - d / px, 0.0, 1.0);
    vec3 glass = mix(hi, lo * mix(1.0, 0.8, dark), smoothstep(0.0, 0.85, t));
    col = mix(col, glass, mix(0.55, 0.62, dark) * inside);
    if (ad > 60.0) return col;
    float edge = d < 0.0 ? exp(-ad / 10.0) : 0.0;
    col = hill_light(col, edge * 0.10 * (1.0 - 0.7 * t));
    float rim = clamp(1.0 - ad / 1.1, 0.0, 1.0) + exp(-ad / 1.8) * 0.18;
    return hill_light(col, clamp(rim, 0.0, 1.0) * 0.85 * (1.0 - 0.7 * smoothstep(0.05, 1.0, t)));
}

// The palette: c0 blue, c1 violet, c2 peach, c3 pink, c4 the pale light
// at the top. The sky runs from blue at the upper left through the light
// to pink and peach on the right, violet low down.
vec3 hills_sky(vec2 uv) {
    vec3 col = mix(hill_light(c0.rgb, 0.3), hill_light(mix(c3.rgb, c2.rgb, 0.5), 0.25), smoothstep(0.05, 1.0, uv.x * 0.9 + uv.y * 0.1));
    col = mix(col, c4.rgb, exp(-dot(uv - vec2(0.45, -0.05), uv - vec2(0.45, -0.05)) / 0.12) * 0.85);
    col = mix(col, hill_light(c1.rgb, 0.3), smoothstep(0.3, 1.0, uv.y) * 0.5);
    // The night sky is deeper than the hills, which catch what light there is.
    return col * mix(1.0, 0.55, dark);
}

vec3 hills(vec2 uv) {
    float asp = px_size.x / px_size.y;
    vec3 col = hills_sky(uv);
    col = hill_over(col, uv, vec2(0.475, 0.073), vec2(1.6, 0.68), hill_light(c0.rgb, 0.3), mix(c0.rgb, c1.rgb, 0.35), asp);
    col = hill_over(col, uv, vec2(0.2525, 0.155), vec2(1.48, 0.68), hill_light(c1.rgb, 0.4), c1.rgb, asp);
    col = hill_over(col, uv, vec2(0.6825, 0.247), vec2(1.36, 0.6), hill_light(c3.rgb, 0.35), mix(c3.rgb, c1.rgb, 0.4), asp);
    col = hill_over(col, uv, vec2(0.875, 0.382), vec2(1.06, 0.6), hill_light(mix(c1.rgb, c3.rgb, 0.5), 0.4), mix(c1.rgb, c3.rgb, 0.4), asp);
    col = hill_over(col, uv, vec2(0.1725, 0.41), vec2(1.47, 0.65), c2.rgb, mix(c2.rgb, c1.rgb, 0.6), asp);
    vec2 c = uv - 0.5;
    return col * (1.0 - dot(c, c) * mix(0.04, 0.3, dark));
}
"#
    };
}

/// The hills, whole: the wallpaper ([`Hills`]) and its miniature, its
/// corners rounded to `radius` physical pixels (0 for the wallpaper). The
/// grain of the satin is left out: the hills have no flat run long enough
/// to band.
pub(in crate::painter) const WALLPAPER_HILLS: &str = concat!(
    r#"
uniform vec2 px_size;
uniform vec4 c0;
uniform vec4 c1;
uniform vec4 c2;
uniform vec4 c3;
uniform vec4 c4;
uniform float dark;
uniform float radius;
"#,
    wallpaper_hills!(),
    r#"
void main() {
    vec2 uv = v_coords;
    vec2 h = px_size * 0.5;
    float a = clamp(0.5 - rbox(uv * px_size - h, h, radius), 0.0, 1.0);
    gl_FragColor = vec4(hills(uv), 1.0) * a * alpha;
"#
);

/// The hills' baker: one pass of [`WALLPAPER_HILLS`] over the whole
/// texture, then the still stars over it. Nothing drifts, so there are no
/// strips and no texture of the satin's: those of a satin shown before
/// are let go.
pub(super) struct Hills;

impl Bake for Hills {
    fn bake(&self, painter: &mut Painter, renderer: &mut GlesRenderer, look: &Look<'_>, next: &mut WallTexture, _rows: i32) -> Result<(), GlesError> {
        painter.wall.still = None;
        painter.wall.satin = None;
        let (px, s) = (look.px, look.scale);
        let wall = painter.wall_programs(renderer)?;
        let star = painter.programs.star.clone();
        let full = Rectangle::<f64, Buffer>::from_size((px.0 as f64, px.1 as f64).into());
        let dest = Rectangle::<i32, Physical>::from_size(px.into());
        let mut target = renderer.bind(&mut next.texture)?;
        let mut frame = renderer.render(&mut target, dest.size, Transform::Normal)?;
        let cs = &look.colors;
        // Opaque, with alpha 1 all over: nothing needs clearing first.
        frame.render_pixel_shader_to(
            &wall.hills,
            full,
            dest,
            full.size.to_i32_round(),
            None,
            1.0,
            &[
                Uniform::new("px_scale", 1.0f32),
                Uniform::new("px_size", (px.0 as f32, px.1 as f32)),
                u4("c0", cs[0]),
                u4("c1", cs[1]),
                u4("c2", cs[2]),
                u4("c3", cs[3]),
                u4("c4", cs[4]),
                Uniform::new("dark", if look.dark { 1.0f32 } else { 0.0 }),
                Uniform::new("radius", 0.0f32),
            ],
        )?;
        let a = look.star_alpha();
        for st in look.stars.iter().flat_map(|f| f.iter()).map(|st| &st.star).filter(|st| !st.twinkles) {
            let [x, y, w, h] = st.still_px(s);
            let dest = Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
            let sz = Rectangle::<f64, Buffer>::from_size((dest.size.w as f64, dest.size.h as f64).into());
            frame.render_pixel_shader_to(&star, sz, dest, dest.size.to_logical(1).to_buffer(1, Transform::Normal), None, 1.0, &[Uniform::new("px_scale", 1.0f32), Uniform::new("r0", st.r * s), u4("color", [a, a, a, a])])?;
        }
        let _ = frame.finish()?;
        next.rows = px.1;
        Ok(())
    }

    fn preview<'a>(&self, programs: &'a WallPrograms) -> &'a GlesPixelProgram {
        &programs.hills
    }
}

#[cfg(test)]
mod tests {
    /// The prototype draws «Холмы» with this same GLSL, pasted verbatim.
    #[test]
    fn the_prototype_draws_the_same_hills() {
        const PROTOTYPE: &str = include_str!("../../../../../design/prototype/index.html");
        assert!(PROTOTYPE.contains(wallpaper_hills!()), "design/prototype/index.html: HILLS_GLSL is not wallpaper_hills! verbatim");
    }
}
