// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Each window halves the room the next ones are left: awesome's
//! `spiral.dwindle` and Hyprland's dwindle (bspwm's binary split), where
//! each split goes across the longer side so the parts stay near square;
//! and dwm's `fibonacci` spiral, where the splits turn right, down, left
//! and up round the middle. The first split takes the workspace's ratio,
//! the rest halve. Where the room gets too small for another split, the
//! windows left share it in a row.

use super::span::{gap_in, row, two, Axis};
use super::{Adjust, Layout, LayoutConfig, Params, Reads};
use crate::Rect;

/// Splits across the longer side, each window at the start of its split.
#[derive(Debug, Clone, Copy)]
pub struct Dwindle;

/// Splits turning round: left, top, right, bottom (from the top when upright).
#[derive(Debug, Clone, Copy)]
pub struct Spiral;

/// The `i`-th split of `rest`: its side, and whether the window takes the
/// start of it (left or top) or the end.
type Turn = fn(i: usize, first: Axis, rest: Rect) -> (Axis, bool);

fn dwindle_turn(_: usize, _: Axis, rest: Rect) -> (Axis, bool) {
    // A square room is cut top and bottom, as Hyprland does.
    (if rest.w > rest.h { Axis::X } else { Axis::Y }, true)
}

fn spiral_turn(i: usize, first: Axis, _: Rect) -> (Axis, bool) {
    let phase = (i + if first == Axis::X { 0 } else { 1 }) % 4;
    (if phase.is_multiple_of(2) { Axis::X } else { Axis::Y }, phase < 2)
}

fn arrange(cfg: &LayoutConfig, p: &Params, n: usize, turn: Turn) -> Vec<Rect> {
    let a = cfg.work_area;
    let first = Axis::longer(a);
    let mut rest = a;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let left = n - i;
        if left == 1 {
            out.push(rest);
            break;
        }
        let (axis, start) = turn(i, first, rest);
        let min = match axis {
            Axis::X => cfg.min_size.0,
            Axis::Y => cfg.min_size.1,
        };
        if axis.of(rest).1 < 2.0 * min {
            out.extend(row(rest, Axis::longer(rest), left, cfg.gap));
            break;
        }
        let ratio = if i == 0 { p.ratio } else { 0.5 };
        let [s, e] = two(axis.of(rest), if start { ratio } else { 1.0 - ratio }, cfg.gap);
        let (mine, next) = if start { (s, e) } else { (e, s) };
        out.push(axis.rect(rest, mine));
        rest = axis.rect(rest, next);
    }
    out
}

/// The first split's border follows window 0's inner edge, or the edge
/// of a later window that lies on it.
fn resize(cfg: &LayoutConfig, p: &mut Params, n: usize, index: usize, to: Rect, turn: Turn) -> bool {
    let a = cfg.work_area;
    if n < 2 || index >= n {
        return false;
    }
    let (axis, _) = turn(0, Axis::longer(a), a);
    let (start, len) = axis.of(a);
    let g = gap_in(len, cfg.gap);
    let cur = arrange(cfg, p, n, turn);
    let (b, bl) = axis.of(cur[0]);
    let border = b + bl;
    let ((cs, cl), (ts, tl)) = (axis.of(cur[index]), axis.of(to));
    let at = if index == 0 {
        if (ts + tl - cs - cl).abs() < 0.5 {
            return false;
        }
        ts + tl
    } else {
        if (cs - border - g).abs() >= 0.5 || (ts - cs).abs() < 0.5 {
            return false;
        }
        ts - g
    };
    p.adjust(Adjust::SetRatio((at - start) / (len - g)));
    true
}

impl Layout for Dwindle {
    fn id(&self) -> &'static str {
        "dwindle"
    }

    fn title(&self) -> &'static str {
        "Деление пополам"
    }

    fn arrange(&self, cfg: &LayoutConfig, p: &Params, n: usize) -> Vec<Rect> {
        arrange(cfg, p, n, dwindle_turn)
    }

    fn reads(&self) -> Reads {
        Reads::RATIO
    }

    fn resize(&self, cfg: &LayoutConfig, p: &mut Params, n: usize, index: usize, to: Rect) -> bool {
        resize(cfg, p, n, index, to, dwindle_turn)
    }
}

impl Layout for Spiral {
    fn id(&self) -> &'static str {
        "spiral"
    }

    fn title(&self) -> &'static str {
        "Спираль"
    }

    fn arrange(&self, cfg: &LayoutConfig, p: &Params, n: usize) -> Vec<Rect> {
        arrange(cfg, p, n, spiral_turn)
    }

    fn reads(&self) -> Reads {
        Reads::RATIO
    }

    fn resize(&self, cfg: &LayoutConfig, p: &mut Params, n: usize, index: usize, to: Rect) -> bool {
        resize(cfg, p, n, index, to, spiral_turn)
    }
}

#[cfg(test)]
mod tests {
    use super::super::props::{self, cfg_of};
    use super::*;

    const HALF: Params = Params { masters: 1, ratio: 0.5 };

    #[test]
    fn dwindle_holds_its_properties() {
        props::check(&Dwindle, false);
    }

    #[test]
    fn spiral_holds_its_properties() {
        props::check(&Spiral, false);
    }

    #[test]
    fn dwindle_splits_the_longer_side_each_time() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1600.0, 800.0), 0.0);
        let r = Dwindle.arrange(&c, &HALF, 4);
        assert_eq!(r[0], Rect::new(0.0, 0.0, 800.0, 800.0));
        assert_eq!(r[1], Rect::new(800.0, 0.0, 800.0, 400.0), "the square rest is cut across x first, then the wider half in y");
        assert_eq!(r[2], Rect::new(800.0, 400.0, 400.0, 400.0));
        assert_eq!(r[3], Rect::new(1200.0, 400.0, 400.0, 400.0));
    }

    #[test]
    fn spiral_turns_round_the_middle() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1600.0, 800.0), 0.0);
        let r = Spiral.arrange(&c, &HALF, 5);
        assert_eq!(r[0], Rect::new(0.0, 0.0, 800.0, 800.0), "left");
        assert_eq!(r[1], Rect::new(800.0, 0.0, 800.0, 400.0), "top");
        assert_eq!(r[2], Rect::new(1200.0, 400.0, 400.0, 400.0), "right");
        assert_eq!(r[3], Rect::new(800.0, 600.0, 400.0, 200.0), "bottom");
        assert_eq!(r[4], Rect::new(800.0, 400.0, 400.0, 200.0), "the last one takes what is left");
    }

    #[test]
    fn crowded_rooms_are_shared_in_a_row() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1600.0, 800.0), 10.0);
        let r = Dwindle.arrange(&c, &HALF, 50);
        assert_eq!(r.len(), 50);
        assert!(r.iter().all(|f| f.w > 1.0 && f.h > 1.0), "{r:?}");
    }

    #[test]
    fn the_first_border_follows_a_drag() {
        let c = cfg_of(Rect::new(0.0, 0.0, 1610.0, 800.0), 10.0);
        let mut p = HALF;
        let r = Dwindle.arrange(&c, &p, 3);
        assert!(Dwindle.resize(&c, &mut p, 3, 0, Rect { w: 960.0, ..r[0] }));
        assert!((p.ratio - 0.6).abs() < 1e-4, "{p:?}");
        let r = Dwindle.arrange(&c, &p, 3);
        assert!(Dwindle.resize(&c, &mut p, 3, 2, Rect { x: r[2].x - 160.0, w: r[2].w + 160.0, ..r[2] }), "the third window's left edge is on it too");
        assert!((p.ratio - 0.5).abs() < 1e-4, "{p:?}");
        let r = Dwindle.arrange(&c, &p, 3);
        assert!(!Dwindle.resize(&c, &mut p, 3, 1, Rect { h: r[1].h + 30.0, ..r[1] }), "later borders halve");
    }
}
