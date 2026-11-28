// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The new theme opening over the old one ([`nova_shell_live::reveal`]),
//! and the band of the screen each step of its circle uncovers: what the
//! compositor's damage tracker cannot see by itself.

pub use nova_shell_live::reveal::{Mask, Origin, Reveal, AUTO, PICKED};

/// What of a screen `size` (its logical px) the old picture drew
/// differently at `now` than at `was`, as rects (x, y, w, h) to redraw: a
/// growing circle draws only its new band anew, and the damage tracker
/// knows of it from nothing else (the picture and its shader stay the same
/// element; only the shader's radius changes). The band is what lies in the
/// square around the new circle and outside the square inside the old one;
/// a dissolve changes its opacity, which the tracker sees by itself.
pub fn uncovered(was: Mask, now: Mask, (w, h): (f32, f32)) -> Vec<(f32, f32, f32, f32)> {
    let (Mask::Circle { x, y, radius: r0 }, Mask::Circle { radius: r1, .. }) = (was, now) else { return Vec::new() };
    if r1 <= r0 {
        return Vec::new();
    }
    // A pixel's edge is smoothed over a pixel (`REVEAL`): a little more.
    let outer = clip((x - r1 - EDGE, y - r1 - EDGE, x + r1 + EDGE, y + r1 + EDGE), (w, h));
    let half = (r0 - EDGE).max(0.0) / std::f32::consts::SQRT_2;
    let Some((ox0, oy0, ox1, oy1)) = outer else { return Vec::new() };
    let inner = clip((x - half, y - half, x + half, y + half), (w, h)).and_then(|(ix0, iy0, ix1, iy1)| {
        let (ix0, iy0, ix1, iy1) = (ix0.max(ox0), iy0.max(oy0), ix1.min(ox1), iy1.min(oy1));
        (ix0 < ix1 && iy0 < iy1).then_some((ix0, iy0, ix1, iy1))
    });
    let Some((ix0, iy0, ix1, iy1)) = inner else { return vec![(ox0, oy0, ox1 - ox0, oy1 - oy0)] };
    // Above, below, and the two sides between them.
    [(ox0, oy0, ox1, iy0), (ox0, iy1, ox1, oy1), (ox0, iy0, ix0, iy1), (ix1, iy0, ox1, iy1)]
        .into_iter()
        .filter(|&(x0, y0, x1, y1)| x0 < x1 && y0 < y1)
        .map(|(x0, y0, x1, y1)| (x0, y0, x1 - x0, y1 - y0))
        .collect()
}

/// Past the circle's radius its smoothed edge still changes, logical px.
const EDGE: f32 = 2.0;

/// `(x0, y0, x1, y1)` within a `w` × `h` screen; `None` when nothing is left.
fn clip((x0, y0, x1, y1): (f32, f32, f32, f32), (w, h): (f32, f32)) -> Option<(f32, f32, f32, f32)> {
    let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(w), y1.min(h));
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (f32, f32, f32, f32) = (0.0, 0.0, 1920.0, 1080.0);
    const BUTTON: Origin = Origin { x: 1500.0, y: 300.0, r0: 14.0 };

    /// How much of the old picture the shader keeps at (`px`, `py`).
    fn kept(m: Mask, px: f32, py: f32) -> f32 {
        let Mask::Circle { x, y, radius } = m else { panic!() };
        ((px - x).hypot(py - y) - radius + 0.5).clamp(0.0, 1.0)
    }

    #[test]
    fn every_pixel_a_step_of_the_circle_changes_is_in_its_band() {
        let size = (SCREEN.2, SCREEN.3);
        let mut r = Reveal::new(BUTTON, PICKED, true);
        let mut was = r.mask(SCREEN);
        let mut steps = 0;
        while r.step(1.0 / 120.0) {
            let now = r.mask(SCREEN);
            let band = uncovered(was, now, size);
            let inside = |px: f32, py: f32| band.iter().any(|&(x, y, w, h)| px >= x && py >= y && px <= x + w && py <= y + h);
            for gy in (0..SCREEN.3 as i32).step_by(7) {
                for gx in (0..SCREEN.2 as i32).step_by(7) {
                    let (px, py) = (gx as f32 + 0.5, gy as f32 + 0.5);
                    if (kept(was, px, py) - kept(now, px, py)).abs() > 1e-4 {
                        assert!(inside(px, py), "({px}, {py}) changed outside {band:?}, step {steps}");
                    }
                }
            }
            was = now;
            steps += 1;
        }
        assert!(steps > 40, "{steps} steps at 120 Hz");
    }

    #[test]
    fn a_late_step_redraws_far_less_than_the_screen() {
        let size = (SCREEN.2, SCREEN.3);
        let mut r = Reveal::new(BUTTON, PICKED, true);
        r.step(0.3);
        let was = r.mask(SCREEN);
        r.step(1.0 / 120.0);
        let area: f32 = uncovered(was, r.mask(SCREEN), size).iter().map(|&(_, _, w, h)| w * h).sum();
        assert!(area > 0.0 && area < 0.6 * size.0 * size.1, "{area} of {}", size.0 * size.1);
        let early = Reveal::new(BUTTON, PICKED, true);
        let mut next = early;
        next.step(1.0 / 120.0);
        let first: f32 = uncovered(early.mask(SCREEN), next.mask(SCREEN), size).iter().map(|&(_, _, w, h)| w * h).sum();
        assert!(first < 0.01 * size.0 * size.1, "near the button only: {first}");
    }

    #[test]
    fn a_dissolve_needs_no_band() {
        let size = (SCREEN.2, SCREEN.3);
        assert!(uncovered(Mask::Fade(1.0), Mask::Fade(0.5), size).is_empty());
        let m = Mask::Circle { x: 10.0, y: 10.0, radius: 50.0 };
        assert!(uncovered(m, m, size).is_empty(), "no growth, nothing new");
    }

}
