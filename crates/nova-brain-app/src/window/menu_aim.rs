// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The triangle of intent of a menu's flyout (menu-aim): while the pointer
//! goes from the row that opened a flyout toward it, across other rows of
//! the menu, those rows do not take its place; a pointer that stops on one
//! of them gets it after [`GRACE`].
//!
//! Ported from three tried ones: Ben Kamens' jQuery-menu-aim (the pointer
//! heading for the submenu's near corners holds the row; 300 ms, then look
//! again; the hold renews only while the pointer gets closer), Radix UI's
//! `SubTrigger` pointer grace (a polygon from where the pointer left the
//! row, pushed 5 px back, to the content's near edge; point in polygon) and
//! the safe triangle of AppKit/WebKit submenus. Here: Radix's triangle from
//! the last point on the row, menu-aim's renewal toward the flyout, and one
//! deadline the window wakes for (`redraw_at`) instead of a timer.

use crate::ui::MenuSide as Side;
use nova_anim::RectF;
use std::time::{Duration, Instant};

/// How long a pointer may rest on another row inside the triangle before
/// that row takes the flyout's place. Why: a hand crossing to the flyout
/// slows and wobbles, and a few motion events may land on rows on the way;
/// both menu-aim and Radix wait 300 ms, long enough for a slow diagonal and
/// short enough that a pointer meaning the row gets it at once to the eye.
/// It cuts nothing off: it only decides which row is lit; a press on any
/// row acts at once whatever it says. A loaded machine only delays the
/// wake: the switch happens on the first frame after the deadline.
pub(super) const GRACE: Duration = Duration::from_millis(300);

/// The triangle's apex is pushed this far back from the pointer, away from
/// the flyout, so a hand that starts a little sideways is still heading for
/// it (Radix's bleed).
const BLEED: f32 = 5.0;

/// `p` lies in the triangle from `from` (pushed [`BLEED`] back) to the top
/// and the bottom corner of the near edge of `flyout`, open on `side`.
pub(super) fn aimed(from: (f32, f32), p: (f32, f32), flyout: RectF, side: Side) -> bool {
    let (apex, near) = match side {
        Side::Left => ((from.0 + BLEED, from.1), flyout.x + flyout.w),
        Side::Right => ((from.0 - BLEED, from.1), flyout.x),
    };
    let (top, foot) = ((near, flyout.y), (near, flyout.y + flyout.h));
    // Which side of each edge `p` is on: inside when it is on the same side
    // of all three (on an edge counts).
    let cross = |a: (f32, f32), b: (f32, f32)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0);
    let (d1, d2, d3) = (cross(apex, top), cross(top, foot), cross(foot, apex));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// The grace of an open flyout: where the pointer was last on its row,
/// and the row it rests on meanwhile, with when that row takes over.
#[derive(Debug)]
pub(super) struct Aim<T> {
    from: Option<(f32, f32)>,
    /// The pointer's last point while it is held: the hold renews only
    /// when the pointer gets closer to the flyout.
    last: Option<(f32, f32)>,
    waiting: Option<(T, Instant)>,
}

impl<T> Default for Aim<T> {
    fn default() -> Self {
        Self { from: None, last: None, waiting: None }
    }
}

impl<T: Clone> Aim<T> {
    /// The pointer is on the row that opened the flyout, at `p`.
    pub(super) fn on_row(&mut self, p: (f32, f32)) {
        *self = Self { from: Some(p), ..Self::default() };
    }

    /// Done with: the pointer reached the flyout, left the window, or the
    /// flyout closed.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// The pointer is at `p` outside the flyout, over `row` of the menu
    /// (none: a gap, a caption, beside the menu): true while it is heading
    /// for the flyout, and `row` must wait; false when it is not, and
    /// `row` takes over now (the grace is over).
    pub(super) fn hold(&mut self, p: (f32, f32), row: Option<T>, flyout: RectF, side: Side, now: Instant) -> bool {
        if !self.from.is_some_and(|from| aimed(from, p, flyout, side)) {
            self.clear();
            return false;
        }
        let closer = self.last.is_none_or(|last| match side {
            Side::Left => p.0 < last.0,
            Side::Right => p.0 > last.0,
        });
        self.last = Some(p);
        self.waiting = match (row, self.waiting.take()) {
            (None, _) => None,
            // Still heading on: the row waits from now; standing still or
            // edging back, the deadline stays where it was.
            (Some(row), Some((_, at))) if !closer => Some((row, at)),
            (Some(row), _) => Some((row, now + GRACE)),
        };
        true
    }

    /// When the row waited on takes over: the window wakes then.
    pub(super) fn due(&self) -> Option<Instant> {
        self.waiting.as_ref().map(|(_, at)| *at)
    }

    /// At `now`, the row whose wait is over, if one is: the grace ends.
    pub(super) fn settle(&mut self, now: Instant) -> Option<T> {
        let (row, at) = self.waiting.clone()?;
        if at > now {
            return None;
        }
        self.clear();
        Some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model menu's flyout at its left: the menu at x 700…960, the
    /// flyout at 456…696, foot to foot at y 600; «Усилие» at y 560…592.
    const FLYOUT: RectF = RectF { x: 456.0, y: 360.0, w: 240.0, h: 240.0 };

    #[test]
    fn the_triangle_runs_from_the_pointer_to_the_flyouts_near_corners() {
        let from = (800.0, 576.0);
        assert!(aimed(from, (750.0, 540.0), FLYOUT, Side::Left), "up and to the flyout");
        assert!(aimed(from, (700.0, 450.0), FLYOUT, Side::Left), "steeply, still inside");
        assert!(aimed(from, (803.0, 576.0), FLYOUT, Side::Left), "a hair back: the bleed");
        assert!(!aimed(from, (790.0, 450.0), FLYOUT, Side::Left), "straight up the menu");
        assert!(!aimed(from, (820.0, 560.0), FLYOUT, Side::Left), "away from it");
        assert!(!aimed(from, (750.0, 620.0), FLYOUT, Side::Left), "below its foot");
        // Mirrored for a flyout at the right.
        let right = RectF { x: 1000.0, ..FLYOUT };
        assert!(aimed((900.0, 576.0), (950.0, 540.0), right, Side::Right));
        assert!(!aimed((900.0, 576.0), (850.0, 540.0), right, Side::Right));
    }

    #[test]
    fn a_diagonal_across_other_rows_keeps_the_flyout() {
        let t0 = Instant::now();
        let mut aim = Aim::default();
        aim.on_row((800.0, 576.0));
        // Up-left over the model rows, an event every 8 ms.
        for (k, y) in [550.0, 520.0, 490.0].into_iter().enumerate() {
            let x = 780.0 - 30.0 * k as f32;
            assert!(aim.hold((x, y), Some("model"), FLYOUT, Side::Left, t0 + Duration::from_millis(8 * k as u64)), "{k}: held");
            assert_eq!(aim.settle(t0 + Duration::from_millis(8 * k as u64 + 1)), None);
        }
        // Into the gap and beyond: nothing waits, the grace goes on.
        assert!(aim.hold((698.0, 470.0), None, FLYOUT, Side::Left, t0 + Duration::from_millis(30)));
        assert_eq!(aim.due(), None, "over nothing: nothing to switch to");
    }

    #[test]
    fn a_rest_on_another_row_gives_it_the_place_once_grace_is_over() {
        let t0 = Instant::now();
        let mut aim = Aim::default();
        aim.on_row((800.0, 576.0));
        assert!(aim.hold((780.0, 550.0), Some("opus"), FLYOUT, Side::Left, t0));
        assert_eq!(aim.due(), Some(t0 + GRACE), "one wake, at the deadline");
        // A wobble in place does not push the deadline on.
        assert!(aim.hold((781.0, 551.0), Some("opus"), FLYOUT, Side::Left, t0 + Duration::from_millis(100)));
        assert_eq!(aim.due(), Some(t0 + GRACE));
        assert_eq!(aim.settle(t0 + GRACE - Duration::from_millis(1)), None);
        assert_eq!(aim.settle(t0 + GRACE), Some("opus"));
        assert_eq!(aim.due(), None, "over: nothing more to wake for");
        assert!(!aim.hold((779.0, 549.0), Some("opus"), FLYOUT, Side::Left, t0 + GRACE), "the grace ended with it");
    }

    #[test]
    fn leaving_the_triangle_switches_at_once() {
        let t0 = Instant::now();
        let mut aim = Aim::default();
        aim.on_row((800.0, 576.0));
        assert!(aim.hold((780.0, 550.0), Some("opus"), FLYOUT, Side::Left, t0));
        assert!(!aim.hold((800.0, 480.0), Some("sonnet"), FLYOUT, Side::Left, t0), "straight up: the row is meant");
        assert_eq!(aim.due(), None);
        let mut idle: Aim<&str> = Aim::default();
        assert!(!idle.hold((780.0, 550.0), Some("opus"), FLYOUT, Side::Left, t0), "never on the row: no grace");
    }
}
