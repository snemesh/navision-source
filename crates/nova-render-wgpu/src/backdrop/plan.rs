// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a backdrop is made: the area gathered around the glass, how far it
//! is shrunk and how wide the blur is on the shrunk texture. The same plan
//! as nova-render's `backdrop/plan.rs`, so the blur has the same width.

use crate::geom::{snap_rect, Px};
use nova_anim::RectF;

/// Taps on each side of the blur's loop (`backdrop.wgsl`); the blur is made
/// on a texture small enough that three standard deviations fit in them.
const TAPS: i32 = 12;
/// The standard deviation, in texels of the shrunk texture, the shrinking stops at.
const SIGMA_LOW: f32 = 4.0;
/// The most a backdrop is shrunk.
const MAX_SHRINK: i32 = 32;
/// The most what is under glass is shrunk as it is gathered: one texel then
/// stands for this many pixels a side. Shrinking further by halves keeps
/// fine text from flickering through a blur.
const MAX_PRE_SHRINK: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Plan {
    /// The glass, physical px.
    pub glass: Px,
    /// What is gathered: the glass and room for the blur around it, a whole
    /// number of `shrink` texels each way.
    pub area: Px,
    /// Physical px per texel of the blurred texture (a power of two).
    pub shrink: i32,
    /// The blur's standard deviation and reach in texels of that texture.
    pub sigma: f32,
    pub reach: f32,
}

impl Plan {
    pub fn new(rect: RectF, blur: f32, scale: f64) -> Self {
        let glass = snap_rect(rect, scale);
        let sigma_px = (blur * scale as f32).max(0.5);
        let mut shrink = 1;
        while sigma_px / shrink as f32 > SIGMA_LOW && shrink < MAX_SHRINK {
            shrink *= 2;
        }
        let sigma = sigma_px / shrink as f32;
        let reach = (3.0 * sigma).ceil().min(TAPS as f32);
        let room = (reach as i32 + 1) * shrink;
        let up = |v: i32| (v + shrink - 1) / shrink * shrink;
        let area = Px::new(glass.x - room, glass.y - room, up(glass.w + 2 * room), up(glass.h + 2 * room));
        Self { glass, area, shrink, sigma, reach }
    }

    /// The blurred texture's size.
    pub fn low(&self) -> (u32, u32) {
        ((self.area.w / self.shrink) as u32, (self.area.h / self.shrink) as u32)
    }

    /// Physical px per texel the area is gathered at: half the shrink, at
    /// most [`MAX_PRE_SHRINK`]; the halves do the rest.
    pub fn pre(&self) -> i32 {
        (self.shrink / 2).clamp(1, MAX_PRE_SHRINK)
    }

    /// The textures from the gathered one down to the blurred size, each
    /// half the one before.
    pub fn steps(&self) -> Vec<(u32, u32)> {
        let pre = self.pre();
        let mut px = ((self.area.w / pre) as u32, (self.area.h / pre) as u32);
        let mut out = vec![px];
        while px.0 > self.low().0 {
            px = (px.0 / 2, px.1 / 2);
            out.push(px);
        }
        out
    }

    /// The glass inside the blurred texture, in texture coordinates x0 y0 x1 y1.
    pub fn inner(&self) -> [f32; 4] {
        let (lw, lh) = self.low();
        let k = self.shrink as f32;
        let x = (self.glass.x - self.area.x) as f32 / k;
        let y = (self.glass.y - self.area.y) as f32 / k;
        let (w, h) = (self.glass.w as f32 / k, self.glass.h as f32 / k);
        [x / lw as f32, y / lh as f32, (x + w) / lw as f32, (y + h) / lh as f32]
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
                assert!(k.count_ones() == 1 && k <= MAX_SHRINK);
                assert!(p.sigma <= SIGMA_LOW || k == MAX_SHRINK);
                assert_eq!((p.area.w % k, p.area.h % k), (0, 0), "whole texels");
                let steps = p.steps();
                assert_eq!(*steps.last().unwrap(), p.low(), "the halves end at the blur's size");
                let i = p.inner();
                assert!(i[0] > 0.0 && i[1] > 0.0 && i[2] < 1.0 && i[3] < 1.0, "the glass is inside its room: {i:?}");
            }
        }
    }

    #[test]
    fn a_wide_blur_gathers_small() {
        let p = Plan::new(RectF::new(100.0, 50.0, 300.0, 400.0), 36.0, 2.0);
        assert_eq!((p.shrink, p.pre()), (32, 4), "the halves take it from 4 to 32");
        assert_eq!(p.steps().len(), 4, "gathered at 4, then 8, 16, 32");
        assert_eq!(Plan::new(RectF::new(0.0, 0.0, 40.0, 40.0), 2.5, 1.0).pre(), 1, "a lens's light blur is gathered whole");
    }
}
