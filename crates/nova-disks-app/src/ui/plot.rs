// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A small chart in pixels: anti-aliased lines with a soft area under them
//! and dots, on a transparent ground, from points in 0…1 (x to the right,
//! y up). Axes and labels are prims drawn around it; this only rasterises.

use nova_paint::Bitmap;
use nova_theme::Color;
use std::hash::{Hash, Hasher};

/// A polyline through points sorted by x.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub points: Vec<(f32, f32)>,
    pub color: Color,
    /// Shade the area under it in its colour, fading downwards.
    pub fill: bool,
    /// Stroke width, logical px.
    pub width: f32,
}

/// Round dots.
#[derive(Debug, Clone, PartialEq)]
pub struct Dots {
    pub points: Vec<(f32, f32)>,
    pub color: Color,
    /// Radius, logical px.
    pub r: f32,
}

/// What to draw: dots under lines, areas under both.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plot {
    pub lines: Vec<Line>,
    pub dots: Vec<Dots>,
}

impl Plot {
    /// A digest of everything drawn, for the pixel cache.
    pub fn digest(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let pts = |h: &mut std::collections::hash_map::DefaultHasher, p: &[(f32, f32)]| {
            p.len().hash(h);
            for (x, y) in p {
                x.to_bits().hash(h);
                y.to_bits().hash(h);
            }
        };
        for l in &self.lines {
            pts(&mut h, &l.points);
            l.color.to_rgba8().hash(&mut h);
            (l.fill, l.width.to_bits()).hash(&mut h);
        }
        for d in &self.dots {
            pts(&mut h, &d.points);
            d.color.to_rgba8().hash(&mut h);
            d.r.to_bits().hash(&mut h);
        }
        h.finish()
    }
}

/// `src` over `dst`, straight alpha.
fn over(src: [f32; 4], dst: [f32; 4]) -> [f32; 4] {
    let a = src[3] + dst[3] * (1.0 - src[3]);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let ch = |i: usize| (src[i] * src[3] + dst[i] * dst[3] * (1.0 - src[3])) / a;
    [ch(0), ch(1), ch(2), a]
}

/// Distance from `p` to the segment `a`–`b`.
fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

struct Canvas {
    w: u32,
    h: u32,
    px: Vec<[f32; 4]>,
    /// Logical to device pixels.
    k: f32,
    /// Kept clear at the edges so strokes are not cut.
    pad: f32,
}

impl Canvas {
    fn at(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.pad + x * (self.w as f32 - 2.0 * self.pad), self.pad + (1.0 - y) * (self.h as f32 - 2.0 * self.pad))
    }

    fn paint(&mut self, x: u32, y: u32, color: Color, cover: f32) {
        if cover <= 0.0 {
            return;
        }
        let i = (y * self.w + x) as usize;
        self.px[i] = over([color.r, color.g, color.b, color.a * cover.min(1.0)], self.px[i]);
    }

    /// The device pixel rows `[y0, y1)` and columns `[x0, x1)` around a box.
    fn span(&self, x0: f32, x1: f32, y0: f32, y1: f32) -> (u32, u32, u32, u32) {
        let cx = |v: f32| v.clamp(0.0, self.w as f32) as u32;
        let cy = |v: f32| v.clamp(0.0, self.h as f32) as u32;
        (cx(x0.floor()), cx(x1.ceil()), cy(y0.floor()), cy(y1.ceil()))
    }

    fn area(&mut self, line: &Line) {
        let pts: Vec<(f32, f32)> = line.points.iter().map(|&p| self.at(p)).collect();
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else { return };
        let bottom = self.h as f32 - self.pad;
        let (x0, x1, _, _) = self.span(first.0, last.0, 0.0, 0.0);
        let mut seg = 0;
        for x in x0..x1 {
            let fx = x as f32 + 0.5;
            while seg + 1 < pts.len() - 1 && pts[seg + 1].0 < fx {
                seg += 1;
            }
            let (a, b) = (pts[seg], pts[(seg + 1).min(pts.len() - 1)]);
            let t = if b.0 > a.0 { ((fx - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 0.0 };
            let top = a.1 + (b.1 - a.1) * t;
            for y in (top.floor().max(0.0) as u32)..(bottom.ceil() as u32).min(self.h) {
                let fy = y as f32 + 0.5;
                let inside = (fy - top + 0.5).clamp(0.0, 1.0);
                let depth = ((fy - top) / (bottom - top).max(1.0)).clamp(0.0, 1.0);
                self.paint(x, y, line.color, inside * (0.26 - 0.23 * depth));
            }
        }
    }

    fn stroke(&mut self, line: &Line) {
        let pts: Vec<(f32, f32)> = line.points.iter().map(|&p| self.at(p)).collect();
        let half = line.width * self.k / 2.0;
        let mut cover = vec![0.0f32; self.px.len()];
        let reach = half + 1.0;
        let one = pts.len() == 1;
        for (i, &a) in pts.iter().enumerate() {
            let b = if one { a } else if i + 1 < pts.len() { pts[i + 1] } else { break };
            let (x0, x1, y0, y1) = self.span(a.0.min(b.0) - reach, a.0.max(b.0) + reach, a.1.min(b.1) - reach, a.1.max(b.1) + reach);
            for y in y0..y1 {
                for x in x0..x1 {
                    let d = seg_dist((x as f32 + 0.5, y as f32 + 0.5), a, b);
                    let c = (half - d + 0.5).clamp(0.0, 1.0);
                    let i = (y * self.w + x) as usize;
                    cover[i] = cover[i].max(c);
                }
            }
        }
        for y in 0..self.h {
            for x in 0..self.w {
                let c = cover[(y * self.w + x) as usize];
                self.paint(x, y, line.color, c);
            }
        }
    }

    fn dots(&mut self, dots: &Dots) {
        let r = dots.r * self.k;
        for &p in &dots.points {
            let c = self.at(p);
            let (x0, x1, y0, y1) = self.span(c.0 - r - 1.0, c.0 + r + 1.0, c.1 - r - 1.0, c.1 + r + 1.0);
            for y in y0..y1 {
                for x in x0..x1 {
                    let d = (x as f32 + 0.5 - c.0).hypot(y as f32 + 0.5 - c.1);
                    self.paint(x, y, dots.color, (r - d + 0.5).clamp(0.0, 1.0));
                }
            }
        }
    }
}

/// `plot` drawn into `w` × `h` device pixels, `k` device pixels a logical one.
pub fn render(w: u32, h: u32, k: f32, plot: &Plot) -> Bitmap {
    let pad = plot.lines.iter().map(|l| l.width).chain(plot.dots.iter().map(|d| d.r * 2.0)).fold(1.0, f32::max) * k / 2.0 + 1.0;
    let mut c = Canvas { w: w.max(1), h: h.max(1), px: vec![[0.0; 4]; (w.max(1) * h.max(1)) as usize], k, pad };
    for l in plot.lines.iter().filter(|l| l.fill) {
        c.area(l);
    }
    for d in &plot.dots {
        c.dots(d);
    }
    for l in &plot.lines {
        c.stroke(l);
    }
    let mut out = Vec::with_capacity(c.px.len() * 4);
    for p in &c.px {
        let a = p[3].clamp(0.0, 1.0);
        for ch in &p[..3] {
            out.push((ch.clamp(0.0, 1.0) * a * 255.0).round() as u8);
        }
        out.push((a * 255.0).round() as u8);
    }
    Bitmap::new(c.w, c.h, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(b: &Bitmap, x: u32, y: u32) -> u8 {
        b.rgba[((y * b.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn a_line_with_its_area_and_dots() {
        let line = Line { points: vec![(0.0, 0.5), (1.0, 0.5)], color: Color::hex(0x4B5DDF), fill: true, width: 2.0 };
        let dots = Dots { points: vec![(0.5, 0.9)], color: Color::hex(0xFF0000), r: 3.0 };
        let plot = Plot { lines: vec![line], dots: vec![dots] };
        let b = render(200, 100, 1.0, &plot);
        assert_eq!((b.width, b.height), (200, 100));
        assert!(alpha(&b, 100, 50) > 200, "on the line");
        assert!(alpha(&b, 100, 75) > 0 && alpha(&b, 100, 75) < 80, "the soft area under it");
        assert_eq!(alpha(&b, 100, 20), 0, "nothing above it");
        let (x, y) = (100, 13);
        let i = ((y * 200 + x) * 4) as usize;
        assert!(b.rgba[i] > 200 && b.rgba[i + 2] < 60, "the red dot: {:?}", &b.rgba[i..i + 4]);
    }

    #[test]
    fn digests_change_with_the_data() {
        let mut p = Plot { lines: vec![Line { points: vec![(0.0, 0.1)], color: Color::WHITE, fill: false, width: 2.0 }], dots: vec![] };
        let a = p.digest();
        assert_eq!(a, p.clone().digest());
        p.lines[0].points[0].1 = 0.2;
        assert_ne!(a, p.digest());
        // One point draws a round dot of the stroke.
        let b = render(20, 20, 1.0, &p);
        assert!(b.rgba.chunks(4).any(|c| c[3] > 0));
    }
}
