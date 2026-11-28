// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Tiles no smaller than their windows allow: after a layout has placed
//! them, a tile narrower (or lower) than its window's minimum takes the
//! room it lacks from the tiles beyond its edge, moving the border they
//! share as far as their own minimums let them give. It works on frames
//! alone, so every layout gets it: the tiles of a layout partition the
//! work area, and a border moved for all the tiles along it keeps them a
//! partition. Where the neighbours cannot give enough, the tile stays as
//! small as the room allows (the window then shows as much as fits), as
//! the layouts of Amethyst and Hyprland leave a window that cannot shrink.

use super::span::Axis;
use crate::Rect;

/// How close two edges must be to count as one border (float noise).
const EDGE: f32 = 0.5;

/// Make each of `frames` at least `mins[i]` (width, height) where its
/// neighbours have room to spare; `gap` is the layout's gap between tiles.
pub fn fit_minimums(frames: &mut [Rect], mins: &[(f32, f32)], gap: f32) {
    for axis in [Axis::X, Axis::Y] {
        let want: Vec<f32> = mins.iter().map(|&(w, h)| if axis == Axis::X { w } else { h }).collect();
        for i in 0..frames.len().min(want.len()) {
            for after in [true, false] {
                let short = want[i] - axis.of(frames[i]).1;
                if short > EDGE {
                    widen(frames, &want, axis, i, short, gap, after);
                }
            }
        }
    }
}

/// Move the border on tile `i`'s far (`after`) or near edge along `axis`
/// by up to `short`, as far as the tiles beyond it can give.
fn widen(frames: &mut [Rect], want: &[f32], axis: Axis, i: usize, short: f32, gap: f32, after: bool) {
    let (start, len) = axis.of(frames[i]);
    let line = if after { start + len } else { start };
    // The tiles on each side of the border, along all of its length: from
    // tile `i`, every tile across it that overlaps one on this side, and so
    // on, so the border moves as one line.
    let (mut near, mut far) = (vec![i], Vec::new());
    loop {
        let grown = (near.len(), far.len());
        for j in 0..frames.len() {
            let (s, l) = axis.of(frames[j]);
            let on_near = (if after { s + l - line } else { s - line }).abs() < EDGE;
            let on_far = (if after { s - gap - line } else { s + l + gap - line }).abs() < EDGE;
            let beside = |set: &[usize]| set.iter().any(|&k| across(axis, frames[k], frames[j]));
            if on_near && !near.contains(&j) && beside(&far) {
                near.push(j);
            } else if on_far && !far.contains(&j) && beside(&near) {
                far.push(j);
            }
        }
        if (near.len(), far.len()) == grown {
            break;
        }
    }
    let spare = far.iter().map(|&j| axis.of(frames[j]).1 - want.get(j).copied().unwrap_or(0.0).max(1.0)).fold(f32::INFINITY, f32::min);
    let by = short.min(spare);
    if far.is_empty() || by <= 0.0 {
        return;
    }
    for &j in &near {
        frames[j] = grow(axis, frames[j], after, by);
    }
    for &j in &far {
        frames[j] = grow(axis, frames[j], !after, -by);
    }
}

/// `r` longer by `by` along `axis` at its far end (`after`) or near one.
fn grow(axis: Axis, r: Rect, after: bool, by: f32) -> Rect {
    let (s, l) = axis.of(r);
    axis.rect(r, if after { (s, l + by) } else { (s - by, l + by) })
}

/// Whether `a` and `b` lie side by side across `axis` (overlap along the other one).
fn across(axis: Axis, a: Rect, b: Rect) -> bool {
    let (as_, al) = axis.other().of(a);
    let (bs, bl) = axis.other().of(b);
    as_ < bs + bl - EDGE && bs < as_ + al - EDGE
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Centered, Columns, Dwindle, Layout, LayoutConfig, Params, LAYOUTS};

    fn cfg() -> LayoutConfig {
        let a = Rect::new(0.0, 40.0, 1920.0, 1000.0);
        LayoutConfig { work_area: a, screen: Rect::new(0.0, 0.0, 1920.0, 1080.0), gap: 10.0, min_size: (320.0, 200.0) }
    }

    fn overlap(a: Rect, b: Rect) -> bool {
        a.x < b.x + b.w - EDGE && b.x < a.x + a.w - EDGE && a.y < b.y + b.h - EDGE && b.y < a.y + a.h - EDGE
    }

    /// Inside the work area, no two overlapping, and its far edges still
    /// reached: the tiles fill what they filled.
    fn still_tiles(before: &[Rect], after: &[Rect], area: Rect) {
        let reach = |f: &[Rect]| f.iter().fold((f32::MAX, f32::MAX, f32::MIN, f32::MIN), |(l, t, r, b), x| (l.min(x.x), t.min(x.y), r.max(x.x + x.w), b.max(x.y + x.h)));
        let (a, b) = (reach(before), reach(after));
        assert!((a.0 - b.0).abs() < EDGE && (a.1 - b.1).abs() < EDGE && (a.2 - b.2).abs() < EDGE && (a.3 - b.3).abs() < EDGE, "the same reach: {before:?} → {after:?}");
        for (i, a) in after.iter().enumerate() {
            assert!(a.w >= 1.0 && a.h >= 1.0, "{a:?}");
            assert!(a.x >= area.x - EDGE && a.y >= area.y - EDGE && a.x + a.w <= area.x + area.w + EDGE && a.y + a.h <= area.y + area.h + EDGE, "{a:?} out of {area:?}");
            for b in &after[i + 1..] {
                assert!(!overlap(*a, *b), "{a:?} over {b:?}");
            }
        }
    }

    #[test]
    fn a_narrow_side_column_takes_its_minimum_from_the_master() {
        let c = cfg();
        let p = Params { masters: 1, ratio: 0.6 };
        let before = Centered.arrange(&c, &p, 3);
        let mut f = before.clone();
        // The right column (the first stacked window) wants 760.
        let mins = [(0.0, 0.0), (760.0, 420.0), (0.0, 0.0)];
        assert!(f[1].w < 760.0, "{f:?}");
        fit_minimums(&mut f, &mins, c.gap);
        assert!((f[1].w - 760.0).abs() < 0.01, "{f:?}");
        assert!(f[0].w < before[0].w, "the master gave it");
        assert_eq!(f[2], before[2], "the other column is untouched");
        still_tiles(&before, &f, c.work_area);
    }

    #[test]
    fn neighbours_give_only_down_to_their_own_minimums() {
        let c = cfg();
        let before = Columns.arrange(&c, &Params::default(), 3);
        let mut f = before.clone();
        let mins = [(900.0, 0.0), (500.0, 0.0), (0.0, 0.0)];
        fit_minimums(&mut f, &mins, c.gap);
        assert!((f[1].w - 500.0).abs() < 0.01, "the neighbour gave down to its own minimum: {f:?}");
        assert!(f[0].w > before[0].w && f[0].w < 900.0, "as much as it could get: {f:?}");
        assert_eq!(f[2], before[2]);
        still_tiles(&before, &f, c.work_area);
        // More than the screen holds: as much as the others can give, no overlap.
        let mut f = before.clone();
        fit_minimums(&mut f, &[(1500.0, 0.0), (1500.0, 0.0), (0.0, 0.0)], c.gap);
        still_tiles(&before, &f, c.work_area);
    }

    #[test]
    fn a_border_moves_along_all_its_length() {
        // Dwindle: the first tile on the left, the rest stacked on the
        // right of one border; the first wants more width.
        let c = cfg();
        let before = Dwindle.arrange(&c, &Params::default(), 3);
        let mut f = before.clone();
        fit_minimums(&mut f, &[(1300.0, 0.0), (0.0, 0.0), (0.0, 0.0)], c.gap);
        assert!((f[0].w - 1300.0).abs() < 0.01, "{f:?}");
        still_tiles(&before, &f, c.work_area);
    }

    #[test]
    fn every_layout_stays_a_tiling_whatever_the_minimums() {
        let c = cfg();
        for layout in LAYOUTS {
            for n in 1..7 {
                let before = layout.arrange(&c, &Params::default(), n);
                if before.windows(2).any(|w| w[0] == w[1]) {
                    continue; // monocle: one frame for all
                }
                for big in 0..n {
                    let mut mins = vec![(0.0, 0.0); n];
                    mins[big] = (800.0, 500.0);
                    let mut f = before.clone();
                    fit_minimums(&mut f, &mins, c.gap);
                    still_tiles(&before, &f, c.work_area);
                }
            }
        }
    }

    #[test]
    fn nothing_moves_when_every_tile_is_big_enough() {
        let c = cfg();
        let before = Centered.arrange(&c, &Params::default(), 3);
        let mut f = before.clone();
        fit_minimums(&mut f, &[(100.0, 100.0); 3], c.gap);
        assert_eq!(f, before);
    }
}
