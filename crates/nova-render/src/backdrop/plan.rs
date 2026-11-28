// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a backdrop is made: the area drawn again around the glass, how far
//! it is shrunk and how wide the blur is on the shrunk texture.

use crate::snap_rect;
use nova_anim::RectF;
use smithay::utils::{Buffer, Physical, Point, Rectangle};


/// Taps on each side of the blur shader's loop; the blur is made on a
/// texture small enough that three standard deviations fit in them.
const TAPS: i32 = 12;
/// The standard deviation, in texels of the shrunk texture, the shrinking stops at.
const SIGMA_LOW: f32 = 4.0;
/// The most a backdrop is shrunk.
const MAX_SHRINK: i32 = 32;
/// The most what is under glass is shrunk as it is drawn again: one texel
/// then stands for this many pixels a side, sampled between them. Shrinking
/// it further by halves keeps fine text from flickering through a blur.
const MAX_PRE_SHRINK: i32 = 4;


/// How a backdrop is made: the area drawn again around the glass, and
/// how much it is shrunk before the blur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Plan {
    /// The glass, physical px.
    pub(super) glass: Rectangle<i32, Physical>,
    /// What is drawn again: the glass and room for the blur around it, a
    /// whole number of `shrink` texels each way.
    pub(super) area: Rectangle<i32, Physical>,
    /// Physical px per texel of the blurred texture (a power of two).
    pub(super) shrink: i32,
    /// The blur's standard deviation and reach in texels of that texture.
    pub(super) sigma: f32,
    pub(super) reach: f32,
}

impl Plan {
    pub(super) fn new(rect: RectF, blur: f32, scale: f64) -> Self {
        let glass = snap_rect(rect, scale);
        let sigma_px = (blur * scale as f32).max(0.5);
        let mut shrink = 1;
        while sigma_px / shrink as f32 > SIGMA_LOW && shrink < MAX_SHRINK {
            shrink *= 2;
        }
        let sigma = sigma_px / shrink as f32;
        let reach = (3.0 * sigma).ceil().min(TAPS as f32);
        // Room for the taps, then the far sides up to whole texels.
        let room = (reach as i32 + 1) * shrink;
        let up = |v: i32| (v + shrink - 1) / shrink * shrink;
        let loc = Point::from((glass.loc.x - room, glass.loc.y - room));
        let area = Rectangle::new(loc, (up(glass.size.w + 2 * room), up(glass.size.h + 2 * room)).into());
        Self { glass, area, shrink, sigma, reach }
    }

    /// The blurred texture's size.
    pub(super) fn low(&self) -> (i32, i32) {
        (self.area.size.w / self.shrink, self.area.size.h / self.shrink)
    }

    /// Physical px per texel what is under the glass is drawn at: half the
    /// shrink, at most [`MAX_PRE_SHRINK`]; the halves do the rest.
    pub(super) fn pre(&self) -> i32 {
        (self.shrink / 2).clamp(1, MAX_PRE_SHRINK)
    }

    /// Where an element of `geometry` is drawn into the area drawn again
    /// at [`Plan::pre`], in its texels.
    pub(super) fn place(&self, geometry: Rectangle<i32, Physical>) -> Rectangle<i32, Physical> {
        let k = self.pre() as f64;
        let at = |v: i32, o: i32| ((v - o) as f64 / k).round() as i32;
        let (x0, y0) = (at(geometry.loc.x, self.area.loc.x), at(geometry.loc.y, self.area.loc.y));
        let (x1, y1) = (at(geometry.loc.x + geometry.size.w, self.area.loc.x), at(geometry.loc.y + geometry.size.h, self.area.loc.y));
        Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
    }

    /// The glass inside the blurred texture, in its texels.
    pub(super) fn src(&self) -> Rectangle<f64, Buffer> {
        self.src_of(self.glass)
    }

    /// Glass at `glass` (physical px) inside the blurred texture, in its texels.
    pub(super) fn src_of(&self, glass: Rectangle<i32, Physical>) -> Rectangle<f64, Buffer> {
        let k = self.shrink as f64;
        let at = |v: i32, o: i32| (v - o) as f64 / k;
        Rectangle::new((at(glass.loc.x, self.area.loc.x), at(glass.loc.y, self.area.loc.y)).into(), (glass.size.w as f64 / k, glass.size.h as f64 / k).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blur_is_made_small_with_room_around_the_glass() {
        for scale in [1.0, 1.25, 2.0] {
            for blur in [2.0f32, 12.0, 24.0, 60.0] {
                let p = Plan::new(RectF::new(130.3, 47.0, 300.0, 371.5), blur, scale);
                let k = p.shrink;
                assert!(k.count_ones() == 1 && k <= MAX_SHRINK, "a power of two: {k}");
                assert!(p.sigma <= SIGMA_LOW || k == MAX_SHRINK, "{} texels at {scale} for {blur}", p.sigma);
                assert!(p.reach >= (3.0 * p.sigma).min(TAPS as f32) && p.reach <= TAPS as f32);
                assert_eq!((p.area.size.w % k, p.area.size.h % k), (0, 0), "whole texels");
                let room = p.area.size.w.min(p.area.size.h);
                assert!(room > p.glass.size.w.min(p.glass.size.h));
                // The taps of the glass's edge texels stay in the area.
                let src = p.src();
                assert!(src.loc.x >= p.reach as f64 && src.loc.y >= p.reach as f64, "{src:?}");
                let (lw, lh) = p.low();
                assert!(src.loc.x + src.size.w + p.reach as f64 <= lw as f64 && src.loc.y + src.size.h + p.reach as f64 <= lh as f64);
            }
        }
    }

    #[test]
    fn a_wide_blur_draws_what_is_under_it_small() {
        let p = Plan::new(RectF::new(100.0, 50.0, 300.0, 400.0), 36.0, 2.0);
        assert_eq!((p.shrink, p.pre()), (32, 4), "the halves take it from 4 to 32");
        assert_eq!(Plan::new(RectF::new(0.0, 0.0, 40.0, 40.0), 2.5, 1.0).pre(), 1, "a lens's light blur is drawn whole");
        assert_eq!((p.area.size.w % p.pre(), p.area.size.h % p.pre()), (0, 0));
        // An element over the glass lands on its place, a quarter as big.
        let g = Rectangle::new((p.area.loc.x + 40, p.area.loc.y + 8).into(), (400, 200).into());
        assert_eq!(p.place(g), Rectangle::new((10, 2).into(), (100, 50).into()));
    }

    #[test]
    fn glass_within_a_whole_backdrop_finds_its_part_where_it_is() {
        // One blur of a whole 4K screen at 1.5, and a window's glass on it.
        let whole = Plan::new(RectF::new(0.0, 0.0, 2560.0, 1440.0), 24.0, 1.5);
        let glass = snap_rect(RectF::new(-300.0, 40.0, 1200.0, 800.0), 1.5);
        let src = whole.src_of(glass);
        let k = whole.shrink as f64;
        assert_eq!((whole.area.loc.x as f64 + src.loc.x * k, whole.area.loc.y as f64 + src.loc.y * k), (-450.0, 60.0), "half off the screen, as the window is");
        assert_eq!((src.size.w * k, src.size.h * k), (1800.0, 1200.0));
        assert_eq!(whole.src_of(whole.glass), whole.src(), "its own glass is where it always was");
    }

    #[test]
    fn the_glass_maps_to_its_texels() {
        let p = Plan::new(RectF::new(100.0, 50.0, 300.0, 400.0), 20.0, 1.0);
        assert_eq!(p.shrink, 8);
        let src = p.src();
        assert_eq!((src.size.w, src.size.h), (300.0 / 8.0, 400.0 / 8.0));
        let x = p.area.loc.x as f64 + src.loc.x * 8.0;
        assert_eq!(x, 100.0);
    }
}
