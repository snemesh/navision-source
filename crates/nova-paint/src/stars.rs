// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper's star dust as data: where the stars of a screen are, how
//! big, and how bright a twinkling one is at a moment. Both renderers draw
//! it from here (nova-render for NovaOS, nova-render-wgpu for Remote
//! Navision), so the dust is the same star for star.

use nova_anim::RectF;

/// One star of the dust (logical coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    /// Its cell of the grid: names it from frame to frame.
    pub cell: (i32, i32),
    /// Its centre.
    pub c: (f32, f32),
    /// Its radius.
    pub r: f32,
    pub speed: f32,
    pub phase: f32,
    /// About one in five twinkles; the rest stand still in the wallpaper.
    pub twinkles: bool,
}

/// Sparse stars on a 24 px grid of a screen of `size`; about one in five twinkles.
pub fn field(size: (f32, f32)) -> Vec<Star> {
    const CELL: f32 = 24.0;
    #[allow(clippy::excessive_precision)] // the well-known shader hash, written as everyone writes it
    let hash = |x: f32, y: f32| ((x * 12.9898 + y * 78.233).sin() * 43758.5453).rem_euclid(1.0);
    let (nx, ny) = ((size.0 / CELL).ceil() as i32, (size.1 / CELL).ceil() as i32);
    let mut out = Vec::new();
    for cy in 0..ny {
        for cx in 0..nx {
            let (x, y) = (cx as f32, cy as f32);
            let h = hash(x, y);
            if h <= 0.86 {
                continue;
            }
            out.push(Star {
                cell: (cx, cy),
                c: ((x + hash(x + 1.7, y + 1.7)) * CELL, (y + hash(x + 3.1, y + 3.1)) * CELL),
                r: 0.6 + 0.9 * hash(x + 5.3, y + 5.3),
                speed: 0.8 + 1.6 * hash(x + 7.9, y + 7.9),
                phase: h * 40.0,
                twinkles: hash(x + 9.1, y + 9.1) < 0.2,
            });
        }
    }
    out
}

/// The brightest a star gets: brighter on a dark wallpaper.
pub fn peak(dark: bool) -> f32 {
    if dark {
        0.75
    } else {
        0.55
    }
}

/// How bright the still stars are.
pub fn still_alpha(dark: bool) -> f32 {
    peak(dark) * 0.6
}

impl Star {
    /// How bright a twinkling star is at ambient `time`: quantized, so it
    /// changes only when it visibly changes.
    pub fn twinkle(&self, time: f32, dark: bool) -> f32 {
        let tw = 0.5 + 0.5 * (time * self.speed + self.phase).sin();
        (tw * peak(dark) * 24.0).round() / 24.0
    }

    /// Every pixel the star may touch (logical): its disc and a soft rim.
    pub fn rect(&self) -> RectF {
        let half = self.r + 1.5;
        RectF::new(self.c.0 - half, self.c.1 - half, 2.0 * half, 2.0 * half)
    }

    /// Where a still star is baked into the wallpaper at `scale`: x, y, w, h
    /// in physical px.
    pub fn still_px(&self, scale: f32) -> [i32; 4] {
        let half = self.r + 1.5;
        let at = |v: f32| ((v - half) * scale).round() as i32;
        let side = (2.0 * half * scale).round() as i32;
        [at(self.c.0), at(self.c.1), side, side]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_sparse_and_the_same_each_time() {
        let a = field((1280.0, 800.0));
        assert_eq!(a, field((1280.0, 800.0)));
        let cells = (1280 / 24 + 1) * (800usize / 24 + 1);
        assert!(a.len() > cells / 20 && a.len() < cells / 4, "{} stars of {cells} cells", a.len());
        let twinkling = a.iter().filter(|s| s.twinkles).count();
        assert!(twinkling > 0 && twinkling < a.len() / 2, "{twinkling} of {}", a.len());
    }

    #[test]
    fn a_twinkle_stays_under_the_peak_in_steps() {
        let star = field((1280.0, 800.0))[0];
        for i in 0..200 {
            let a = star.twinkle(i as f32 * 0.066, true);
            assert!((0.0..=peak(true)).contains(&a));
            assert_eq!((a * 24.0).fract(), 0.0);
        }
    }

    #[test]
    fn a_still_star_covers_its_disc() {
        let star = Star { cell: (0, 0), c: (10.0, 20.0), r: 1.0, speed: 1.0, phase: 0.0, twinkles: false };
        assert_eq!(star.still_px(1.0), [8, 18, 5, 5]);
        assert_eq!(star.still_px(2.0), [15, 35, 10, 10]);
    }
}
