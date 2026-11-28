// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pictures the window makes itself, at the screen's pixels: the
//! usage ring of the volume card (`.ringm`: a track and an accent arc with
//! round ends, dashed when nothing is mounted), the hatching of free
//! space (`--hatch` stripes at 135° in a rounded shape) and the start of a
//! used fill too short for its rounded end (`overflow: hidden` cutting it). Made once per
//! size and look and kept in a small cache, so a still window makes none.

use nova_paint::Bitmap;
use nova_theme::Color;
use std::collections::HashMap;
use std::f32::consts::TAU;

/// More looks than one window shows at once; past it the cache starts over.
const KEEP: usize = 48;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    Ring { px: u32, stroke: u32, frac: Option<u32>, colors: [[u8; 4]; 3] },
    Hatch { w: u32, h: u32, radius: u32, period: u32, stripe: u32, color: [u8; 4] },
    Start { w: u32, h: u32, radius: u32, colors: [[u8; 4]; 2] },
    /// A speed test's chart (`super::plot`), by a digest of what it shows.
    Chart { w: u32, h: u32, digest: u64 },
}

#[derive(Default)]
pub struct Pixels {
    cache: HashMap<Key, Bitmap>,
}

fn rgba(c: Color) -> [f32; 4] {
    [c.r, c.g, c.b, c.a]
}

/// `src` over `dst`, both straight alpha; the result straight.
fn over(src: [f32; 4], dst: [f32; 4]) -> [f32; 4] {
    let a = src[3] + dst[3] * (1.0 - src[3]);
    if a <= 0.0 {
        return [0.0; 4];
    }
    let ch = |i: usize| (src[i] * src[3] + dst[i] * dst[3] * (1.0 - src[3])) / a;
    [ch(0), ch(1), ch(2), a]
}

fn push(out: &mut Vec<u8>, c: [f32; 4]) {
    let a = c[3].clamp(0.0, 1.0);
    for ch in &c[..3] {
        out.push((ch.clamp(0.0, 1.0) * a * 255.0).round() as u8);
    }
    out.push((a * 255.0).round() as u8);
}

impl Pixels {
    fn get(&mut self, key: Key, make: impl FnOnce() -> Bitmap) -> Bitmap {
        if let Some(b) = self.cache.get(&key) {
            return b.clone();
        }
        if self.cache.len() >= KEEP {
            self.cache.clear();
        }
        let b = make();
        self.cache.insert(key, b.clone());
        b
    }

    /// A ring `size` logical px across with a `stroke` wide band: `track`
    /// all round, and from the top clockwise `frac` of it in the accent
    /// (light end bottom left, deep end top right). `None`: the track
    /// dashed, nothing filled.
    pub fn ring(&mut self, size: f32, stroke: f32, frac: Option<f32>, track: Color, acc: [Color; 2], scale: f64) -> Bitmap {
        let px = ((size as f64 * scale).round() as u32).max(1);
        let k = px as f32 / size;
        let key = Key::Ring {
            px,
            stroke: (stroke * k).round() as u32,
            frac: frac.map(|f| (f.clamp(0.0, 1.0) * 1000.0).round() as u32),
            colors: [track.to_rgba8(), acc[0].to_rgba8(), acc[1].to_rgba8()],
        };
        self.get(key, || ring(px, stroke * k, frac, track, acc, k))
    }

    /// The left `w` logical px of a bar `h` high with rounded ends
    /// `radius`, filled with the gradient `fill`.
    pub fn start(&mut self, w: f32, h: f32, radius: f32, fill: [Color; 2], scale: f64) -> Bitmap {
        let s = scale as f32;
        let (pw, ph) = (((w * s).round() as u32).max(1), ((h * s).round() as u32).max(1));
        let key = Key::Start { w: pw, h: ph, radius: (radius * s).round() as u32, colors: [fill[0].to_rgba8(), fill[1].to_rgba8()] };
        self.get(key, || start(pw, ph, radius * s, fill))
    }

    /// `plot` over `w` × `h` logical px.
    pub fn chart(&mut self, w: f32, h: f32, plot: &super::plot::Plot, scale: f64) -> Bitmap {
        let s = scale as f32;
        let (pw, ph) = (((w * s).round() as u32).max(1), ((h * s).round() as u32).max(1));
        self.get(Key::Chart { w: pw, h: ph, digest: plot.digest() }, || super::plot::render(pw, ph, s, plot))
    }

    /// Hatching over a `w` × `h` logical px shape with corners `radius`:
    /// stripes `stripe` wide every `period` px.
    #[allow(clippy::too_many_arguments)] // a pattern: the shape's size and corners, the stripes' period, width and colour, the scale
    pub fn hatch(&mut self, w: f32, h: f32, radius: f32, period: f32, stripe: f32, color: Color, scale: f64) -> Bitmap {
        let s = scale as f32;
        let (pw, ph) = (((w * s).round() as u32).max(1), ((h * s).round() as u32).max(1));
        let key = Key::Hatch { w: pw, h: ph, radius: (radius * s).round() as u32, period: (period * s).round() as u32, stripe: (stripe * s).round() as u32, color: color.to_rgba8() };
        self.get(key, || hatch(pw, ph, radius * s, period * s, stripe * s, color))
    }
}

fn ring(px: u32, stroke: f32, frac: Option<f32>, track: Color, acc: [Color; 2], k: f32) -> Bitmap {
    let n = px as f32;
    let c = n / 2.0;
    let r = (n - stroke) / 2.0;
    let half = stroke / 2.0;
    let end = frac.map(|f| f.clamp(0.004, 1.0) * TAU);
    // The arc's ends, from the top clockwise (y grows down).
    let at = |a: f32| (c + r * a.sin(), c - r * a.cos());
    let mut out = Vec::with_capacity((px * px * 4) as usize);
    for y in 0..px {
        for x in 0..px {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let (dx, dy) = (fx - c, fy - c);
            let d = (dx * dx + dy * dy).sqrt();
            let band = (half - (d - r).abs() + 0.5).clamp(0.0, 1.0);
            let angle = dx.atan2(-dy).rem_euclid(TAU);
            let mut base = rgba(track);
            base[3] *= band;
            if end.is_none() {
                // `stroke-dasharray: 4 6` along the circle.
                let s = angle * r / k;
                let on = (s % 10.0) < 4.0;
                base[3] *= if on { 1.0 } else { 0.0 };
            }
            let mut col = base;
            if let Some(end) = end {
                let dist = if angle <= end {
                    (d - r).abs()
                } else {
                    let ((ax, ay), (bx, by)) = (at(0.0), at(end));
                    ((fx - ax).hypot(fy - ay)).min((fx - bx).hypot(fy - by))
                };
                let cover = (half - dist + 0.5).clamp(0.0, 1.0);
                if cover > 0.0 {
                    let t = ((fx / n) + (1.0 - fy / n)) / 2.0;
                    let mut fill = rgba(acc[0].mix(acc[1], t.clamp(0.0, 1.0)));
                    fill[3] *= cover;
                    col = over(fill, base);
                }
            }
            push(&mut out, col);
        }
    }
    Bitmap::new(px, px, out)
}

/// How much of the pixel at (`x`, `y`) lies in a `w` × `h` rect with corners `r`.
fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> f32 {
    let (qx, qy) = ((x - w / 2.0).abs() - (w / 2.0 - r), (y - h / 2.0).abs() - (h / 2.0 - r));
    let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
    (0.5 - outside).clamp(0.0, 1.0)
}

/// The first `pw` pixels of a bar with rounded ends `radius` high `ph`,
/// filled top to bottom from `top` to `deep`.
fn start(pw: u32, ph: u32, radius: f32, [top, deep]: [Color; 2]) -> Bitmap {
    let h = ph as f32;
    // Wide enough that only its left end shows.
    let wide = pw as f32 + 4.0 * radius + 4.0;
    let mut out = Vec::with_capacity((pw * ph * 4) as usize);
    for y in 0..ph {
        let mut c = rgba(top.mix(deep, (y as f32 + 0.5) / h));
        let a = c[3];
        for x in 0..pw {
            c[3] = a * rounded(x as f32 + 0.5, y as f32 + 0.5, wide, h, radius);
            push(&mut out, c);
        }
    }
    Bitmap::new(pw, ph, out)
}

fn hatch(pw: u32, ph: u32, radius: f32, period: f32, stripe: f32, color: Color) -> Bitmap {
    let (w, h) = (pw as f32, ph as f32);
    let gap = (period - stripe).max(0.0);
    let mut out = Vec::with_capacity((pw * ph * 4) as usize);
    for y in 0..ph {
        for x in 0..pw {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            // Along 135°: towards the bottom right.
            let u = ((fx + fy) / std::f32::consts::SQRT_2).rem_euclid(period.max(1.0));
            // Distance into the stripe [gap, period), softened by a pixel.
            let inside = (u - gap).min(period - u).min(stripe / 2.0 + 0.5);
            let cover = (inside + 0.5).clamp(0.0, 1.0) * rounded(fx, fy, w, h, radius);
            let mut c = rgba(color);
            c[3] *= cover;
            push(&mut out, c);
        }
    }
    Bitmap::new(pw, ph, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha(b: &Bitmap, x: u32, y: u32) -> u8 {
        b.rgba[((y * b.width + x) * 4 + 3) as usize]
    }

    #[test]
    fn a_ring_fills_from_the_top_clockwise() {
        let mut p = Pixels::default();
        let acc = [Color::hex(0x7F97F8), Color::hex(0x4B5DDF)];
        let b = p.ring(104.0, 9.0, Some(0.25), Color::WHITE.with_alpha(0.1), acc, 1.0);
        assert_eq!((b.width, b.height), (104, 104));
        let px = |x: u32, y: u32| &b.rgba[((y * 104 + x) * 4) as usize..((y * 104 + x) * 4 + 4) as usize];
        // Right of the top: filled; left of it: only the faint track.
        assert!(px(70, 6)[3] > 200, "the arc");
        assert!(px(34, 6)[3] < 40, "the track");
        assert_eq!(alpha(&b, 52, 52), 0, "hollow");
        let again = p.ring(104.0, 9.0, Some(0.25), Color::WHITE.with_alpha(0.1), acc, 1.0);
        assert_eq!(again, b, "the same bitmap from the cache");
    }

    #[test]
    fn hatching_has_stripes_inside_its_corners() {
        let mut p = Pixels::default();
        let b = p.hatch(100.0, 40.0, 15.0, 8.0, 2.0, Color::WHITE, 2.0);
        assert_eq!((b.width, b.height), (200, 80));
        assert_eq!(alpha(&b, 0, 0), 0, "the corner is cut");
        let row: Vec<u8> = (0..40).map(|x| alpha(&b, 60 + x, 40)).collect();
        assert!(row.iter().any(|a| *a > 200) && row.contains(&0), "stripes and gaps");
    }
}
