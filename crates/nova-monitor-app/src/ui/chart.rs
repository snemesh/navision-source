// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window's pictures, rasterised here with tiny-skia: live area
//! charts (a soft gradient under each line), stacked areas, rings with a
//! gradient arc, a ring cut into parts. Each picture is made at the
//! window's own resolution and kept while its data stays the same
//! ([`Pixels`]): a hover redraw makes none.

use nova_paint::{Bitmap, Prim};
use nova_theme::Color;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use tiny_skia::{FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap, Point, SpreadMode, Stroke, Transform};

use nova_anim::RectF;

/// One line of a chart: its values (oldest first) put right-aligned on
/// `cap` slots, so a chart that has not filled yet grows in from the right.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub values: Vec<f32>,
    pub cap: usize,
    /// The values at the bottom and the top of the chart.
    pub lo: f32,
    pub hi: f32,
    /// The line's colours left to right (one gradient), and the area under it, if any.
    pub stroke: [Color; 2],
    pub fill: Option<Color>,
    /// Logical px.
    pub width: f32,
    /// Dashed: a second reading over the same chart (a temperature).
    pub dashed: bool,
}

impl Line {
    pub fn new(values: impl Iterator<Item = f32>, cap: usize, hi: f32, stroke: [Color; 2]) -> Self {
        Self { values: values.collect(), cap, lo: 0.0, hi, stroke, fill: Some(stroke[1]), width: 2.0, dashed: false }
    }
}

pub(crate) fn sk(c: Color) -> tiny_skia::Color {
    tiny_skia::Color::from_rgba(c.r.clamp(0.0, 1.0), c.g.clamp(0.0, 1.0), c.b.clamp(0.0, 1.0), c.a.clamp(0.0, 1.0)).unwrap_or(tiny_skia::Color::TRANSPARENT)
}

pub(crate) fn gradient(a: (f32, f32), b: (f32, f32), stops: &[(f32, Color)]) -> Paint<'static> {
    let mut paint = Paint { anti_alias: true, ..Default::default() };
    let list = stops.iter().map(|&(p, c)| GradientStop::new(p, sk(c))).collect();
    match LinearGradient::new(Point::from_xy(a.0, a.1), Point::from_xy(b.0, b.1), list, SpreadMode::Pad, Transform::identity()) {
        Some(shader) => paint.shader = shader,
        // tiny-skia makes no gradient of one stop, or along nothing: its first colour then.
        None => paint.set_color(sk(stops.first().map_or(Color::WHITE, |s| s.1))),
    }
    paint
}

pub(crate) fn bitmap(pm: Pixmap) -> Bitmap {
    let (w, h) = (pm.width(), pm.height());
    Bitmap::new(w, h, pm.take())
}

/// The points of `line` in a `w` × `h` pixmap, `pad` px kept clear at the top and bottom.
fn points(line: &Line, w: f32, h: f32, pad: f32) -> Vec<(f32, f32)> {
    let n = line.values.len().min(line.cap.max(2));
    let start = line.values.len() - n;
    let step = w / (line.cap.max(2) - 1) as f32;
    let span = (line.hi - line.lo).max(1e-6);
    let x0 = w - (n.saturating_sub(1)) as f32 * step;
    line.values[start..]
        .iter()
        .enumerate()
        .map(|(i, v)| (x0 + i as f32 * step, pad + (h - 2.0 * pad) * (1.0 - ((v - line.lo) / span).clamp(0.0, 1.0))))
        .collect()
}

/// Lines over areas, in `w` × `h` device pixels, `k` of them a logical px.
pub fn area(w: u32, h: u32, k: f32, lines: &[Line]) -> Option<Bitmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let (fw, fh) = (pm.width() as f32, pm.height() as f32);
    let pad = 2.0 * k;
    for line in lines {
        let pts = points(line, fw, fh, pad);
        if pts.len() < 2 {
            continue;
        }
        if let Some(fill) = line.fill {
            let mut pb = PathBuilder::new();
            pb.move_to(pts[0].0, fh);
            for &(x, y) in &pts {
                pb.line_to(x, y);
            }
            pb.line_to(pts[pts.len() - 1].0, fh);
            pb.close();
            if let Some(path) = pb.finish() {
                let paint = gradient((0.0, 0.0), (0.0, fh), &[(0.0, fill.with_alpha(0.42)), (1.0, fill.with_alpha(0.0))]);
                pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            }
        }
        let mut pb = PathBuilder::new();
        pb.move_to(pts[0].0, pts[0].1);
        for &(x, y) in &pts[1..] {
            pb.line_to(x, y);
        }
        if let Some(path) = pb.finish() {
            let paint = gradient((0.0, 0.0), (fw, 0.0), &[(0.0, line.stroke[0]), (1.0, line.stroke[1])]);
            let mut stroke = Stroke { width: line.width * k, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            if line.dashed {
                stroke.dash = tiny_skia::StrokeDash::new(vec![4.0 * k, 4.0 * k], 0.0);
            }
            pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
    Some(bitmap(pm))
}

/// Layers stacked one over the other (each program's share of the
/// processor), the first at the bottom; `hi` is the chart's top.
pub fn stack(w: u32, h: u32, k: f32, layers: &[(Vec<f32>, Color)], cap: usize, hi: f32) -> Option<Bitmap> {
    let mut pm = Pixmap::new(w.max(1), h.max(1))?;
    let (fw, fh) = (pm.width() as f32, pm.height() as f32);
    let n = layers.iter().map(|(v, _)| v.len()).max().unwrap_or(0).min(cap.max(2));
    if n < 2 {
        return Some(bitmap(pm));
    }
    let step = fw / (cap.max(2) - 1) as f32;
    let x0 = fw - (n - 1) as f32 * step;
    let y = |v: f32| fh * (1.0 - (v / hi.max(1e-6)).clamp(0.0, 1.0));
    let mut base = vec![0.0f32; n];
    for (values, color) in layers {
        let at = |i: usize| values.len().checked_sub(n - i).and_then(|j| values.get(j)).copied().unwrap_or(0.0);
        let top: Vec<f32> = (0..n).map(|i| base[i] + at(i)).collect();
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y(top[0]));
        for (i, t) in top.iter().enumerate().skip(1) {
            pb.line_to(x0 + i as f32 * step, y(*t));
        }
        for i in (0..n).rev() {
            pb.line_to(x0 + i as f32 * step, y(base[i]));
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let paint = gradient((0.0, 0.0), (0.0, fh), &[(0.0, color.with_alpha(0.85)), (1.0, color.with_alpha(0.45))]);
            pm.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            let mut edge = PathBuilder::new();
            edge.move_to(x0, y(top[0]));
            for (i, t) in top.iter().enumerate().skip(1) {
                edge.line_to(x0 + i as f32 * step, y(*t));
            }
            if let Some(edge) = edge.finish() {
                let mut paint = Paint { anti_alias: true, ..Default::default() };
                paint.set_color(sk(Color::WHITE.with_alpha(0.35)));
                pm.stroke_path(&edge, &paint, &Stroke { width: k, ..Default::default() }, Transform::identity(), None);
            }
        }
        base = top;
    }
    Some(bitmap(pm))
}

/// An arc of a circle around (`cx`, `cy`) from `a0` to `a1` turns (0 is
/// the top, clockwise).
pub(crate) fn arc(pb: &mut PathBuilder, cx: f32, cy: f32, r: f32, a0: f32, a1: f32) {
    let steps = (((a1 - a0).abs() * 180.0).ceil() as usize).max(2);
    for i in 0..=steps {
        let a = (a0 + (a1 - a0) * i as f32 / steps as f32) * std::f32::consts::TAU;
        let (x, y) = (cx + r * a.sin(), cy - r * a.cos());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
}

/// A ring `px` device pixels wide: a faint track, and `share` of it in a
/// gradient from `from` to `to`, its ends round; `width` logical px thick.
pub fn ring(px: u32, k: f32, share: f32, from: Color, to: Color, track: Color, width: f32) -> Option<Bitmap> {
    parts(px, k, &[(share, from, to)], track, width, false)
}

/// A ring cut into `parts` (share, colour from, colour to), one after the
/// other from the top; `gaps`: a little room between them.
pub fn parts(px: u32, k: f32, parts: &[(f32, Color, Color)], track: Color, width: f32, gaps: bool) -> Option<Bitmap> {
    let mut pm = Pixmap::new(px.max(1), px.max(1))?;
    let s = pm.width() as f32;
    let w = width * k;
    let (c, r) = (s / 2.0, s / 2.0 - w / 2.0 - k);
    let mut pb = PathBuilder::new();
    pb.push_circle(c, c, r);
    if let Some(path) = pb.finish() {
        let mut paint = Paint { anti_alias: true, ..Default::default() };
        paint.set_color(sk(track));
        pm.stroke_path(&path, &paint, &Stroke { width: w, ..Default::default() }, Transform::identity(), None);
    }
    let gap = if gaps && parts.len() > 1 { 0.012 } else { 0.0 };
    let mut at = 0.0;
    for &(share, from, to) in parts {
        let share = share.clamp(0.0, 1.0 - at);
        if share <= 0.002 {
            continue;
        }
        let mut pb = PathBuilder::new();
        arc(&mut pb, c, c, r, at + gap / 2.0, at + (share - gap / 2.0).max(gap / 2.0 + 0.001));
        if let Some(path) = pb.finish() {
            let paint = gradient((0.0, 0.0), (s, s), &[(0.0, from), (1.0, to)]);
            let cap = if gaps { LineCap::Butt } else { LineCap::Round };
            pm.stroke_path(&path, &paint, &Stroke { width: w, line_cap: cap, ..Default::default() }, Transform::identity(), None);
        }
        at += share;
    }
    Some(bitmap(pm))
}

/// Pictures kept from frame to frame by what they show, and dropped once
/// a frame does not draw them: as many as the window shows, no more.
#[derive(Default)]
pub struct Pixels {
    kept: HashMap<String, (u64, Bitmap)>,
    used: Vec<String>,
}

/// A digest of anything hashable plus floats, for [`Pixels::draw`].
pub fn digest(parts: impl Hash, floats: impl Iterator<Item = f32>) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    for f in floats {
        f.to_bits().hash(&mut h);
    }
    h.finish()
}

impl Pixels {
    /// The picture `tag` showing what `digest` sums up, made by `make` if
    /// it changed; drawn over `rect`.
    pub fn draw(&mut self, out: &mut Vec<Prim>, tag: &str, digest: u64, rect: RectF, make: impl FnOnce() -> Option<Bitmap>) {
        self.used.push(tag.to_string());
        let fresh = self.kept.get(tag).is_some_and(|(d, _)| *d == digest);
        if !fresh {
            match make() {
                Some(b) => {
                    self.kept.insert(tag.to_string(), (digest, b));
                }
                None => return,
            }
        }
        if let Some((_, b)) = self.kept.get(tag) {
            out.push(Prim::Bitmap { rect, bitmap: b.clone(), src: None });
        }
    }

    /// The frame is laid out: pictures it did not draw go.
    pub fn frame_done(&mut self) {
        let used = std::mem::take(&mut self.used);
        self.kept.retain(|k, _| used.contains(k));
    }
}

/// Device pixels for `logical` px at `scale`.
pub fn px(logical: f32, scale: f64) -> u32 {
    (logical as f64 * scale).round().max(1.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(b: &Bitmap, x: u32, y: u32) -> u8 {
        b.rgba[((y * b.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn a_chart_grows_in_from_the_right() {
        let line = Line::new([0.5, 0.5].into_iter(), 10, 1.0, [Color::hex(0xC3B0FF), Color::hex(0x7255D8)]);
        let b = area(100, 50, 1.0, &[line]).expect("a chart");
        assert!(alpha(&b, 95, 25) > 150, "the line, at its right end");
        assert!(alpha(&b, 95, 45) > 0, "the area under it");
        assert_eq!(alpha(&b, 20, 25), 0, "nothing yet on the left");
    }

    #[test]
    fn a_ring_fills_its_share_from_the_top() {
        let c = Color::hex(0x8FE6C0);
        let b = ring(100, 1.0, 0.25, c, c, Color::WHITE.with_alpha(0.1), 10.0).expect("a ring");
        let right = ((50 * 100 + 94) * 4) as usize;
        let left = ((50 * 100 + 5) * 4) as usize;
        assert!(b.rgba[right + 1] > 150, "a quarter turn reaches 3 o'clock");
        assert!(b.rgba[left + 1] < 60, "the track alone at 9 o'clock");
    }

    #[test]
    fn stacked_layers_sit_on_each_other() {
        let red = Color::hex(0xFF0000);
        let blue = Color::hex(0x0000FF);
        let b = stack(60, 60, 1.0, &[(vec![0.5, 0.5], red), (vec![0.5, 0.5], blue)], 2, 1.0).expect("a stack");
        let at = |y: u32| ((y * 60 + 30) * 4) as usize;
        assert!(b.rgba[at(50)] > b.rgba[at(50) + 2], "red at the bottom");
        assert!(b.rgba[at(10) + 2] > b.rgba[at(10)], "blue on top");
    }

    #[test]
    fn pictures_not_drawn_go() {
        let mut p = Pixels::default();
        let mut out = Vec::new();
        let r = RectF::new(0.0, 0.0, 4.0, 4.0);
        p.draw(&mut out, "a", 1, r, || Some(Bitmap::new(1, 1, vec![0; 4])));
        p.frame_done();
        let mut made = false;
        p.draw(&mut out, "a", 1, r, || {
            made = true;
            None
        });
        assert!(!made, "the same data: the same picture");
        p.frame_done();
        p.frame_done();
        assert!(p.kept.is_empty());
    }
}
