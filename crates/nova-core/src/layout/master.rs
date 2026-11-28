// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A master area and a stack: dwm's `tile` (xmonad's Tall, Hyprland's
//! master layout, Amethyst's Tall) and, for wide monitors, dwm's
//! `centeredmaster` (xmonad's ThreeColMid, Amethyst's Middle-wide). On a
//! monitor turned upright both put the master on top and the stack under
//! it, as dwm's `bstack` does, so tiles stay wider than they are tall.

use super::span::{gap_in, row, two, Axis};
use super::{Adjust, Layout, LayoutConfig, Params, Reads};
use crate::Rect;

/// Masters in a column at the left (on top when upright), the rest stacked
/// beside them.
#[derive(Debug, Clone, Copy)]
pub struct MasterStack;

impl Layout for MasterStack {
    fn id(&self) -> &'static str {
        "master"
    }

    fn title(&self) -> &'static str {
        "Мастер и стопка"
    }

    fn arrange(&self, cfg: &LayoutConfig, p: &Params, n: usize) -> Vec<Rect> {
        tall(cfg.work_area, cfg.gap, p, n)
    }

    fn reads(&self) -> Reads {
        Reads::BOTH
    }

    /// The border between the master area and the stack follows the
    /// master's inner edge or the stack's.
    fn resize(&self, cfg: &LayoutConfig, p: &mut Params, n: usize, index: usize, to: Rect) -> bool {
        let a = cfg.work_area;
        let m = p.masters.min(n);
        if m == 0 || m >= n || index >= n {
            return false;
        }
        let main = Axis::longer(a);
        let cur = tall(a, cfg.gap, p, n)[index];
        let ((cs, cl), (ts, tl)) = (main.of(cur), main.of(to));
        let (start, len) = main.of(a);
        let g = gap_in(len, cfg.gap);
        let border = if index < m {
            if (ts + tl - cs - cl).abs() < 0.5 {
                return false;
            }
            ts + tl
        } else {
            if (ts - cs).abs() < 0.5 {
                return false;
            }
            ts - g
        };
        p.adjust(Adjust::SetRatio((border - start) / (len - g)));
        true
    }
}

/// [`MasterStack`]'s frames.
pub(super) fn tall(a: Rect, gap: f32, p: &Params, n: usize) -> Vec<Rect> {
    let main = Axis::longer(a);
    let cross = main.other();
    let m = p.masters.min(n);
    if m == 0 || m == n {
        return row(a, cross, n, gap);
    }
    let [mp, sp] = two(main.of(a), p.ratio, gap);
    let mut out = row(main.rect(a, mp), cross, m, gap);
    out.extend(row(main.rect(a, sp), cross, n - m, gap));
    out
}

/// The masters in the middle, the stack shared between a column at each
/// side: the first stacked window to the right, the next to the left and
/// so on. With fewer than two stacked windows, or upright, it is
/// [`MasterStack`].
#[derive(Debug, Clone, Copy)]
pub struct Centered;

/// The three columns of [`Centered`]: left, middle, right.
fn columns(a: Rect, gap: f32, ratio: f32) -> [Rect; 3] {
    let g = if a.w - 2.0 * gap >= 3.0 { gap } else { 0.0 };
    let inner = a.w - 2.0 * g;
    let mw = inner * ratio;
    let side = (inner - mw) / 2.0;
    [
        Rect::new(a.x, a.y, side, a.h),
        Rect::new(a.x + side + g, a.y, mw, a.h),
        Rect::new(a.x + side + g + mw + g, a.y, a.w - side - mw - 2.0 * g, a.h),
    ]
}

impl Centered {
    /// It has three columns (else it lays out as [`MasterStack`]).
    fn three(a: Rect, p: &Params, n: usize) -> bool {
        let m = p.masters.min(n);
        Axis::longer(a) == Axis::X && m > 0 && n - m >= 2
    }
}

impl Layout for Centered {
    fn id(&self) -> &'static str {
        "centered"
    }

    fn title(&self) -> &'static str {
        "Мастер по центру"
    }

    fn arrange(&self, cfg: &LayoutConfig, p: &Params, n: usize) -> Vec<Rect> {
        let a = cfg.work_area;
        if !Self::three(a, p, n) {
            return tall(a, cfg.gap, p, n);
        }
        let m = p.masters.min(n);
        let s = n - m;
        let [left, middle, right] = columns(a, cfg.gap, p.ratio);
        let rights = row(right, Axis::Y, s.div_ceil(2), cfg.gap);
        let lefts = row(left, Axis::Y, s / 2, cfg.gap);
        let mut out = row(middle, Axis::Y, m, cfg.gap);
        out.extend((0..s).map(|k| if k % 2 == 0 { rights[k / 2] } else { lefts[k / 2] }));
        out
    }

    fn reads(&self) -> Reads {
        Reads::BOTH
    }

    /// The middle column grows or shrinks about the middle of the work
    /// area as either of its borders is dragged.
    fn resize(&self, cfg: &LayoutConfig, p: &mut Params, n: usize, index: usize, to: Rect) -> bool {
        let a = cfg.work_area;
        if !Self::three(a, p, n) {
            return MasterStack.resize(cfg, p, n, index, to);
        }
        let Some(cur) = self.arrange(cfg, p, n).get(index).copied() else { return false };
        let g = if a.w - 2.0 * cfg.gap >= 3.0 { cfg.gap } else { 0.0 };
        let inner = a.w - 2.0 * g;
        let mid = a.x + a.w / 2.0;
        let moved = |x: f32, was: f32| (x - was).abs() >= 0.5;
        let middle = if index < p.masters.min(n) {
            if moved(to.x, cur.x) {
                2.0 * (mid - to.x)
            } else if moved(to.x + to.w, cur.x + cur.w) {
                2.0 * (to.x + to.w - mid)
            } else {
                return false;
            }
        } else if cur.x > mid {
            // The right column: its left edge.
            if !moved(to.x, cur.x) {
                return false;
            }
            inner - 2.0 * (a.x + a.w - to.x)
        } else {
            if !moved(to.x + to.w, cur.x + cur.w) {
                return false;
            }
            inner - 2.0 * (to.x + to.w - a.x)
        };
        p.adjust(Adjust::SetRatio(middle / inner));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::props::{self, cfg_of};
    use super::*;

    #[test]
    fn master_stack_holds_its_properties() {
        props::check(&MasterStack, false);
    }

    #[test]
    fn centered_master_holds_its_properties() {
        props::check(&Centered, false);
    }

    #[test]
    fn the_master_takes_its_share_and_the_stack_the_rest() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1010.0, 600.0), 10.0);
        let r = MasterStack.arrange(&c, &Params { masters: 1, ratio: 0.6 }, 3);
        assert_eq!(r[0], Rect::new(0.0, 0.0, 600.0, 600.0));
        assert_eq!(r[1], Rect::new(610.0, 0.0, 400.0, 295.0));
        assert_eq!(r[2], Rect::new(610.0, 305.0, 400.0, 295.0));
        let two = MasterStack.arrange(&c, &Params { masters: 2, ratio: 0.6 }, 3);
        assert_eq!((two[0].h, two[1].y, two[2].h), (295.0, 305.0, 600.0), "two masters share the left column");
        let none = MasterStack.arrange(&c, &Params { masters: 0, ratio: 0.6 }, 2);
        assert_eq!(none[0].w, 1010.0, "no master: the stack takes the width");
    }

    #[test]
    fn upright_the_master_is_on_top() {
        let c = cfg_of(Rect::new(0.0, 0.0, 600.0, 1010.0), 10.0);
        let r = MasterStack.arrange(&c, &Params { masters: 1, ratio: 0.6 }, 3);
        assert_eq!(r[0], Rect::new(0.0, 0.0, 600.0, 600.0));
        assert_eq!(r[1], Rect::new(0.0, 610.0, 295.0, 400.0));
    }

    #[test]
    fn dragging_the_border_sets_the_share() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1010.0, 600.0), 10.0);
        let mut p = Params { masters: 1, ratio: 0.5 };
        let r = MasterStack.arrange(&c, &p, 3);
        assert!(MasterStack.resize(&c, &mut p, 3, 0, Rect { w: 700.0, ..r[0] }));
        assert!((p.ratio - 0.7).abs() < 1e-4, "{p:?}");
        let r = MasterStack.arrange(&c, &p, 3);
        assert!((r[1].x - 710.0).abs() < 1e-3, "the stack follows: {:?}", r[1]);
        assert!(MasterStack.resize(&c, &mut p, 3, 2, Rect { x: 410.0, w: 600.0, ..r[2] }));
        assert!((p.ratio - 0.4).abs() < 1e-4, "from the stack's side too: {p:?}");
        let r = MasterStack.arrange(&c, &p, 3);
        assert!(!MasterStack.resize(&c, &mut p, 3, 1, Rect { h: 100.0, ..r[1] }), "between stacked tiles there is no border to drag");
        assert!(!MasterStack.resize(&c, &mut p, 1, 0, c.work_area), "one window has no border");
    }

    #[test]
    fn centered_puts_the_master_in_the_middle_and_alternates_sides() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1020.0, 600.0), 10.0);
        let p = Params { masters: 1, ratio: 0.5 };
        let r = Centered.arrange(&c, &p, 4);
        assert_eq!(r[0], Rect::new(260.0, 0.0, 500.0, 600.0));
        assert!(r[1].x > r[0].x && r[2].x < r[0].x && r[3].x > r[0].x, "right, left, right: {r:?}");
        assert_eq!(r[2], Rect::new(0.0, 0.0, 250.0, 600.0));
        assert_eq!(Centered.arrange(&c, &p, 2), MasterStack.arrange(&c, &p, 2), "with one stacked window it is the master and stack");
    }

    #[test]
    fn centered_grows_about_the_middle() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1020.0, 600.0), 10.0);
        let mut p = Params { masters: 1, ratio: 0.5 };
        let r = Centered.arrange(&c, &p, 3);
        assert!(Centered.resize(&c, &mut p, 3, 0, Rect { x: 160.0, w: 700.0, ..r[0] }));
        assert!((p.ratio - 0.7).abs() < 1e-4, "{p:?}");
        let r = Centered.arrange(&c, &p, 3);
        assert!(((r[0].x + r[0].w / 2.0) - 510.0).abs() < 1e-3);
        assert!(Centered.resize(&c, &mut p, 3, 2, Rect { w: r[2].w + 50.0, ..r[2] }), "the left column's right edge");
        assert!((p.ratio - 0.6).abs() < 1e-4, "{p:?}");
    }
}
