// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Windows that do not fit a tile even at their minimum, as macOS leaves
//! them: over the tiles, floating at their minimum, while the other tiles
//! share the room. [`fit_minimums`] first takes what the neighbours can
//! give; a tile still smaller than its window's minimum goes aside. Which
//! one: the last in tile order (the last to come), the focused one only
//! when it is the one short. What is aside comes back to its own place
//! when the room is there again (a window closed, another layout, a
//! larger monitor). The answer depends on the tiles and the room alone,
//! and on the focus only at the moment one must go, so a click on another
//! window never moves the layout ([`settle`] keeps what it decided).

use super::{fit_minimums, Layout, LayoutConfig, Params};
use crate::Rect;

/// Below a minimum by less than this is no shortfall (float noise).
const SHORT: f32 = 0.5;

/// The tiles of one workspace as [`settle`] needs them.
pub struct Tiles<'a> {
    pub layout: &'a dyn Layout,
    pub params: &'a Params,
    pub cfg: &'a LayoutConfig,
    /// Each tile's window's minimum frame, in tile order.
    pub mins: &'a [(f32, f32)],
}

impl Tiles<'_> {
    /// The frames of the tiles not `aside`, in tile order (the others
    /// `None`), each grown to its minimum where its neighbours have room.
    pub fn frames(&self, aside: &[bool]) -> Vec<Option<Rect>> {
        let kept: Vec<usize> = (0..self.mins.len()).filter(|&i| !aside.get(i).copied().unwrap_or(false)).collect();
        let mut frames = self.layout.arrange(self.cfg, self.params, kept.len());
        let mins: Vec<(f32, f32)> = kept.iter().map(|&i| self.mins[i]).collect();
        if mins.iter().any(|&(w, h)| w > 0.0 || h > 0.0) {
            fit_minimums(&mut frames, &mins, self.cfg.gap);
        }
        let mut out = vec![None; self.mins.len()];
        for (k, &i) in kept.iter().enumerate() {
            out[i] = frames.get(k).copied();
        }
        out
    }

    /// The tiles kept whose frame is smaller than their minimum.
    fn short(&self, aside: &[bool]) -> Vec<usize> {
        self.frames(aside)
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.filter(|f| f.w < self.mins[i].0 - SHORT || f.h < self.mins[i].1 - SHORT).map(|_| i))
            .collect()
    }
}

/// Tiles aside come back, the first to come first, each where it fits
/// with the rest; again while one did, since a layout may give a tile more
/// room with one tile more (a grid of 4 against 3). Ends: tiles only come back.
fn back(tiles: &Tiles, aside: &mut [bool]) {
    loop {
        let mut came = false;
        for i in 0..aside.len() {
            if aside[i] {
                aside[i] = false;
                if tiles.short(aside).is_empty() {
                    came = true;
                } else {
                    aside[i] = true;
                }
            }
        }
        if !came {
            return;
        }
    }
}

/// Which tiles are aside, by tile index: those `was` aside that still
/// have no room stay so, and while a kept tile is short of its minimum
/// one more goes — the last short one but the `focus`, or the focus when
/// it alone is short.
pub fn settle(tiles: &Tiles, was: &[bool], focus: Option<usize>) -> Vec<bool> {
    let n = tiles.mins.len();
    let mut aside: Vec<bool> = (0..n).map(|i| was.get(i).copied().unwrap_or(false)).collect();
    back(tiles, &mut aside);
    loop {
        let short = tiles.short(&aside);
        let Some(&go) = short.iter().rev().find(|&&i| Some(i) != focus).or(short.last()) else { break };
        aside[go] = true;
    }
    // One that went early may fit now that a later one went too: back it
    // comes, so settling again finds nothing to change.
    back(tiles, &mut aside);
    aside
}

/// Where a window aside floats: at its minimum (no larger than the work
/// area unless the minimum is), in the middle of the work area.
pub fn aside_frame(cfg: &LayoutConfig, min: (f32, f32)) -> Rect {
    let a = cfg.work_area;
    let (w, h) = (min.0.max(cfg.min_size.0), min.1.max(cfg.min_size.1));
    let x = (a.x + (a.w - w) / 2.0).max(a.x);
    let y = (a.y + (a.h - h) / 2.0).max(a.y);
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Columns, Monocle, LAYOUTS};

    fn cfg() -> LayoutConfig {
        LayoutConfig { work_area: Rect::new(12.0, 50.0, 1896.0, 934.0), screen: Rect::new(0.0, 0.0, 1920.0, 1080.0), gap: 10.0, min_size: (320.0, 200.0) }
    }

    /// A work area 1200 px wide: three columns of 393.
    fn narrow() -> LayoutConfig {
        LayoutConfig { work_area: Rect::new(0.0, 0.0, 1200.0, 800.0), ..cfg() }
    }

    fn c_wide() -> LayoutConfig {
        LayoutConfig { work_area: Rect::new(0.0, 0.0, 2400.0, 800.0), ..cfg() }
    }

    fn tiles<'a>(layout: &'a dyn Layout, p: &'a Params, c: &'a LayoutConfig, mins: &'a [(f32, f32)]) -> Tiles<'a> {
        Tiles { layout, params: p, cfg: c, mins }
    }

    #[test]
    fn a_window_that_cannot_have_its_minimum_goes_over_the_tiles() {
        let (p, c) = (Params::default(), cfg());
        // Five columns of a 1896 px area, «Диски» (760) the last: the others
        // give it all they can and it is still short.
        let mins = [(320.0, 200.0), (320.0, 200.0), (320.0, 200.0), (320.0, 200.0), (760.0, 520.0)];
        let t = tiles(&Columns, &p, &c, &mins);
        let aside = settle(&t, &[], None);
        assert_eq!(aside, [false, false, false, false, true]);
        let frames = t.frames(&aside);
        assert!(frames[4].is_none());
        for (i, f) in frames.iter().enumerate().take(4) {
            let f = f.unwrap();
            assert!(f.w >= mins[i].0 - SHORT, "{i}: {f:?}");
        }
        assert_eq!(aside_frame(&c, mins[4]), Rect::new(12.0 + (1896.0 - 760.0) / 2.0, 50.0 + (934.0 - 520.0) / 2.0, 760.0, 520.0));
    }

    #[test]
    fn the_focus_goes_aside_only_when_it_alone_is_short() {
        let p = Params::default();
        // Two short ones in three columns of 1200 px: the last goes, but not the focused one.
        let c = narrow();
        let mins = [(600.0, 200.0), (320.0, 200.0), (600.0, 200.0)];
        let t = tiles(&Columns, &p, &c, &mins);
        assert_eq!(settle(&t, &[], None), [false, false, true]);
        let aside = settle(&t, &[], Some(2));
        assert_eq!(aside, [true, false, false], "the focused one stays");
        assert!(t.short(&aside).is_empty());
        // Short alone, it goes.
        let mins = [(320.0, 200.0), (320.0, 200.0), (320.0, 200.0), (320.0, 200.0), (1700.0, 200.0)];
        let t = tiles(&Columns, &p, &c, &mins);
        assert_eq!(settle(&t, &[], Some(4)), [false, false, false, false, true]);
    }

    #[test]
    fn what_was_decided_stays_when_the_focus_moves_and_comes_back_when_there_is_room() {
        let p = Params::default();
        let c = narrow();
        let mins = [(600.0, 200.0), (320.0, 200.0), (600.0, 200.0)];
        let t = tiles(&Columns, &p, &c, &mins);
        let first = settle(&t, &[], Some(2));
        assert_eq!(first, [true, false, false]);
        for focus in [None, Some(0), Some(1), Some(2)] {
            assert_eq!(settle(&t, &first, focus), first, "focus {focus:?}: no jump");
        }
        // A neighbour closed: the room is there, it comes back to its place.
        let fewer = [mins[0], mins[1]];
        let t = tiles(&Columns, &p, &c, &fewer);
        assert_eq!(settle(&t, &[true, false], None), [false, false]);
        // A larger monitor too.
        let wide = c_wide();
        let t = tiles(&Columns, &p, &wide, &mins);
        assert_eq!(settle(&t, &first, None), [false; 3]);
    }

    #[test]
    fn stacked_layouts_and_windows_without_a_minimum_never_go_aside() {
        let (p, c) = (Params::default(), cfg());
        let mins = [(1800.0, 900.0); 6];
        assert_eq!(settle(&tiles(&Monocle, &p, &c, &mins), &[], None), [false; 6], "every tile is the whole area");
        let none = [(0.0, 0.0); 30];
        for layout in LAYOUTS {
            assert!(settle(&tiles(*layout, &p, &c, &none), &[], None).iter().all(|a| !a), "{}", layout.id());
        }
    }
}
