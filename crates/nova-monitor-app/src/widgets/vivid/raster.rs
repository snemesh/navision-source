// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bright widgets' pictures, rasterised with tiny-skia at the
//! surface's resolution: rings inside rings with a glow, a gauge with its
//! needle, a clock, a fan, a ball of liquid and a mirrored wave. Each takes
//! its size in device pixels and `k` device pixels a logical one; the
//! caller keeps the picture while what it shows stays the same
//! (`ui::chart::Pixels`).

use crate::ui::chart::{arc, bitmap, gradient, sk};
use nova_paint::Bitmap;
use nova_theme::Color;
use tiny_skia::{FillRule, LineCap, Mask, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

/// A glow under a stroke: the same path wider and fainter, twice.
fn glow(pm: &mut Pixmap, path: &Path, color: Color, width: f32, k: f32, cap: LineCap) {
    for (grow, alpha) in [(7.0, 0.10), (3.5, 0.20)] {
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        paint.set_color(sk(color.with_alpha(alpha)));
        pm.stroke_path(path, &paint, &Stroke { width: width + grow * k, line_cap: cap, ..Default::default() }, Transform::identity(), None);
    }
}

fn solid(color: Color) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    paint.set_color(sk(color));
    paint
}

/// Rings one inside the other, `px` square: each (share, light, deep) on a
/// track of its own deep colour, faint; `width` logical px thick, `gap`
/// between them.
pub fn rings(px: u32, k: f32, rings: &[(f32, Color, Color)], width: f32, gap: f32) -> Option<Bitmap> {
    let mut pm = Pixmap::new(px.max(1), px.max(1))?;
    let s = pm.width() as f32;
    let (c, w) = (s / 2.0, width * k);
    let mut r = c - w / 2.0 - 5.0 * k;
    for &(share, light, deep) in rings {
        if r <= w {
            break;
        }
        let mut pb = PathBuilder::new();
        pb.push_circle(c, c, r);
        if let Some(track) = pb.finish() {
            pm.stroke_path(&track, &solid(deep.with_alpha(0.16)), &Stroke { width: w, ..Default::default() }, Transform::identity(), None);
        }
        let share = share.clamp(0.0, 1.0);
        if share > 0.003 {
            let mut pb = PathBuilder::new();
            arc(&mut pb, c, c, r, 0.0, share.min(0.9995));
            if let Some(path) = pb.finish() {
                glow(&mut pm, &path, deep, w, k, LineCap::Round);
                let paint = gradient((c - r, c - r), (c + r, c + r), &[(0.0, light), (1.0, deep)]);
                pm.stroke_path(&path, &paint, &Stroke { width: w, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
            }
        }
        r -= w + gap * k;
    }
    Some(bitmap(pm))
}

/// A gauge `w` × `h`: a half ring from the left to the right, `share` of
/// it in `stops` (cool to hot along it), and a white needle pointing at
/// `share`.
pub fn gauge(w: u32, h: u32, k: f32, share: f32, stops: &[(f32, Color)], track: Color) -> Option<Bitmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let (fw, fh) = (pm.width() as f32, pm.height() as f32);
    let width = 12.0 * k;
    let r = (fw / 2.0 - width).min(fh - width - 4.0 * k).max(width);
    let (cx, cy) = (fw / 2.0, fh - 6.0 * k);
    let half = |pb: &mut PathBuilder, upto: f32| arc(pb, cx, cy, r, 0.75, 0.75 + 0.5 * upto);
    let mut pb = PathBuilder::new();
    half(&mut pb, 1.0);
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, &solid(track), &Stroke { width, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
    }
    let share = share.clamp(0.0, 1.0);
    if share > 0.003 {
        let mut pb = PathBuilder::new();
        half(&mut pb, share);
        if let Some(path) = pb.finish() {
            let hot = stops.iter().rev().find(|(at, _)| *at <= share).map_or(Color::WHITE, |s| s.1);
            glow(&mut pm, &path, hot, width, k, LineCap::Round);
            let paint = gradient((cx - r, 0.0), (cx + r, 0.0), stops);
            pm.stroke_path(&path, &paint, &Stroke { width, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
        }
    }
    // The needle, from the hub towards the arc.
    let a = (0.75 + 0.5 * share) * std::f32::consts::TAU;
    let len = r - width * 1.2;
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy);
    pb.line_to(cx + len * a.sin(), cy - len * a.cos());
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, &solid(Color::WHITE), &Stroke { width: 3.0 * k, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
    }
    let mut pb = PathBuilder::new();
    pb.push_circle(cx, cy, 6.0 * k);
    if let Some(hub) = pb.finish() {
        pm.fill_path(&hub, &solid(Color::WHITE), FillRule::Winding, Transform::identity(), None);
    }
    Some(bitmap(pm))
}

/// Where a clock's hands point, in turns from twelve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hands {
    pub hour: f32,
    pub minute: f32,
    pub second: f32,
}

/// A clock face `px` square: `up` of a ring around it in `ring`'s
/// gradient (how much of the week the machine has run), twelve marks, the
/// hands in `ink` and the second hand in `accent`.
pub fn clock(px: u32, k: f32, hands: Hands, up: f32, ring: [Color; 2], ink: Color, accent: Color) -> Option<Bitmap> {
    let mut pm = Pixmap::new(px.max(1), px.max(1))?;
    let s = pm.width() as f32;
    let c = s / 2.0;
    let rw = 5.0 * k;
    let r = c - rw - 3.0 * k;
    let mut pb = PathBuilder::new();
    pb.push_circle(c, c, r);
    if let Some(path) = pb.finish() {
        pm.stroke_path(&path, &solid(ink.with_alpha(0.08)), &Stroke { width: rw, ..Default::default() }, Transform::identity(), None);
    }
    if up > 0.003 {
        let mut pb = PathBuilder::new();
        arc(&mut pb, c, c, r, 0.0, up.clamp(0.0, 0.9995));
        if let Some(path) = pb.finish() {
            glow(&mut pm, &path, ring[1], rw, k, LineCap::Round);
            let paint = gradient((0.0, 0.0), (s, s), &[(0.0, ring[0]), (1.0, ring[1])]);
            pm.stroke_path(&path, &paint, &Stroke { width: rw, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
        }
    }
    let face = r - rw - 4.0 * k;
    let mut pb = PathBuilder::new();
    pb.push_circle(c, c, face);
    if let Some(path) = pb.finish() {
        pm.fill_path(&path, &solid(ink.with_alpha(0.05)), FillRule::Winding, Transform::identity(), None);
    }
    let hand = |pm: &mut Pixmap, turn: f32, from: f32, to: f32, width: f32, color: Color| {
        let a = turn * std::f32::consts::TAU;
        let (sx, sy) = (a.sin(), -a.cos());
        let mut pb = PathBuilder::new();
        pb.move_to(c + from * sx, c + from * sy);
        pb.line_to(c + to * sx, c + to * sy);
        if let Some(path) = pb.finish() {
            pm.stroke_path(&path, &solid(color), &Stroke { width: width * k, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
        }
    };
    for i in 0..12 {
        let long = i % 3 == 0;
        hand(&mut pm, i as f32 / 12.0, face - if long { 9.0 } else { 6.0 } * k, face - 2.0 * k, 2.0, ink.with_alpha(0.5));
    }
    hand(&mut pm, hands.hour, 0.0, face * 0.5, 4.0, ink);
    hand(&mut pm, hands.minute, 0.0, face * 0.78, 3.0, ink.with_alpha(0.92));
    hand(&mut pm, hands.second, -face * 0.15, face * 0.84, 1.5, accent);
    let mut pb = PathBuilder::new();
    pb.push_circle(c, c, 3.5 * k);
    if let Some(path) = pb.finish() {
        pm.fill_path(&path, &solid(accent), FillRule::Winding, Transform::identity(), None);
    }
    Some(bitmap(pm))
}

/// A glass ball `px` square filled to `level` (0..=1) with liquid in
/// `colors`, its surface two waves moved on by `phase` (turns).
pub fn liquid(px: u32, k: f32, level: f32, phase: f32, colors: [Color; 2], rim: Color) -> Option<Bitmap> {
    let mut pm = Pixmap::new(px.max(1), px.max(1))?;
    let s = pm.width() as f32;
    let c = s / 2.0;
    let r = c - 2.0 * k;
    let mut pb = PathBuilder::new();
    pb.push_circle(c, c, r);
    let ball = pb.finish()?;
    pm.fill_path(&ball, &solid(Color::WHITE.with_alpha(0.05)), FillRule::Winding, Transform::identity(), None);
    let mut mask = Mask::new(pm.width(), pm.height())?;
    mask.fill_path(&ball, FillRule::Winding, true, Transform::identity());
    let top = s - level.clamp(0.04, 0.96) * s;
    let amp = 4.0 * k;
    let surface = |shift: f32, lift: f32| -> Option<Path> {
        let mut pb = PathBuilder::new();
        let steps = 48;
        for i in 0..=steps {
            let x = s * i as f32 / steps as f32;
            let y = top + lift + amp * ((x / s * 2.0 + shift) * std::f32::consts::TAU).sin();
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        pb.line_to(s, s);
        pb.line_to(0.0, s);
        pb.close();
        pb.finish()
    };
    if let Some(back) = surface(-phase * 0.7 + 0.35, -2.0 * k) {
        pm.fill_path(&back, &solid(colors[1].with_alpha(0.45)), FillRule::Winding, Transform::identity(), Some(&mask));
    }
    if let Some(front) = surface(phase, 0.0) {
        let paint = gradient((0.0, top), (0.0, s), &[(0.0, colors[0]), (1.0, colors[1])]);
        pm.fill_path(&front, &paint, FillRule::Winding, Transform::identity(), Some(&mask));
    }
    pm.stroke_path(&ball, &solid(rim), &Stroke { width: 2.0 * k, ..Default::default() }, Transform::identity(), None);
    Some(bitmap(pm))
}

/// Points of `values` (oldest first, right-aligned on `cap` slots) from
/// the middle line `mid` out by up to `reach` (`sign` −1 up, 1 down).
fn half_points(values: &[f32], cap: usize, hi: f32, w: f32, mid: f32, reach: f32, sign: f32) -> Vec<(f32, f32)> {
    let cap = cap.max(2);
    let n = values.len().min(cap);
    let step = w / (cap - 1) as f32;
    let x0 = w - n.saturating_sub(1) as f32 * step;
    values[values.len() - n..].iter().enumerate().map(|(i, v)| (x0 + i as f32 * step, mid + sign * reach * (v / hi.max(1e-6)).clamp(0.0, 1.0))).collect()
}

/// A smooth curve through `pts`: quadratic pieces through their midpoints.
fn smooth(pb: &mut PathBuilder, pts: &[(f32, f32)]) {
    pb.move_to(pts[0].0, pts[0].1);
    for pair in pts.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        pb.quad_to(x0, y0, (x0 + x1) / 2.0, (y0 + y1) / 2.0);
    }
    let (x, y) = pts[pts.len() - 1];
    pb.line_to(x, y);
}

/// A mirrored wave `w` × `h`: `down` above the middle line in `down_c`,
/// `up` below it in `up_c`, each a glowing curve over a fading area.
/// `shift` (0..=1 of a step) draws it that far right of its place: the
/// newest reading sliding in.
#[allow(clippy::too_many_arguments)] // a picture: its size, the two series and where it slides; each is used once
pub fn wave(w: u32, h: u32, k: f32, down: (&[f32], f32, [Color; 2]), up: (&[f32], f32, [Color; 2]), cap: usize, shift: f32) -> Option<Bitmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let (fw, fh) = (pm.width() as f32, pm.height() as f32);
    let mid = fh / 2.0;
    let reach = mid - 4.0 * k;
    for ((values, hi, colors), sign) in [(down, -1.0), (up, 1.0)] {
        let step = fw / (cap.max(2) - 1) as f32;
        let pts: Vec<(f32, f32)> = half_points(values, cap, hi, fw, mid, reach, sign).into_iter().map(|(x, y)| (x + shift * step, y)).collect();
        if pts.len() < 2 {
            continue;
        }
        let mut area = PathBuilder::new();
        smooth(&mut area, &pts);
        area.line_to(pts[pts.len() - 1].0, mid);
        area.line_to(pts[0].0, mid);
        area.close();
        if let Some(path) = area.finish() {
            let paint = gradient((0.0, mid + sign * reach), (0.0, mid), &[(0.0, colors[1].with_alpha(0.6)), (1.0, colors[1].with_alpha(0.0))]);
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
        }
        let mut line = PathBuilder::new();
        smooth(&mut line, &pts);
        if let Some(path) = line.finish() {
            glow(&mut pm, &path, colors[1], 2.0 * k, k, LineCap::Round);
            pm.stroke_path(&path, &solid(colors[0]), &Stroke { width: 2.0 * k, line_cap: LineCap::Round, ..Default::default() }, Transform::identity(), None);
        }
    }
    // The middle line, dotted.
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, mid);
    pb.line_to(fw, mid);
    if let Some(path) = pb.finish() {
        let mut stroke = Stroke { width: k, ..Default::default() };
        stroke.dash = tiny_skia::StrokeDash::new(vec![2.0 * k, 4.0 * k], 0.0);
        pm.stroke_path(&path, &solid(Color::WHITE.with_alpha(0.18)), &stroke, Transform::identity(), None);
    }
    Some(bitmap(pm))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(b: &Bitmap, x: u32, y: u32) -> u8 {
        b.rgba[((y * b.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn every_picture_is_made_at_its_size_and_draws_something() {
        let c = [Color::hex(0xC3B0FF), Color::hex(0x7255D8)];
        let pics = [
            rings(120, 1.0, &[(0.5, c[0], c[1]), (0.2, c[0], c[1])], 10.0, 4.0),
            gauge(150, 90, 1.0, 0.6, &[(0.0, c[0]), (1.0, c[1])], Color::WHITE.with_alpha(0.1)),
            clock(120, 1.0, Hands { hour: 0.1, minute: 0.5, second: 0.9 }, 0.4, c, Color::WHITE, c[1]),
            liquid(110, 1.0, 0.5, 0.2, c, Color::WHITE),
            wave(300, 100, 1.0, (&[1.0, 5.0, 2.0], 5.0, c), (&[0.5, 1.0], 2.0, c), 60, 0.5),
        ];
        for p in pics {
            let b = p.expect("a picture");
            assert!(b.rgba.chunks(4).any(|px| px[3] > 0), "something drawn");
        }
    }

    #[test]
    fn the_liquid_rises_with_its_level() {
        let c = [Color::WHITE, Color::WHITE];
        let low = liquid(100, 1.0, 0.2, 0.0, c, Color::TRANSPARENT).unwrap();
        let high = liquid(100, 1.0, 0.8, 0.0, c, Color::TRANSPARENT).unwrap();
        assert!(alpha_at(&high, 50, 40) > 200, "full above the middle");
        assert!(alpha_at(&low, 50, 40) < 40, "only the glass there");
    }
}
