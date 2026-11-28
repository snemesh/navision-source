// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What every layout must hold, checked over a sweep of monitors (1080p,
//! 4K at scale 2, 1440p at 1.5, ultrawide, upright, small), parameters and
//! window counts up to a crowd: the right number of frames, all inside the
//! work area with a size, none overlapping (but where a layout stacks
//! windows on purpose), the gap between neighbours, the minimum window
//! size while it fits, most of the area used, the same answer twice, a
//! border drag that keeps all of that, and windows' own minimums: no tile
//! smaller than its window allows, those that cannot fit going aside.

use super::{Layout, LayoutConfig, Params};
use crate::Rect;

const EPS: f32 = 0.01;

pub fn cfg_of(work_area: Rect, gap: f32) -> LayoutConfig {
    LayoutConfig { work_area, screen: work_area, gap, min_size: (320.0, 200.0) }
}

/// Work areas of real monitors in logical pixels, after the top bar and
/// dock, and whether a few windows fit at their minimum size.
fn monitors() -> Vec<(&'static str, Rect, bool)> {
    vec![
        ("1080p", Rect::new(12.0, 50.0, 1896.0, 934.0), true),
        ("4K at 2", Rect::new(12.0, 50.0, 1896.0, 934.0), true),
        ("1440p at 1.5", Rect::new(12.0, 50.0, 1682.67, 814.0), true),
        ("ultrawide", Rect::new(12.0, 50.0, 3416.0, 1294.0), true),
        ("upright", Rect::new(1932.0, 50.0, 1056.0, 1774.0), true),
        ("small", Rect::new(0.0, 32.0, 800.0, 500.0), false),
        ("offset second monitor", Rect::new(-2548.0, -300.0, 2536.0, 1294.0), true),
    ]
}

fn params() -> Vec<Params> {
    let mut out = vec![Params::default()];
    for masters in [0, 2, 5] {
        for ratio in [0.1, 0.5, 0.9] {
            out.push(Params { masters, ratio });
        }
    }
    out
}

/// How far apart `a` and `b` are; negative when they overlap.
fn apart(a: Rect, b: Rect) -> f32 {
    let dx = (b.x - (a.x + a.w)).max(a.x - (b.x + b.w));
    let dy = (b.y - (a.y + a.h)).max(a.y - (b.y + b.h));
    dx.max(dy)
}

fn inside(f: Rect, a: Rect) -> bool {
    f.x >= a.x - EPS && f.y >= a.y - EPS && f.x + f.w <= a.x + a.w + EPS && f.y + f.h <= a.y + a.h + EPS
}

/// Every property for `layout`; `stacks` lets its frames overlap.
pub fn check(layout: &dyn Layout, stacks: bool) {
    let counts: Vec<usize> = (0..=24).chain([40, 64, 200]).collect();
    for (name, area, roomy) in monitors() {
        for gap in [0.0, 10.0, 24.0] {
            let cfg = cfg_of(area, gap);
            for p in params() {
                for &n in &counts {
                    let r = layout.arrange(&cfg, &p, n);
                    let at = format!("{} on {name}, gap {gap}, {p:?}, {n} windows", layout.id());
                    assert_eq!(r.len(), n, "{at}");
                    assert_eq!(r, layout.arrange(&cfg, &p, n), "{at}: the same twice");
                    for f in &r {
                        assert!(f.x.is_finite() && f.y.is_finite() && f.w > 0.0 && f.h > 0.0, "{at}: {f:?}");
                        assert!(inside(*f, area), "{at}: {f:?} outside {area:?}");
                    }
                    if stacks || n < 2 {
                        continue;
                    }
                    let few = n <= 12;
                    for (i, a) in r.iter().enumerate() {
                        for b in &r[i + 1..] {
                            let d = apart(*a, *b);
                            assert!(d >= -EPS, "{at}: {a:?} overlaps {b:?}");
                            if few {
                                assert!(d >= gap - EPS, "{at}: {a:?} and {b:?} are {d} apart");
                            }
                        }
                    }
                    // Unless the gaps alone take a good part of the room.
                    if few && gap * n as f32 <= 0.25 * area.w.min(area.h) {
                        let used: f32 = r.iter().map(|f| f.w * f.h).sum();
                        assert!(used >= 0.6 * area.w * area.h, "{at}: only {used} of the area used");
                    }
                    if roomy && n <= 3 && p == Params::default() {
                        for f in &r {
                            assert!(f.w >= cfg.min_size.0 - EPS && f.h >= cfg.min_size.1 - EPS, "{at}: {f:?} under the minimum size");
                        }
                    }
                }
            }
        }
    }
    drags(layout);
    minimums(layout);
}

/// Windows with minimums of their own, a few to a crowd, of every size up
/// to larger than the monitor: after [`super::settle`] every tile kept is
/// at least its window's minimum, and settling again changes nothing.
fn minimums(layout: &dyn Layout) {
    // A small LCG: the same windows every run.
    let mut seed: u32 = 0x9e37_79b9;
    let mut next = |most: f32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 * most
    };
    for (name, area, _) in monitors() {
        let cfg = cfg_of(area, 10.0);
        for p in params() {
            for n in [1, 2, 3, 4, 5, 7, 9] {
                for _ in 0..4 {
                    let mins: Vec<(f32, f32)> = (0..n).map(|_| (next(area.w * 0.8), next(area.h * 0.8))).collect();
                    let t = super::Tiles { layout, params: &p, cfg: &cfg, mins: &mins };
                    let focus = Some(n - 1);
                    let aside = super::settle(&t, &[], focus);
                    let at = format!("{} on {name}, {p:?}, mins {mins:?}, aside {aside:?}", layout.id());
                    for (i, f) in t.frames(&aside).iter().enumerate() {
                        if let Some(f) = f {
                            assert!(f.w >= mins[i].0 - 0.5 && f.h >= mins[i].1 - 0.5, "{at}: tile {i} {f:?}");
                            assert!(inside(*f, area), "{at}: tile {i} {f:?} outside");
                        }
                    }
                    assert_eq!(super::settle(&t, &aside, Some(0)), aside, "{at}: settled stays settled");
                }
            }
        }
    }
}

/// Every edge of every tile dragged both ways: a layout that follows it
/// keeps its parameters in range and its frames inside and apart.
fn drags(layout: &dyn Layout) {
    for (name, area, _) in monitors() {
        let cfg = cfg_of(area, 10.0);
        for n in 1..=7 {
            for i in 0..n {
                for d in [-120.0, -7.0, 7.0, 120.0] {
                    for edge in 0..4 {
                        let mut p = Params::default();
                        let f = layout.arrange(&cfg, &p, n)[i];
                        let to = match edge {
                            0 => Rect { x: f.x + d, w: f.w - d, ..f },
                            1 => Rect { w: f.w + d, ..f },
                            2 => Rect { y: f.y + d, h: f.h - d, ..f },
                            _ => Rect { h: f.h + d, ..f },
                        };
                        let at = format!("{} on {name}: tile {i} of {n}, edge {edge} by {d}", layout.id());
                        if !layout.resize(&cfg, &mut p, n, i, to) {
                            assert_eq!(p, Params::default(), "{at}: refused, yet changed");
                            continue;
                        }
                        assert_eq!(p, p.clamped(), "{at}");
                        let r = layout.arrange(&cfg, &p, n);
                        assert!(r.iter().all(|f| inside(*f, area) && f.w > 0.0 && f.h > 0.0), "{at}: {r:?}");
                        let g = r[i];
                        let moved = (g.x - f.x).abs() + (g.y - f.y).abs() + (g.w - f.w).abs() + (g.h - f.h).abs();
                        let ratio_limit = p.ratio == Params::RATIO.0 || p.ratio == Params::RATIO.1;
                        assert!(moved > EPS || ratio_limit, "{at}: followed, yet the tile stayed");
                    }
                }
            }
        }
    }
}
