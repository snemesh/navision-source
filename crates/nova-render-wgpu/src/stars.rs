// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The wallpaper's star dust as nova-render draws it: the still stars baked
//! into the desktop's wallpaper, the twinkling few drawn over it each frame
//! as small instances of `star.wgsl` (so a twinkle redraws a few pixels).
//! Where the stars are and how bright is [`nova_paint::stars`]'s.

use crate::geom::{to_area, Px};
use bytemuck::{Pod, Zeroable};
use nova_paint::stars::{self, Star};

/// A star, as `star.wgsl` reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(crate) struct StarData {
    pub dst: [f32; 4],
    pub p0: [f32; 4],
    pub p1: [f32; 4],
}

/// A still star baked at `scale` into a wallpaper of a `dark` look, as
/// nova-render's still texture has it.
pub(crate) fn still(star: &Star, scale: f32, dark: bool) -> StarData {
    let [x, y, w, h] = star.still_px(scale);
    StarData {
        dst: [x as f32, y as f32, w as f32, h as f32],
        p0: [w as f32, h as f32, star.r * scale, 1.0],
        p1: [stars::still_alpha(dark), 0.0, 0.0, 0.0],
    }
}

/// A twinkling star at ambient `time`, and where it lands; `None` while
/// it is out.
pub(crate) fn twinkling(star: &Star, time: f32, dark: bool, scale: f64) -> Option<(StarData, Px)> {
    let a = star.twinkle(time, dark);
    if a <= 0.0 {
        return None;
    }
    // As Smithay places nova-render's element: whole logical px, then scaled.
    let area = to_area(star.rect());
    let p = |v: i32| (f64::from(v) * scale).round() as i32;
    let dst = Px::new(p(area.x), p(area.y), p(area.w), p(area.h));
    let s = scale as f32;
    let data = StarData {
        dst: dst.f32x4(),
        p0: [area.w as f32 * s, area.h as f32 * s, star.r * s, s],
        p1: [a, 0.0, 0.0, 0.0],
    };
    Some((data, dst))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_twinkling_star_lands_on_whole_pixels_around_it() {
        let star = Star { cell: (0, 0), c: (100.4, 50.6), r: 1.0, speed: 1.0, phase: std::f32::consts::FRAC_PI_2, twinkles: true };
        let (data, at) = twinkling(&star, 0.0, true, 2.0).expect("bright at its peak");
        assert_eq!(data.p1[0], stars::peak(true));
        assert!(at.x <= 200 && at.x + at.w >= 202 && at.y <= 100 && at.y + at.h >= 102, "{at:?}");
        let out = Star { phase: -std::f32::consts::FRAC_PI_2, ..star };
        assert!(twinkling(&out, 0.0, true, 2.0).is_none(), "out at its trough");
    }

    #[test]
    fn a_still_star_is_measured_in_its_own_pixels() {
        let star = Star { cell: (0, 0), c: (10.0, 20.0), r: 1.0, speed: 1.0, phase: 0.0, twinkles: false };
        let d = still(&star, 2.0, false);
        assert_eq!(d.dst, [15.0, 35.0, 10.0, 10.0]);
        assert_eq!(d.p0, [10.0, 10.0, 2.0, 1.0]);
    }
}
