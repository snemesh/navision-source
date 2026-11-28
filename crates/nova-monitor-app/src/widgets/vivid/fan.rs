// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picture of «Вентиляторы»: a case fan as it looks — a rounded
//! square frame with four screws, a dark shroud, seven swept blades and a
//! hub catching the light. The faster it runs, the more its blades melt
//! into a blurred disc, as a real one's do to the eye.

use crate::ui::chart::{bitmap, gradient, sk};
use nova_paint::Bitmap;
use nova_theme::Color;
use tiny_skia::{FillRule, GradientStop, Paint, PathBuilder, Pixmap, Point, RadialGradient, SpreadMode, Stroke, Transform};

/// Blades, and the angle between them.
const BLADES: usize = 7;
/// Revolutions a minute where the blades are all blur: a case fan's top.
pub const BLUR_RPM: f32 = 2400.0;

/// The fan's colours: its frame, shroud, blades and blur.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub frame: Color,
    pub rim: Color,
    pub shroud: [Color; 2],
    pub blades: [Color; 2],
    pub hub: [Color; 3],
}

impl Look {
    pub fn of(dark: bool, blades: [Color; 2]) -> Look {
        if dark {
            Look {
                frame: Color::hex(0x1A1E36),
                rim: Color::WHITE.with_alpha(0.10),
                shroud: [Color::hex(0x0E1022), Color::hex(0x23284A)],
                blades,
                hub: [Color::hex(0xF4F6FF), Color::hex(0x9AA3C4), Color::hex(0x4A5070)],
            }
        } else {
            Look {
                frame: Color::hex(0xE9ECF6),
                rim: Color::hex(0x1A1E36).with_alpha(0.10),
                shroud: [Color::hex(0xC9CFE4), Color::hex(0xDDE2F1)],
                blades,
                hub: [Color::WHITE, Color::hex(0xC3C9DE), Color::hex(0x7C84A3)],
            }
        }
    }
}

/// The fan `px` square at `k` px a logical px, turned `turn` turns, at
/// `speed` 0..=1 of [`BLUR_RPM`].
pub fn picture(px: u32, k: f32, turn: f32, speed: f32, look: Look) -> Option<Bitmap> {
    let mut pm = Pixmap::new(px.max(1), px.max(1))?;
    let s = pm.width() as f32;
    let u = s / 100.0;
    let speed = speed.clamp(0.0, 1.0);
    // The frame and its screws.
    let frame = rounded(1.0 * u, 98.0 * u, 18.0 * u)?;
    pm.fill_path(&frame, &solid(look.frame), FillRule::Winding, Transform::identity(), None);
    pm.stroke_path(&frame, &solid(look.rim), &Stroke { width: k.max(1.0), ..Default::default() }, Transform::identity(), None);
    for (x, y) in [(11.0, 11.0), (89.0, 11.0), (11.0, 89.0), (89.0, 89.0)] {
        circle(&mut pm, (x * u, y * u), 3.2 * u, &radial((x * u - u, y * u - u), 3.2 * u, &[(0.0, look.hub[1]), (1.0, look.hub[2])]));
    }
    // The shroud, darker inside.
    circle(&mut pm, (50.0 * u, 50.0 * u), 44.0 * u, &radial((50.0 * u, 50.0 * u), 44.0 * u, &[(0.6, look.shroud[0]), (1.0, look.shroud[1])]));
    // The blades fade as they blur.
    let blade = blade(u)?;
    let mut paint = gradient((30.0 * u, 10.0 * u), (90.0 * u, 50.0 * u), &[(0.0, look.blades[0]), (1.0, look.blades[1])]);
    paint.shader.apply_opacity(1.0 - 0.55 * speed);
    for i in 0..BLADES {
        let t = Transform::from_rotate_at(turn * 360.0 + i as f32 * 360.0 / BLADES as f32, 50.0 * u, 50.0 * u);
        pm.fill_path(&blade, &paint, FillRule::Winding, t, None);
    }
    // The blur: a ring where the blades sweep, stronger the faster.
    if speed > 0.02 {
        let c = look.blades[0];
        let stops = [(0.3, c.with_alpha(0.0)), (0.75, c.with_alpha(0.55 * speed)), (1.0, c.with_alpha(0.15 * speed))];
        circle(&mut pm, (50.0 * u, 50.0 * u), 41.0 * u, &radial((50.0 * u, 50.0 * u), 41.0 * u, &stops));
    }
    // The hub, lit from the top left.
    circle(&mut pm, (50.0 * u, 50.0 * u), 12.0 * u, &radial((46.0 * u, 44.0 * u), 14.0 * u, &[(0.0, look.hub[0]), (0.5, look.hub[1]), (1.0, look.hub[2])]));
    Some(bitmap(pm))
}

/// One blade on a 100 × 100 fan at `u` px a unit: from the hub out to the
/// shroud, swept with the turn, its tip along the shroud's circle.
fn blade(u: f32) -> Option<tiny_skia::Path> {
    let p = |x: f32, y: f32| (x * u, y * u);
    let mut pb = PathBuilder::new();
    let start = p(48.2, 37.1);
    pb.move_to(start.0, start.1);
    let (c, e) = (p(52.8, 23.1), p(70.5, 14.5));
    pb.quad_to(c.0, c.1, e.0, e.1);
    arc(&mut pb, 41.0 * u, 50.0 * u, -60.0, -26.0);
    let (c, e) = (p(70.1, 31.9), p(54.9, 37.9));
    pb.quad_to(c.0, c.1, e.0, e.1);
    arc(&mut pb, 13.0 * u, 50.0 * u, -68.0, -98.0);
    pb.close();
    pb.finish()
}

/// An arc of radius `r` about (`c`, `c`) from `from`° to `to`° (from +x,
/// clockwise on screen) as one cubic: the blade's arcs are under 40°.
fn arc(pb: &mut PathBuilder, r: f32, c: f32, from: f32, to: f32) {
    let (a, b) = (from.to_radians(), to.to_radians());
    let h = 4.0 / 3.0 * ((b - a) / 4.0).tan();
    let (p0, p3) = ((c + r * a.cos(), c + r * a.sin()), (c + r * b.cos(), c + r * b.sin()));
    let p1 = (p0.0 - h * r * a.sin(), p0.1 + h * r * a.cos());
    let p2 = (p3.0 + h * r * b.sin(), p3.1 - h * r * b.cos());
    pb.line_to(p0.0, p0.1);
    pb.cubic_to(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1);
}

/// A square from `at` `size` across with corners of `r`.
fn rounded(at: f32, size: f32, r: f32) -> Option<tiny_skia::Path> {
    let (x0, x1) = (at, at + size);
    let mut pb = PathBuilder::new();
    let q = r * (1.0 - 0.5523);
    pb.move_to(x0 + r, x0);
    pb.line_to(x1 - r, x0);
    pb.cubic_to(x1 - q, x0, x1, x0 + q, x1, x0 + r);
    pb.line_to(x1, x1 - r);
    pb.cubic_to(x1, x1 - q, x1 - q, x1, x1 - r, x1);
    pb.line_to(x0 + r, x1);
    pb.cubic_to(x0 + q, x1, x0, x1 - q, x0, x1 - r);
    pb.line_to(x0, x0 + r);
    pb.cubic_to(x0, x0 + q, x0 + q, x0, x0 + r, x0);
    pb.close();
    pb.finish()
}

fn circle(pm: &mut Pixmap, c: (f32, f32), r: f32, paint: &Paint) {
    let mut pb = PathBuilder::new();
    pb.push_circle(c.0, c.1, r);
    if let Some(path) = pb.finish() {
        pm.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn solid(color: Color) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Default::default() };
    p.set_color(sk(color));
    p
}

/// A radial gradient about `c` out to `r`.
fn radial(c: (f32, f32), r: f32, stops: &[(f32, Color)]) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let list = stops.iter().map(|&(p, c)| GradientStop::new(p, sk(c))).collect();
    let at = Point::from_xy(c.0, c.1);
    match RadialGradient::new(at, 0.0, at, r, list, SpreadMode::Pad, Transform::identity()) {
        Some(shader) => paint.shader = shader,
        None => paint.set_color(sk(stops.last().map_or(Color::WHITE, |s| s.1))),
    }
    paint
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINT: [Color; 2] = [Color::hex(0xB5F2D6), Color::hex(0x2FA57C)];

    /// The alpha at (x, y) of 0..100 on a fan of `px`.
    fn alpha(b: &Bitmap, px: u32, x: f32, y: f32) -> u8 {
        let (i, j) = ((x / 100.0 * px as f32) as u32, (y / 100.0 * px as f32) as u32);
        b.rgba[((j * px + i) * 4 + 3) as usize]
    }

    fn green(b: &Bitmap, px: u32, x: f32, y: f32) -> i32 {
        let (i, j) = ((x / 100.0 * px as f32) as u32, (y / 100.0 * px as f32) as u32);
        let p = &b.rgba[((j * px + i) * 4) as usize..][..4];
        p[1] as i32 - p[0] as i32
    }

    #[test]
    fn a_fan_fills_its_square_frame_corners_and_all() {
        let b = picture(100, 1.0, 0.0, 0.0, Look::of(true, MINT)).expect("a picture");
        assert_eq!((b.width, b.height), (100, 100));
        assert_eq!(alpha(&b, 100, 50.0, 50.0), 255, "the hub");
        assert_eq!(alpha(&b, 100, 6.0, 50.0), 255, "the frame outside the shroud");
        assert_eq!(alpha(&b, 100, 0.2, 0.2), 0, "rounded corners");
    }

    #[test]
    fn its_blades_blur_into_a_disc_as_it_speeds_up() {
        let px = 200;
        // Around the fan where the blades sweep: blades and gaps when
        // still, an even disc when fast.
        let spread = |speed: f32| {
            let b = picture(px, 2.0, 0.0, speed, Look::of(true, MINT)).expect("a picture");
            let g: Vec<i32> = (0..360).map(|a| (a as f32).to_radians()).map(|a| green(&b, px, 50.0 + 30.0 * a.cos(), 50.0 + 30.0 * a.sin())).collect();
            g.iter().max().unwrap_or(&0) - g.iter().min().unwrap_or(&0)
        };
        let (still, fast) = (spread(0.0), spread(1.0));
        assert!(fast * 2 < still, "blades stand out still ({still}), blur together fast ({fast})");
    }

    #[test]
    fn the_light_look_has_a_light_frame() {
        let b = picture(100, 1.0, 0.0, 0.0, Look::of(false, MINT)).expect("a picture");
        let p = &b.rgba[((50 * 100 + 4) * 4) as usize..][..3];
        assert!(p.iter().all(|&c| c > 200), "{p:?}");
    }
}
