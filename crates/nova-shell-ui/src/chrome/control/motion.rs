// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The control centre in motion, after the kit's «Как работают анимации»:
//! the shape grows out of the top bar's right pill on the MORPH spring and
//! goes back on EXIT; its content comes in a queue once the shape is there
//! and goes first; a sheet grows from its tile, the width leading and the
//! height 60 ms behind; the keyboard ring moves on FOCUS. Shapes move on
//! springs ([`Role::PANEL_OPEN`], [`Role::PANEL_CLOSE`],
//! [`Role::SELECTION`]), opacity on timed curves; a shape turned back on
//! its way (closed as it opens, opened as it closes) goes on from where it
//! is at the speed it has. With less motion nothing grows: the panel
//! dissolves in and out where it stands. Pure: the compositor steps it on
//! the frame clock and draws its [`ControlPose`].

use super::*;
use nova_anim::{Animated, AnimatedRect, CubicBezier, Fade, Role, Tween};

/// The kit's curves: `OUT` brings things in, `IN` takes them away.
const OUT: CubicBezier = CubicBezier::ENTER;
const IN: CubicBezier = CubicBezier::LEAVE;
/// The battery bars grow with a little overshoot.
const GROW: CubicBezier = CubicBezier { x1: 0.2, y1: 0.9, x2: 0.3, y2: 1.15 };

/// Open: each group of tiles fades in over 240 ms, 6 px up, after its delay.
const ENTER: f32 = 0.24;
const ENTER_RISE: f32 = 6.0;
/// The left column, the right one, Помощник (s).
const DELAY_LEFT: f32 = 0.08;
const DELAY_RIGHT: f32 = 0.14;
const DELAY_NOVA: f32 = 0.26;
/// The round buttons one by one, from 85 %, over 260 ms.
const ROUND: f32 = 0.26;
const ROUND_DELAY: f32 = 0.2;
const ROUND_STEP: f32 = 0.04;
const ROUND_FROM: f32 = 0.85;
/// Close: the content goes in 90 ms, the panel 120 ms after half the exit (150 ms).
const LEAVE: f32 = 0.09;
const FADE: f32 = 0.12;
const FADE_DELAY: f32 = 0.15;
/// A sheet: its height 60 ms behind, its ground .35 → 1 in 220 ms, its rows
/// after 120 ms over 200; going, rows 90 ms, ground → .3 from 60 ms over 200.
const SHEET_HEIGHT_DELAY: f32 = 0.06;
const SHEET_GROUND: f32 = 0.22;
const SHEET_ROWS: f32 = 0.2;
const SHEET_ROWS_DELAY: f32 = 0.12;
const SHEET_GROUND_OUT: f32 = 0.2;
const SHEET_GROUND_OUT_DELAY: f32 = 0.06;
/// The tiles under a sheet dim over 250 ms (`transition: opacity 250ms ease`).
const DIM: f32 = 0.25;
pub(super) const DIMMED: f32 = 0.35;
/// The battery bars: 320 ms each, 25 ms apart after 200; the profiles at 420.
const BARS: f32 = 0.32;
const BARS_DELAY: f32 = 0.2;
const BARS_STEP: f32 = 0.025;
const PROFILES: f32 = 0.26;
const PROFILES_DELAY: f32 = 0.42;
/// The ring comes in over 120 ms.
const RING_IN: f32 = 0.12;

/// `curve` over `secs` after `delay`, at `t` seconds: 0 → 1.
fn eased(t: f32, delay: f32, secs: f32, curve: CubicBezier) -> f32 {
    curve.at(((t - delay) / secs).clamp(0.0, 1.0))
}

/// How a part comes in: its opacity and how far below its place it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Entrance {
    pub alpha: f32,
    pub dy: f32,
    /// Its size against its own (round buttons grow from 85 %).
    pub scale: f32,
}

impl Entrance {
    pub const REST: Entrance = Entrance { alpha: 1.0, dy: 0.0, scale: 1.0 };
}

/// The sheet as it is drawn now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SheetPose {
    pub kind: ControlSheet,
    pub rect: RectF,
    pub radius: f32,
    /// The sheet's ground and its rows.
    pub ground: f32,
    pub rows: f32,
    /// The battery bars (0 → 1 each) and the profiles' entrance.
    pub bars: [f32; 12],
    pub profiles: Entrance,
    /// It is going away: it takes no clicks.
    pub leaving: bool,
}

/// The control centre as it is drawn now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ControlPose {
    pub panel: RectF,
    pub radius: f32,
    /// The whole panel's opacity (it fades last when closing).
    pub alpha: f32,
    /// Each tile's entrance, by [`ControlTile::ALL`]'s order.
    pub tiles: [Entrance; 5],
    pub rounds: [Entrance; 4],
    /// The tiles under a sheet: 1 → [`DIMMED`]; the sheet's own tile alone fades out.
    pub dim: f32,
    pub own_tile: f32,
    pub sheet: Option<SheetPose>,
    pub ring: Option<(RectF, f32, f32)>,
    /// Closing: nothing takes clicks.
    pub closing: bool,
}

struct SheetMotion {
    kind: ControlSheet,
    /// The tile it grows from and the place it grows to.
    tile: RectF,
    to: RectF,
    xyw: AnimatedRect,
    h: Animated,
    radius: Animated,
    t: f32,
    open: bool,
}

/// The control centre's motion, stepped by the frame clock.
pub struct ControlMotion {
    shape: AnimatedRect,
    radius: Animated,
    t: f32,
    open: bool,
    sheet: Option<SheetMotion>,
    ring: Option<(AnimatedRect, Animated, f32)>,
    /// With less motion: the whole panel's opacity dissolving, in place of
    /// the shape growing and the content's queue.
    dissolve: Option<Tween>,
}

impl ControlMotion {
    /// Opening: the shape starts as the `pill` and grows to the `panel`.
    pub fn opening(pill: RectF, panel: RectF) -> Self {
        let mut shape = AnimatedRect::new(pill, Role::PANEL_OPEN.spring);
        shape.set_target(panel);
        let mut radius = Animated::new(pill.h / 2.0, Role::PANEL_OPEN.spring);
        radius.set_target(cc::RADIUS);
        Self { shape, radius, t: 0.0, open: true, sheet: None, ring: None, dissolve: None }
    }

    /// Open and at rest at `panel`, everything in.
    pub fn rest(panel: RectF) -> Self {
        let spring = Role::PANEL_OPEN.spring;
        Self { shape: AnimatedRect::new(panel, spring), radius: Animated::new(cc::RADIUS, spring), t: 10.0, open: true, sheet: None, ring: None, dissolve: None }
    }

    /// At rest at `panel`, dissolving in (less motion).
    pub fn still(panel: RectF) -> Self {
        let mut alpha = Tween::new(0.0);
        Fade::DISSOLVE.run(&mut alpha, 1.0);
        Self { dissolve: Some(alpha), ..Self::rest(panel) }
    }

    /// Opened again on its way back into the pill: it grows to `panel`
    /// from where it is, at the speed it has, and its content comes in
    /// again in its queue.
    pub fn reopen(&mut self, panel: RectF) {
        if self.open {
            return;
        }
        if let Some(alpha) = &mut self.dissolve {
            Fade::DISSOLVE.run(alpha, 1.0);
            self.open = true;
            return;
        }
        self.open = true;
        self.t = 0.0;
        self.shape.set_spring(Role::PANEL_OPEN.spring);
        self.shape.set_target(panel);
        self.radius.set_spring(Role::PANEL_OPEN.spring);
        self.radius.set_target(cc::RADIUS);
    }

    /// Closing: back into the `pill` without overshoot, from where it is
    /// at the speed it has; dissolving where it stands with less motion.
    pub fn close(&mut self, pill: RectF) {
        self.open = false;
        if let Some(s) = &mut self.sheet {
            s.open = false;
        }
        if let Some(alpha) = &mut self.dissolve {
            Fade::DISSOLVE.run(alpha, 0.0);
            return;
        }
        self.t = 0.0;
        self.shape.set_spring(Role::PANEL_CLOSE.spring);
        self.shape.set_target(pill);
        self.radius.set_spring(Role::PANEL_CLOSE.spring);
        self.radius.set_target(pill.h / 2.0);
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Closed, back in the pill and faded away: the compositor lets it go.
    pub fn finished(&self) -> bool {
        match &self.dissolve {
            Some(alpha) => !self.open && alpha.is_settled(),
            None => !self.open && self.t >= FADE_DELAY + FADE,
        }
    }

    /// A sheet grows from `tile` to `to`.
    pub fn open_sheet(&mut self, kind: ControlSheet, tile: RectF, to: RectF) {
        let spring = Role::PANEL_OPEN.spring;
        let mut xyw = AnimatedRect::new(RectF::new(tile.x, tile.y, tile.w, 0.0), spring);
        xyw.set_target(RectF::new(to.x, to.y, to.w, 0.0));
        let mut radius = Animated::new(cc::TILE_RADIUS, spring);
        radius.set_target(22.0);
        self.sheet = Some(SheetMotion { kind, tile, to, xyw, h: Animated::new(tile.h, spring), radius, t: 0.0, open: true });
    }

    /// The open sheet turns into another of its tile's (Звук's «Выход» and
    /// «Вход»): it keeps its place and grows to the new rows' height
    /// ([`Self::sheet_to`]). `false`: no such sheet is open.
    pub fn switch_sheet(&mut self, kind: ControlSheet) -> bool {
        match self.sheet.as_mut().filter(|s| s.open && s.kind.tile() == kind.tile()) {
            Some(s) => {
                s.kind = kind;
                true
            }
            None => false,
        }
    }

    /// The sheet goes back into its tile.
    pub fn close_sheet(&mut self) {
        if let Some(s) = &mut self.sheet {
            s.open = false;
            s.t = 0.0;
            let spring = Role::PANEL_CLOSE.spring;
            s.xyw.set_spring(spring);
            s.xyw.set_target(RectF::new(s.tile.x, s.tile.y, s.tile.w, 0.0));
            s.h.set_spring(spring);
            s.h.set_target(s.tile.h);
            s.radius.set_spring(spring);
            s.radius.set_target(cc::TILE_RADIUS);
        }
    }

    /// A sheet grows to a new height (its rows changed while open).
    pub fn sheet_to(&mut self, to: RectF) {
        if let Some(s) = self.sheet.as_mut().filter(|s| s.open && s.to != to) {
            s.to = to;
            if s.t >= SHEET_HEIGHT_DELAY {
                s.h.set_target(to.h);
            }
        }
    }

    /// The keyboard ring moves to `r` (rounded `radius`); a new ring fades in where it is.
    pub fn ring_to(&mut self, ring: Option<(RectF, f32)>) {
        match (ring, &mut self.ring) {
            (None, _) => self.ring = None,
            (Some((r, radius)), Some((rect, rad, _))) => {
                rect.set_target(r);
                rad.set_target(radius);
            }
            (Some((r, radius)), None) => self.ring = Some((AnimatedRect::new(r, Role::SELECTION.spring), Animated::new(radius, Role::SELECTION.spring), 0.0)),
        }
    }

    /// Advance by `dt` seconds; `true` while anything moves.
    pub fn step(&mut self, dt: f32) -> bool {
        self.t += dt;
        let mut moving = self.shape.step(dt) | self.radius.step(dt);
        if let Some(alpha) = &mut self.dissolve {
            moving |= alpha.step(dt);
        }
        // The content's queue and the closing fade are timed.
        moving |= if self.open { self.t < DELAY_NOVA + ENTER.max(ROUND_DELAY + 3.0 * ROUND_STEP + ROUND) } else { self.t < FADE_DELAY + FADE };
        if let Some(s) = &mut self.sheet {
            s.t += dt;
            if s.open && s.t >= SHEET_HEIGHT_DELAY {
                s.h.set_target(s.to.h);
            }
            moving |= s.xyw.step(dt) | s.h.step(dt) | s.radius.step(dt);
            moving |= if s.open { s.t < PROFILES_DELAY + PROFILES } else { s.t < SHEET_GROUND_OUT_DELAY + SHEET_GROUND_OUT };
        }
        if self.sheet.as_ref().is_some_and(|s| !s.open && s.t >= SHEET_GROUND_OUT_DELAY + SHEET_GROUND_OUT && s.xyw.is_settled() && s.h.is_settled()) {
            self.sheet = None;
        }
        if let Some((rect, rad, t)) = &mut self.ring {
            *t += dt;
            moving |= rect.step(dt) | rad.step(dt) | (*t < RING_IN);
        }
        moving
    }

    /// The sheet moving now, if any: open or on its way back.
    pub fn sheet_kind(&self) -> Option<ControlSheet> {
        self.sheet.as_ref().map(|s| s.kind)
    }

    pub fn pose(&self) -> ControlPose {
        let t = self.t;
        let (tiles, rounds, alpha) = if self.open {
            let enter = |delay: f32| {
                let k = eased(t, delay, ENTER, OUT);
                Entrance { alpha: k, dy: ENTER_RISE * (1.0 - k), scale: 1.0 }
            };
            let tiles = ControlTile::ALL.map(|tile| {
                enter(match tile {
                    ControlTile::Network | ControlTile::Sliders => DELAY_LEFT,
                    ControlTile::Focus | ControlTile::Buttons => DELAY_RIGHT,
                    ControlTile::Assistant => DELAY_NOVA,
                })
            });
            let rounds = std::array::from_fn(|i| {
                let k = eased(t, ROUND_DELAY + ROUND_STEP * i as f32, ROUND, OUT);
                Entrance { alpha: k, dy: 0.0, scale: ROUND_FROM + (1.0 - ROUND_FROM) * k }
            });
            (tiles, rounds, 1.0)
        } else {
            let k = 1.0 - eased(t, 0.0, LEAVE, IN);
            let all = Entrance { alpha: k, dy: 0.0, scale: 1.0 };
            ([all; 5], [all; 4], 1.0 - eased(t, FADE_DELAY, FADE, IN))
        };
        let (mut dim, mut own_tile, mut sheet) = (1.0, 1.0, None);
        if let Some(s) = &self.sheet {
            let st = s.t;
            let xyw = s.xyw.current();
            let rect = RectF::new(xyw.x, xyw.y, xyw.w, s.h.value());
            if s.open {
                dim = DIMMED + (1.0 - DIMMED) * (1.0 - eased(st, 0.0, DIM, CubicBezier::EASE));
                own_tile = 1.0 - eased(st, 0.0, LEAVE, IN);
                let bars = std::array::from_fn(|i| eased(st, BARS_DELAY + BARS_STEP * i as f32, BARS, GROW));
                let p = eased(st, PROFILES_DELAY, PROFILES, OUT);
                sheet = Some(SheetPose {
                    kind: s.kind,
                    rect,
                    radius: s.radius.value(),
                    ground: DIMMED + (1.0 - DIMMED) * eased(st, 0.0, SHEET_GROUND, OUT),
                    rows: eased(st, SHEET_ROWS_DELAY, SHEET_ROWS, OUT),
                    bars,
                    profiles: Entrance { alpha: p, dy: 10.0 * (1.0 - p), scale: 1.0 },
                    leaving: false,
                });
            } else {
                dim = DIMMED + (1.0 - DIMMED) * eased(st, 0.0, DIM, CubicBezier::EASE);
                own_tile = eased(st, SHEET_ROWS_DELAY, 0.16, OUT);
                let rows = 1.0 - eased(st, 0.0, LEAVE, IN);
                sheet = Some(SheetPose {
                    kind: s.kind,
                    rect,
                    radius: s.radius.value(),
                    ground: 1.0 - 0.7 * eased(st, SHEET_GROUND_OUT_DELAY, SHEET_GROUND_OUT, IN),
                    rows,
                    bars: [1.0; 12],
                    profiles: Entrance { alpha: rows, dy: 0.0, scale: 1.0 },
                    leaving: true,
                });
            }
        }
        let ring = self.ring.as_ref().map(|(r, rad, t)| (r.current(), rad.value(), eased(*t, 0.0, RING_IN, OUT)));
        // Less motion: all of it in place, the panel's opacity dissolving.
        let (tiles, rounds, alpha) = match &self.dissolve {
            Some(fade) => ([Entrance::REST; 5], [Entrance::REST; 4], fade.value()),
            None => (tiles, rounds, alpha),
        };
        ControlPose { panel: self.shape.current(), radius: self.radius.value(), alpha, tiles, rounds, dim, own_tile, sheet, ring, closing: !self.open }
    }
}

/// How much of `inner` may show inside the growing `outer`: nothing until
/// nine tenths of it is inside, all of it once it all is. Without a clip,
/// that is how the shape's edge uncovers it (the kit's `overflow: hidden`)
/// and nothing sticks out past the edge.
pub fn coverage(inner: RectF, outer: RectF) -> f32 {
    let w = (inner.x + inner.w).min(outer.x + outer.w) - inner.x.max(outer.x);
    let h = (inner.y + inner.h).min(outer.y + outer.h) - inner.y.max(outer.y);
    if w <= 0.0 || h <= 0.0 || inner.w <= 0.0 || inner.h <= 0.0 {
        return 0.0;
    }
    let share = (w * h / (inner.w * inner.h)).clamp(0.0, 1.0);
    let k = ((share - 0.9) / 0.1).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PILL: RectF = RectF { x: 830.0, y: 8.0, w: 238.0, h: 34.0 };
    const PANEL: RectF = RectF { x: 548.0, y: 52.0, w: 520.0, h: 324.0 };

    fn run(m: &mut ControlMotion, secs: f32) {
        let mut t = 0.0;
        while t < secs {
            m.step(1.0 / 120.0);
            t += 1.0 / 120.0;
        }
    }

    #[test]
    fn the_shape_grows_out_of_the_pill_and_the_content_follows_in_a_queue() {
        let mut m = ControlMotion::opening(PILL, PANEL);
        let p = m.pose();
        assert_eq!((p.panel, p.radius), (PILL, 17.0), "it starts as the pill");
        assert_eq!(p.tiles[0].alpha, 0.0);
        run(&mut m, 0.1);
        let p = m.pose();
        assert!(p.tiles[0].alpha > 0.0 && p.tiles[1].alpha == 0.0, "the left column first, the right at 140 ms");
        assert!(p.tiles[4].alpha == 0.0 && p.rounds[0].alpha == 0.0);
        run(&mut m, 0.25);
        let p = m.pose();
        assert!(p.rounds[0].alpha > p.rounds[3].alpha, "the round buttons one by one");
        assert!(p.rounds[3].scale < 1.0);
        run(&mut m, 1.0);
        assert!(!m.step(1.0 / 120.0), "all settles");
        let p = m.pose();
        assert_eq!((p.panel, p.radius, p.alpha), (PANEL, cc::RADIUS, 1.0));
        assert!(p.tiles.iter().chain(&p.rounds).all(|e| *e == Entrance::REST));
    }

    #[test]
    fn morph_overshoots_a_little_and_exit_not_at_all() {
        let mut m = ControlMotion::opening(PILL, PANEL);
        let mut widest = 0.0f32;
        for _ in 0..120 {
            m.step(1.0 / 120.0);
            widest = widest.max(m.pose().panel.w);
        }
        assert!(widest > PANEL.w && widest < PANEL.w * 1.08, "MORPH overshoots: {widest}");
        m.close(PILL);
        let mut narrowest = f32::MAX;
        while !m.finished() {
            m.step(1.0 / 120.0);
            narrowest = narrowest.min(m.pose().panel.w);
        }
        assert!(narrowest >= PILL.w - 0.5, "EXIT does not overshoot: {narrowest}");
    }

    #[test]
    fn closed_as_it_opens_it_turns_back_at_the_speed_it_has_and_opened_again_too() {
        let mut m = ControlMotion::opening(PILL, PANEL);
        run(&mut m, 0.06);
        let (w, v) = (m.shape.current().w, m.shape.velocity().w);
        assert!(w > PILL.w && v > 0.0, "{w} {v}");
        m.close(PILL);
        assert_eq!((m.shape.current().w, m.shape.velocity().w), (w, v), "no jump in size or speed");
        m.step(1.0 / 240.0);
        assert!(m.shape.current().w > w, "still growing a moment");
        run(&mut m, 0.08);
        let (w, v) = (m.shape.current().w, m.shape.velocity().w);
        assert!(v < 0.0, "on its way back: {v}");
        m.reopen(PANEL);
        assert!(m.is_open());
        assert_eq!((m.shape.current().w, m.shape.velocity().w), (w, v), "opened again from where it is");
        run(&mut m, 1.5);
        assert_eq!(m.pose().panel, PANEL);
    }

    #[test]
    fn with_less_motion_it_dissolves_in_and_out_where_it_stands() {
        let mut m = ControlMotion::still(PANEL);
        assert_eq!((m.pose().panel, m.pose().alpha), (PANEL, 0.0));
        run(&mut m, 0.06);
        let a = m.pose().alpha;
        assert!(a > 0.0 && a < 1.0 && m.pose().tiles[0] == Entrance::REST, "{a}");
        run(&mut m, 0.1);
        assert_eq!(m.pose().alpha, 1.0);
        m.close(PILL);
        run(&mut m, 0.06);
        assert!(!m.finished() && m.pose().panel == PANEL && m.pose().alpha < 1.0);
        run(&mut m, 0.1);
        assert!(m.finished());
    }

    #[test]
    fn closing_takes_the_content_first_then_the_panel() {
        let mut m = ControlMotion::rest(PANEL);
        m.close(PILL);
        run(&mut m, 0.1);
        let p = m.pose();
        assert!(p.closing);
        assert_eq!(p.tiles[0].alpha, 0.0, "the content is gone in 90 ms");
        assert_eq!(p.alpha, 1.0, "the panel still there");
        run(&mut m, 0.2);
        assert!(m.finished());
        assert_eq!(m.pose().alpha, 0.0);
    }

    #[test]
    fn a_sheet_leads_with_its_width_and_its_height_follows() {
        let tile = RectF::new(562.0, 66.0, 240.0, 112.0);
        let to = RectF::new(562.0, 66.0, 492.0, 226.0);
        let mut m = ControlMotion::rest(PANEL);
        m.open_sheet(ControlSheet::Wifi, tile, to);
        run(&mut m, 0.05);
        let s = m.pose().sheet.unwrap();
        assert!(s.rect.w > tile.w + 10.0, "the width is on its way");
        assert_eq!(s.rect.h, tile.h, "the height waits 60 ms");
        assert_eq!(s.rows, 0.0, "rows come at 120 ms");
        run(&mut m, 1.2);
        let p = m.pose();
        let s = p.sheet.unwrap();
        assert_eq!((s.rect, s.radius, s.ground, s.rows), (to, 22.0, 1.0, 1.0));
        assert_eq!((p.dim, p.own_tile), (DIMMED, 0.0));
        m.close_sheet();
        run(&mut m, 1.0);
        assert!(m.pose().sheet.is_none(), "back in its tile, it goes");
        assert_eq!(m.pose().dim, 1.0);
    }

    #[test]
    fn a_part_shows_once_the_shape_has_all_but_reached_it() {
        let tile = RectF::new(0.0, 0.0, 100.0, 50.0);
        assert_eq!(coverage(tile, RectF::new(-10.0, -10.0, 200.0, 200.0)), 1.0);
        assert_eq!(coverage(tile, RectF::new(50.0, 0.0, 200.0, 200.0)), 0.0, "half inside: still hidden");
        assert!((coverage(tile, RectF::new(5.0, 0.0, 200.0, 200.0)) - 0.5).abs() < 1e-5, "95 % inside: half shown");
        assert_eq!(coverage(tile, RectF::new(200.0, 0.0, 10.0, 10.0)), 0.0);
    }
}
