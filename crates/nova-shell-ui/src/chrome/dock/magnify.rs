// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Magnification, macOS's «Увеличение» of the Dock: the icons near the
//! pointer grow on a bell of their distance from it, and the row spreads to
//! make room so that the point under the pointer stays under it — icons
//! left of it move left, those right of it move right. Pure: the row at
//! rest and the [`Lens`] the compositor moves come in, where each piece of
//! the row goes comes out.
//!
//! The bell and the anchor follow Plank's `PositionManager` (zoom by the
//! distance of an icon's resting centre from the cursor, `zoom_in_progress`
//! easing it in and out); where Plank pulls the icons in by an estimate
//! («the .66 value comes from the area under the curve»), the row here is
//! stretched evenly by the bell, padding and gaps with the icons: a point
//! of the row at rest goes where the area under the bell up to it puts it.
//! That moves smoothly with the pointer, so an icon goes one way as the
//! pointer crosses the dock slowly. Laid end to end from the exact grown
//! icons instead (until 2026-10-30), the row grew more over an icon than
//! over a gap and shook left and right under a slow pointer.
//! The bell is a raised cosine instead of Plank's parabola: it reaches 0
//! with a flat end, so an icon leaving its reach stops growing without a
//! kink. `docs/MOTION.md`, «Увеличение Дока», has the sources.

/// The dock's magnification as the compositor hands it over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    /// Where the pointer is along the dock, output-local; while the dock
    /// shrinks back, where it left.
    pub at: f32,
    /// How far magnified, 0 (at rest) to 1: the spring the compositor moves.
    pub amount: f32,
    /// How many times its size the icon right under the pointer grows at
    /// full amount ([`peak`]); 1: magnification is off.
    pub peak: f32,
}

impl Lens {
    /// Magnification off: the dock lifts the icon under the pointer instead.
    pub const OFF: Lens = Lens { at: 0.0, amount: 0.0, peak: 1.0 };

    /// Settings turned it on (with less motion the compositor hands [`Lens::OFF`]).
    pub fn enabled(self) -> bool {
        self.peak > 1.0
    }

    /// How much the icon under the pointer grows now, over its own size.
    fn growth(self) -> f32 {
        (self.peak - 1.0).max(0.0) * self.amount.clamp(0.0, 1.0)
    }
}

impl Default for Lens {
    fn default() -> Self {
        Self::OFF
    }
}

/// The smallest and the largest magnification the slider of Settings → Стол
/// и Док sets: a fifth more, up to twice the icon (macOS's slider runs from
/// the icon's own size to 128 px, about 2.7 times its 48; past twice ours
/// the icon covers the windows' content far above the dock).
pub const PEAKS: (f32, f32) = (1.2, 2.0);

/// Where the slider stands by default: half as big again (×1.5), a
/// moderate magnification.
pub const DEFAULT_SIZE: f32 = 0.375;

/// The magnification the slider at `size` (0 to 1) sets.
pub fn peak(size: f32) -> f32 {
    let (lo, hi) = PEAKS;
    lo + (hi - lo) * size.clamp(0.0, 1.0)
}

/// How far the bell reaches each way, in the dock's slots (an icon and its
/// gap): the icon under the pointer, two neighbours a side growing less and
/// the third just reached — as many as macOS moves.
pub const REACH: f32 = 3.0;

/// The bell at `u`, the distance over its reach: 1 at the pointer, 0 from
/// the reach on, flat at both ends (a raised cosine).
pub fn bell(u: f32) -> f32 {
    let u = u.abs();
    if u >= 1.0 {
        0.0
    } else {
        (1.0 + (std::f32::consts::PI * u).cos()) / 2.0
    }
}

/// The area under the bell from 0 to `u` (odd: negative left of 0), half
/// either way from its reach on.
fn bell_area(u: f32) -> f32 {
    let u = u.clamp(-1.0, 1.0);
    u / 2.0 + (std::f32::consts::PI * u).sin() / (2.0 * std::f32::consts::PI)
}

/// A piece of the dock's row at rest: its length along the row, and
/// whether it grows (an icon) or keeps its length (padding, a gap, a
/// separator).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece {
    pub len: f32,
    pub grows: bool,
}

/// Where a piece went: its start and its length, stretched, and how many
/// times its size at rest it is drawn (an icon in the middle of its
/// stretch; 1 for what does not grow).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub x: f32,
    pub len: f32,
    pub scale: f32,
}

/// Lay `row`, which starts at `x0` at rest, under `lens`; `reach` px is
/// how far the bell reaches each way. At rest every piece is where it was.
///
/// The row is stretched evenly by `1 + share·growth·bell` at each point of
/// it, `share` being how much of the row grows (the icons'), so it grows by
/// as much as its icons do: a point `p` at rest goes to
/// `p + share·growth·reach·area((p − at)/reach)`, less that of the point
/// that stays, the one under the pointer or the nearer end with the
/// pointer off the row. Pieces stay end to end; an icon grows by the bell
/// at its centre at rest, in the middle of its piece, into the stretched
/// gaps beside it (which keep some 4 px at ×2).
pub fn lay(row: &[Piece], x0: f32, lens: Lens, reach: f32) -> Vec<Placed> {
    let total: f32 = row.iter().map(|p| p.len).sum();
    let share = row.iter().filter(|p| p.grows).map(|p| p.len).sum::<f32>() / total.max(1.0);
    let growth = lens.growth();
    let (reach, end) = (reach.max(1.0), x0 + total);
    let stretch = share * growth * reach;
    let stays = stretch * bell_area((lens.at.clamp(x0, end) - lens.at) / reach);
    let to = |p: f32| if growth > 0.0 { p + stretch * bell_area((p - lens.at) / reach) - stays } else { p };
    let mut x = x0;
    row.iter()
        .map(|p| {
            // By its centre at rest: what grows does not move the bell.
            let scale = if p.grows && growth > 0.0 { 1.0 + growth * bell((x + p.len / 2.0 - lens.at) / reach) } else { 1.0 };
            let (from, till) = (to(x), to(x + p.len));
            x += p.len;
            Placed { x: from, len: till - from, scale }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICON: f32 = 48.0;
    const GAP: f32 = 8.0;
    const REACH_PX: f32 = REACH * (ICON + GAP);

    /// Padding, `n` icons with gaps between, padding.
    fn row(n: usize) -> Vec<Piece> {
        let mut row = vec![Piece { len: 12.0, grows: false }];
        for i in 0..n {
            if i > 0 {
                row.push(Piece { len: GAP, grows: false });
            }
            row.push(Piece { len: ICON, grows: true });
        }
        row.push(Piece { len: 12.0, grows: false });
        row
    }

    fn end(laid: &[Placed]) -> f32 {
        laid.last().map_or(0.0, |p| p.x + p.len)
    }

    /// The icons' centres at rest from `x0`.
    fn centre(i: usize, x0: f32) -> f32 {
        x0 + 12.0 + i as f32 * (ICON + GAP) + ICON / 2.0
    }

    #[test]
    fn the_bell_is_one_at_the_pointer_and_flat_at_its_reach() {
        assert_eq!(bell(0.0), 1.0);
        assert!((bell(0.5) - 0.5).abs() < 1e-6);
        assert_eq!(bell(1.0), 0.0);
        assert_eq!(bell(-2.0), 0.0);
        assert_eq!(bell(-0.3), bell(0.3), "the same both ways");
        // Flat at both ends: a step past the middle or near the reach changes little.
        assert!(1.0 - bell(0.02) < 1e-3 && bell(0.98) < 1e-3);
        let falls = (0..=20).map(|i| bell(i as f32 / 20.0)).collect::<Vec<_>>();
        assert!(falls.windows(2).all(|w| w[1] <= w[0]), "it only falls");
    }

    #[test]
    fn at_rest_or_off_every_piece_stays_where_it_was() {
        let r = row(7);
        let rest = lay(&r, 100.0, Lens::OFF, REACH_PX);
        assert_eq!(rest[0].x, 100.0);
        assert!(rest.iter().all(|p| p.scale == 1.0));
        let still = lay(&r, 100.0, Lens { at: centre(3, 100.0), amount: 0.0, peak: 2.0 }, REACH_PX);
        assert_eq!(still, rest, "no amount: no growth");
        let off = lay(&r, 100.0, Lens { at: centre(3, 100.0), amount: 1.0, peak: 1.0 }, REACH_PX);
        assert_eq!(off, rest, "peak 1: off");
    }

    #[test]
    fn the_icon_under_the_pointer_grows_most_and_its_neighbours_less() {
        let r = row(7);
        let at = centre(3, 0.0);
        let laid = lay(&r, 0.0, Lens { at, amount: 1.0, peak: 2.0 }, REACH_PX);
        let scale = |i: usize| laid[1 + 2 * i].scale;
        assert!((scale(3) - 2.0).abs() < 1e-5, "the peak right under it");
        assert!(scale(2) < scale(3) && scale(1) < scale(2) && scale(0) <= scale(1));
        assert_eq!(scale(2), scale(4), "symmetric about the pointer");
        assert_eq!(scale(0), 1.0, "three slots off: out of reach");
        assert!(laid.iter().step_by(2).all(|p| p.scale == 1.0), "padding and gaps keep their length");
    }

    #[test]
    fn the_point_under_the_pointer_stays_under_it_and_nothing_overlaps() {
        let r = row(9);
        for k in 0..=40 {
            // Across the whole row and a little past both ends.
            let at = -20.0 + k as f32 * (end(&lay(&r, 0.0, Lens::OFF, 1.0)) + 40.0) / 40.0;
            let lens = Lens { at, amount: 1.0, peak: 1.8 };
            let laid = lay(&r, 0.0, lens, REACH_PX);
            assert!(laid.windows(2).all(|w| (w[0].x + w[0].len - w[1].x).abs() < 1e-3), "end to end at {at}");
            // The piece under the pointer at rest is under it grown, at the same share of it.
            let mut x = 0.0;
            for (p, placed) in r.iter().zip(&laid) {
                if at >= x && at < x + p.len {
                    let share = (at - x) / p.len;
                    // The stretch is not even across a piece: a fraction of a pixel.
                    assert!((placed.x + share * placed.len - at).abs() < 0.5, "anchored at {at}");
                }
                x += p.len;
            }
        }
    }

    #[test]
    fn a_slow_pointer_moves_every_icon_and_both_ends_one_way() {
        // developer 2026-10-30: the dock shook left and right under a slow
        // pointer; laid from the grown icons, each turned twice a slot.
        let r = row(10);
        let rest = end(&lay(&r, 0.0, Lens::OFF, 1.0));
        let marks = |at: f32| {
            let laid = lay(&r, 0.0, Lens { at, amount: 1.0, peak: 1.5 }, REACH_PX);
            let mut m: Vec<f32> = laid.iter().skip(1).step_by(2).map(|p| p.x + p.len / 2.0).collect();
            m.extend([laid[0].x, end(&laid)]);
            m
        };
        let mut last = marks(1.0);
        for k in 1..((rest - 2.0) * 8.0) as usize {
            let now = marks(1.0 + k as f32 / 8.0);
            for (i, (a, b)) in last.iter().zip(&now).enumerate() {
                assert!(b - a < 1e-3, "mark {i} went right at {}: {a} → {b}", 1.0 + k as f32 / 8.0);
            }
            last = now;
        }
    }

    #[test]
    fn grown_icons_keep_a_gap_between_them() {
        for (n, peak) in [(3, 2.0), (10, 2.0), (10, 1.2)] {
            let r = row(n);
            for k in 0..=200 {
                let at = -20.0 + k as f32 * (end(&lay(&r, 0.0, Lens::OFF, 1.0)) + 40.0) / 200.0;
                let laid = lay(&r, 0.0, Lens { at, amount: 1.0, peak }, REACH_PX);
                let drawn: Vec<(f32, f32)> = laid.iter().skip(1).step_by(2).map(|p| (p.x + p.len / 2.0, ICON * p.scale / 2.0)).collect();
                assert!(drawn.windows(2).all(|w| w[1].0 - w[1].1 - (w[0].0 + w[0].1) > 3.0), "{n} icons ×{peak} at {at}: {drawn:?}");
            }
        }
    }

    #[test]
    fn the_row_grows_both_ways_from_the_middle_and_away_from_an_end() {
        let r = row(7);
        let rest = lay(&r, 0.0, Lens::OFF, 1.0);
        let middle = lay(&r, 0.0, Lens { at: centre(3, 0.0), amount: 1.0, peak: 2.0 }, REACH_PX);
        let grown = end(&middle) - middle[0].x - end(&rest);
        assert!(grown > ICON, "it spreads: {grown}");
        assert!((-middle[0].x - (end(&middle) - end(&rest))).abs() < 1e-3, "as much each way over the middle icon");
        let first = lay(&r, 0.0, Lens { at: centre(0, 0.0), amount: 1.0, peak: 2.0 }, REACH_PX);
        assert!(-first[0].x < end(&first) - end(&rest), "over the first icon it grows mostly to the right");
        // Past the right end the right edge stays put and the row grows left.
        let past = lay(&r, 0.0, Lens { at: end(&rest) + 5.0, amount: 1.0, peak: 2.0 }, REACH_PX);
        assert!((end(&past) - end(&rest)).abs() < 1e-3 && past[0].x < 0.0);
    }

    #[test]
    fn the_amount_eases_the_growth_in() {
        let r = row(5);
        let at = centre(2, 0.0);
        let half = lay(&r, 0.0, Lens { at, amount: 0.5, peak: 2.0 }, REACH_PX);
        assert!((half[5].scale - 1.5).abs() < 1e-5, "half way: half the growth");
        let over = lay(&r, 0.0, Lens { at, amount: 1.3, peak: 2.0 }, REACH_PX);
        assert!((over[5].scale - 2.0).abs() < 1e-5, "a spring past 1 does not grow past the peak");
    }

    #[test]
    fn the_slider_runs_from_a_fifth_more_to_twice_and_starts_at_one_and_a_half() {
        assert_eq!(peak(0.0), PEAKS.0);
        assert_eq!(peak(1.0), PEAKS.1);
        assert_eq!(peak(7.0), PEAKS.1);
        assert!((peak(DEFAULT_SIZE) - 1.5).abs() < 1e-6);
    }
}
