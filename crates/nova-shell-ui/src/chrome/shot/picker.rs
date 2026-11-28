// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The picker over the screen: the dimming around the selection and its
//! handles and size (area), the window under the pointer tinted as on a
//! Mac (window), the monitor's frame and name (screen). What it expects
//! is said on top ([`super::ask`]), the panel stands over the dock
//! ([`super::bar`]).

use super::{ask, bar, PickerView, ShotHit, ShotKind, ShotMode};
use crate::chrome::Ctx;
use crate::Measure;
use nova_anim::RectF;
use nova_core::area::{between, clamp_point, contains, moved_within, resized, AREA_MIN};
use nova_paint::{Icon, PlateStyle, TextStyle};
use nova_theme::Color;

/// Over the screen while a picker is open; outside the selection when there is one.
const DIM: Color = Color::rgba(0.03, 0.04, 0.10, 0.40);
/// Before anything is picked (⇧⊞4): just enough to tell the mode is on.
const DIM_LIGHT: Color = Color::rgba(0.03, 0.04, 0.10, 0.22);

/// The window under the pointer in window mode.
#[derive(Debug, Clone, PartialEq)]
pub struct WindowPick {
    /// Its frame, in the output's coordinates.
    pub rect: RectF,
    /// Its app's human name, and its title where that says more.
    pub name: String,
    /// The radius of its corners, so the tint follows them.
    pub radius: f32,
}

pub(super) fn picker(c: &mut Ctx, v: &PickerView, hits: &mut Vec<(RectF, ShotHit)>, m: &mut dyn Measure) {
    let (ow, oh) = c.input.output;
    let screen = RectF::new(0.0, 0.0, ow, oh);
    // The pointer belongs to the picker everywhere: a click outside the
    // panel picks, it never reaches a window.
    match v.mode {
        ShotMode::Area => match v.area {
            Some(a) => {
                dim_around(c, screen, a, DIM);
                // While the loupe says the size by the crosshair, it is not said twice.
                let px = if v.loupe.as_ref().is_some_and(|l| l.size.is_some()) { (0, 0) } else { v.area_px };
                selection(c, a, v.handles, px, m);
            }
            None => dim_around(c, screen, RectF::new(0.0, 0.0, 0.0, 0.0), if v.kind == ShotKind::Quick { DIM_LIGHT } else { DIM }),
        },
        // As on a Mac, nothing dims: the window under the pointer is tinted.
        ShotMode::Window => {
            if let Some(w) = &v.window {
                window(c, w, m);
            }
        }
        ShotMode::Screen if v.here => {
            let [_, bottom] = c.accent();
            border(c, "shot-screen", RectF::new(2.0, 2.0, ow - 4.0, oh - 4.0), 3.0, bottom);
            let z = c.input.zone;
            label(c, "shot-screen-label", (z.x + z.w / 2.0, z.y + z.h / 2.0), Icon::Monitor, v.output_name, z.w - 48.0, m);
        }
        ShotMode::Screen => dim_around(c, screen, RectF::new(0.0, 0.0, 0.0, 0.0), DIM),
    }
    if v.kind == ShotKind::Quick {
        ask::top(c, v, m);
    }
    if v.toolbar && v.kind != ShotKind::Quick {
        bar::toolbar(c, v, hits, m);
    }
}

/// The window under the pointer: a blue tint and a line that follow its
/// corners, a soft glow, and its name in the middle.
fn window(c: &mut Ctx, w: &super::WindowPick, m: &mut dyn Measure) {
    let [top, bottom] = c.accent();
    let edge = [(0.0, 0.0, 2.5, bottom), (0.0, 22.0, 0.0, bottom.with_alpha(0.35))];
    c.shadows("shot-win-edge", w.rect, w.radius, &edge);
    let tint = top.with_alpha(0.22);
    c.plate("shot-win-tint", w.rect, PlateStyle::fill(w.radius, tint, tint));
    label(c, "shot-win-label", (w.rect.x + w.rect.w / 2.0, w.rect.y + w.rect.h / 2.0), Icon::ShotWindow, &w.name, w.rect.w - 24.0, m);
}

/// `color` over all of `screen` but `hole`.
fn dim_around(c: &mut Ctx, screen: RectF, hole: RectF, color: Color) {
    let (x0, y0) = (hole.x.clamp(0.0, screen.w), hole.y.clamp(0.0, screen.h));
    let (x1, y1) = ((hole.x + hole.w).clamp(x0, screen.w), (hole.y + hole.h).clamp(y0, screen.h));
    let parts = [
        ("t", RectF::new(0.0, 0.0, screen.w, y0)),
        ("b", RectF::new(0.0, y1, screen.w, screen.h - y1)),
        ("l", RectF::new(0.0, y0, x0, y1 - y0)),
        ("r", RectF::new(x1, y0, screen.w - x1, y1 - y0)),
    ];
    for (id, r) in parts {
        if r.w > 0.0 && r.h > 0.0 {
            c.plate(format!("shot-dim-{id}"), r, PlateStyle::fill(0.0, color, color));
        }
    }
}

/// A frame of `width` inside `r`.
fn border(c: &mut Ctx, id: &str, r: RectF, width: f32, color: Color) {
    let lines = [
        RectF::new(r.x, r.y, r.w, width),
        RectF::new(r.x, r.y + r.h - width, r.w, width),
        RectF::new(r.x, r.y + width, width, (r.h - 2.0 * width).max(0.0)),
        RectF::new(r.x + r.w - width, r.y + width, width, (r.h - 2.0 * width).max(0.0)),
    ];
    for (i, l) in lines.into_iter().enumerate() {
        c.plate(format!("{id}-line{i}"), l, PlateStyle::fill(0.0, color, color));
    }
}

/// The selection: a white frame, the handles that move its edges, and its
/// size in pixels under it.
fn selection(c: &mut Ctx, a: RectF, handles: bool, (pw, ph): (i32, i32), m: &mut dyn Measure) {
    let line = Color::rgba(1.0, 1.0, 1.0, 0.95);
    let outer = RectF::new(a.x - 1.0, a.y - 1.0, a.w + 2.0, a.h + 2.0);
    border(c, "shot-sel", outer, 1.5, line);
    if handles {
        let shadow = c.pal().shadow;
        for (i, (hx, hy)) in handle_points(a).into_iter().enumerate() {
            let r = RectF::new(hx - 5.0, hy - 5.0, 10.0, 10.0);
            c.raised(format!("shot-handle-{i}"), r, PlateStyle::fill(5.0, Color::WHITE, Color::WHITE), &[(1.0, 3.0, 0.0, shadow)]);
        }
    }
    if pw > 0 && ph > 0 {
        let st = TextStyle { size: 12.0, weight: 500, color: c.text_color(), mono: true, read: 0, tracking: 0.0, italic: false };
        let text = format!("{pw} × {ph}");
        let w = m.text_width(&text, &st) + 20.0;
        let (ow, oh) = c.input.output;
        let x = (a.x + a.w - w).clamp(4.0, (ow - w - 4.0).max(4.0));
        let below = a.y + a.h + 10.0;
        let y = if below + 24.0 <= oh - 4.0 { below } else { (a.y + a.h - 34.0).max(4.0) };
        let r = RectF::new(x, y, w, 24.0);
        c.raised("shot-size", r, c.chip(12.0), &c.chip_drops());
        c.text((r.x + 10.0, r.y + (24.0 - 12.0 * 1.3) / 2.0), text, st);
    }
}

/// Corners and edge middles of a selection, clockwise from the top left:
/// where its handles are.
pub fn handle_points(a: RectF) -> [(f32, f32); 8] {
    let (x0, y0, x1, y1) = (a.x, a.y, a.x + a.w, a.y + a.h);
    let (xm, ym) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
    [(x0, y0), (xm, y0), (x1, y0), (x1, ym), (x1, y1), (xm, y1), (x0, y1), (x0, ym)]
}

/// A press that moves less than this is a click, not a selection.
pub const DRAG_MIN: f64 = 4.0;
/// How near a handle a press takes it.
pub const HANDLE_REACH: f32 = 10.0;

/// What a press on the area picker started: the automaton of the
/// selection, the compositor's under its pointer and a Mac's under its
/// own. Points and rectangles are in the space of the screen pressed on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AreaDrag {
    /// A new selection from this point; `started` once the pointer went
    /// [`DRAG_MIN`] from it, so it is not a click.
    New { from: (f64, f64), started: bool },
    /// The selection follows the pointer.
    Move { from: (f64, f64), start: RectF },
    /// Handle `index` of [`handle_points`] follows it.
    Handle { index: usize, start: RectF },
}

/// What letting the button go leaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Released {
    /// ⇧⊞4 took what was dragged out: capture it.
    Take(RectF),
    /// The selection from now on.
    Area(Option<RectF>),
}

impl AreaDrag {
    /// A press at `at` over the picker of `kind` whose selection on this
    /// screen is `area`: the panel's selection is taken by a handle within
    /// [`HANDLE_REACH`] or moved from inside, anything else starts a new
    /// one. Returns the drag and the selection right after the press
    /// (⇧⊞4 lets its last one go).
    pub fn press(kind: ShotKind, area: Option<RectF>, at: (f64, f64)) -> (AreaDrag, Option<RectF>) {
        let (x, y) = (at.0 as f32, at.1 as f32);
        let drag = match area.filter(|_| kind == ShotKind::Panel) {
            Some(r) => match handle_points(r).iter().position(|(hx, hy)| (hx - x).abs() <= HANDLE_REACH && (hy - y).abs() <= HANDLE_REACH) {
                Some(index) => AreaDrag::Handle { index, start: r },
                None if contains(r, x, y) => AreaDrag::Move { from: at, start: r },
                None => AreaDrag::New { from: at, started: false },
            },
            None => AreaDrag::New { from: at, started: false },
        };
        (drag, if kind == ShotKind::Quick { None } else { area })
    }

    /// The selection with the pointer at `at`, kept on `screen`; `area` is
    /// the selection before the move. A new one shows once the pointer
    /// went [`DRAG_MIN`] from the press, and stays started.
    pub fn follow(&mut self, area: Option<RectF>, at: (f64, f64), screen: RectF) -> Option<RectF> {
        match self {
            AreaDrag::New { from, started } => {
                let to = clamp_point(at, screen);
                *started |= (to.0 - from.0).abs().max((to.1 - from.1).abs()) >= DRAG_MIN;
                if *started { Some(between(*from, to)) } else { area }
            }
            AreaDrag::Move { from, start } => area.map(|_| moved_within(*start, (at.0 - from.0) as f32, (at.1 - from.1) as f32, screen)),
            AreaDrag::Handle { index, start } => area.map(|_| {
                let to = clamp_point(at, screen);
                resized(*start, *index, (to.0 as f32, to.1 as f32))
            }),
        }
    }

    /// The button went up over the picker of `kind` with the selection
    /// `area`: ⇧⊞4 takes what was dragged out (a line or a click takes
    /// nothing); the panel keeps its selection, and a sliver dragged out
    /// (under the smallest selection) gives way to `fallback`.
    pub fn release(self, kind: ShotKind, area: Option<RectF>, fallback: RectF) -> Released {
        let started = matches!(self, AreaDrag::New { started: true, .. });
        match (kind, started, area) {
            (ShotKind::Quick, true, Some(r)) if r.w >= 1.0 && r.h >= 1.0 => Released::Take(r),
            (ShotKind::Quick, true, Some(_)) => Released::Area(None),
            (ShotKind::Quick, _, _) => Released::Area(area),
            // A sliver dragged out is not a selection.
            (_, true, Some(r)) if r.w < AREA_MIN || r.h < AREA_MIN => Released::Area(Some(fallback)),
            _ => Released::Area(area),
        }
    }
}

/// A glass chip with an icon and a name, centered on `at`.
fn label(c: &mut Ctx, id: &str, at: (f32, f32), icon: Icon, text: &str, max: f32, m: &mut dyn Measure) {
    let st = c.ts(13.5, 500, c.text_color());
    let text = m.ellipsize(text, (max - 52.0).max(40.0), &st);
    let w = m.text_width(&text, &st) + 52.0;
    let r = RectF::new((at.0 - w / 2.0).round(), (at.1 - 18.0).round(), w, 36.0);
    c.glass_pane(id, r, 18.0, &c.glass_drops());
    c.icon(RectF::new(r.x + 14.0, r.y + 9.0, 18.0, 18.0), icon, c.text_color());
    c.text((r.x + 38.0, r.y + (36.0 - 13.5 * 1.3) / 2.0), text, st);
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::super::*;
    use nova_paint::Prim;

    const SCREEN: RectF = RectF::new(0.0, 0.0, 1920.0, 1080.0);
    /// The panel's first selection on [`SCREEN`]: its middle.
    const MIDDLE: RectF = RectF::new(480.0, 270.0, 960.0, 540.0);
    const FALLBACK: RectF = RectF::new(10.0, 20.0, 300.0, 200.0);

    // The numbers below are what the compositor's own picker made before
    // the automaton moved here (nova-comp screen/shot/pointer.rs with
    // nova-screenshot's geometry).

    #[test]
    fn shot_a_quick_press_starts_anew_and_lets_the_last_selection_go() {
        let (drag, area) = AreaDrag::press(ShotKind::Quick, Some(MIDDLE), (800.0, 500.0));
        assert_eq!(drag, AreaDrag::New { from: (800.0, 500.0), started: false }, "⇧⊞4 has no handles: inside the old one is a new one too");
        assert_eq!(area, None);
    }

    #[test]
    fn shot_a_drag_under_four_points_is_a_click() {
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        assert_eq!(drag.follow(area, (103.0, 102.0), SCREEN), None);
        assert_eq!(drag, AreaDrag::New { from: (100.0, 100.0), started: false });
        assert_eq!(drag.follow(area, (104.0, 100.0), SCREEN), Some(RectF::new(100.0, 100.0, 4.0, 0.0)), "four points is a drag");
        assert_eq!(drag, AreaDrag::New { from: (100.0, 100.0), started: true });
        // Back near the press it stays a selection.
        assert_eq!(drag.follow(Some(RectF::new(100.0, 100.0, 4.0, 0.0)), (101.0, 101.0), SCREEN), Some(RectF::new(100.0, 100.0, 1.0, 1.0)));
        assert_eq!(drag, AreaDrag::New { from: (100.0, 100.0), started: true });
    }

    #[test]
    fn shot_a_new_selection_is_on_whole_points_and_kept_on_its_screen() {
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        assert_eq!(drag.follow(area, (300.4, 250.6), SCREEN), Some(RectF::new(100.0, 100.0, 200.0, 151.0)));
        assert_eq!(drag.follow(area, (2500.0, 1200.0), SCREEN), Some(RectF::new(100.0, 100.0, 1820.0, 980.0)), "the pointer past the edge leaves it at the edge");
        // A screen right of the first: up and left past its corner.
        let right = RectF::new(1920.0, 0.0, 1280.0, 800.0);
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (2000.0, 100.0));
        assert_eq!(drag.follow(area, (100.0, 900.0), right), Some(RectF::new(1920.0, 100.0, 80.0, 700.0)));
    }

    #[test]
    fn shot_quick_takes_what_was_dragged_out_and_nothing_for_a_click_or_a_line() {
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        let area = drag.follow(area, (2500.0, 1200.0), SCREEN);
        assert_eq!(drag.release(ShotKind::Quick, area, FALLBACK), Released::Take(RectF::new(100.0, 100.0, 1820.0, 980.0)));
        // A line has no height: nothing is taken, nothing stays.
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        let area = drag.follow(area, (105.0, 100.0), SCREEN);
        assert_eq!(area, Some(RectF::new(100.0, 100.0, 5.0, 0.0)));
        assert_eq!(drag.release(ShotKind::Quick, area, FALLBACK), Released::Area(None));
        // A click.
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        let area = drag.follow(area, (102.0, 101.0), SCREEN);
        assert_eq!(drag.release(ShotKind::Quick, area, FALLBACK), Released::Area(None));
        // Dragged out and back to a single point: that point is taken.
        let (mut drag, area) = AreaDrag::press(ShotKind::Quick, None, (100.0, 100.0));
        let area = drag.follow(area, (104.0, 100.0), SCREEN);
        let area = drag.follow(area, (101.0, 101.0), SCREEN);
        assert_eq!(drag.release(ShotKind::Quick, area, FALLBACK), Released::Take(RectF::new(100.0, 100.0, 1.0, 1.0)));
    }

    #[test]
    fn shot_the_panels_selection_is_taken_by_a_handle_within_reach() {
        // The bottom right corner is handle 4 of handle_points.
        let (drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (1449.0, 819.0));
        assert_eq!(drag, AreaDrag::Handle { index: 4, start: MIDDLE });
        assert_eq!(area, Some(MIDDLE), "a press keeps the panel's selection");
        // The top left corner, from outside the selection.
        assert_eq!(AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (471.0, 261.0)).0, AreaDrag::Handle { index: 0, start: MIDDLE });
        // The middle of the top edge.
        assert_eq!(AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (960.0, 270.0)).0, AreaDrag::Handle { index: 1, start: MIDDLE });
        // Just out of reach of the corner, outside: a new selection, the old one still shown.
        let (drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (1451.0, 821.0));
        assert_eq!(drag, AreaDrag::New { from: (1451.0, 821.0), started: false });
        assert_eq!(area, Some(MIDDLE));
    }

    #[test]
    fn shot_inside_the_panels_selection_a_press_moves_it_within_the_screen() {
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (800.0, 500.0));
        assert_eq!(drag, AreaDrag::Move { from: (800.0, 500.0), start: MIDDLE });
        assert_eq!(drag.follow(area, (900.0, 550.0), SCREEN), Some(RectF::new(580.0, 320.0, 960.0, 540.0)));
        assert_eq!(drag.follow(area, (5000.0, 5000.0), SCREEN), Some(RectF::new(960.0, 540.0, 960.0, 540.0)), "it stops at the edge, its size kept");
        assert_eq!(drag.follow(None, (900.0, 550.0), SCREEN), None, "nothing to move");
        assert_eq!(drag.release(ShotKind::Panel, Some(RectF::new(580.0, 320.0, 960.0, 540.0)), FALLBACK), Released::Area(Some(RectF::new(580.0, 320.0, 960.0, 540.0))));
    }

    #[test]
    fn shot_a_handle_resizes_never_under_the_smallest_selection() {
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (1440.0, 810.0));
        assert_eq!(drag.follow(area, (1600.4, 900.0), SCREEN), Some(RectF::new(480.0, 270.0, 1120.0, 630.0)));
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (480.0, 270.0));
        assert_eq!(drag.follow(area, (2000.0, 2000.0), SCREEN), Some(RectF::new(1432.0, 802.0, 8.0, 8.0)), "the top left corner past the bottom right one stops 8 points short");
    }

    #[test]
    fn shot_a_sliver_dragged_out_on_the_panel_gives_way_to_the_fallback() {
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (100.0, 100.0));
        let area = drag.follow(area, (105.0, 103.0), SCREEN);
        assert_eq!(area, Some(RectF::new(100.0, 100.0, 5.0, 3.0)));
        assert_eq!(drag.release(ShotKind::Panel, area, FALLBACK), Released::Area(Some(FALLBACK)));
        // The smallest selection stays; a point narrower is a sliver.
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (100.0, 100.0));
        let area = drag.follow(area, (108.0, 108.0), SCREEN);
        assert_eq!(drag.release(ShotKind::Panel, area, FALLBACK), Released::Area(Some(RectF::new(100.0, 100.0, 8.0, 8.0))));
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (100.0, 100.0));
        let area = drag.follow(area, (107.0, 108.0), SCREEN);
        assert_eq!(drag.release(ShotKind::Panel, area, FALLBACK), Released::Area(Some(FALLBACK)));
        // Big enough: the panel keeps it for «Снять», nothing is taken yet.
        let (mut drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (100.0, 100.0));
        let area = drag.follow(area, (300.0, 300.0), SCREEN);
        assert_eq!(drag.release(ShotKind::Panel, area, FALLBACK), Released::Area(Some(RectF::new(100.0, 100.0, 200.0, 200.0))));
        // A click outside the selection keeps it.
        let (drag, area) = AreaDrag::press(ShotKind::Panel, Some(MIDDLE), (100.0, 100.0));
        assert_eq!(drag.release(ShotKind::Panel, area, FALLBACK), Released::Area(Some(MIDDLE)));
    }

    #[test]
    fn a_selection_leaves_its_inside_clear_and_shows_its_size() {
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Quick, ShotMode::Area);
        p.area = Some(RectF::new(100.0, 100.0, 400.0, 300.0));
        p.area_px = (800, 600);
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        let dims: Vec<RectF> = scene.below.iter().filter_map(|p| match p {
            Prim::Plate { id, rect, .. } if id.starts_with("shot-dim") => Some(*rect),
            _ => None,
        }).collect();
        assert_eq!(dims.len(), 4);
        assert!(dims.iter().all(|r| r.x + r.w <= 100.0 || r.x >= 500.0 || r.y + r.h <= 100.0 || r.y >= 400.0), "{dims:?}");
        assert!(texts(&scene).iter().any(|t| t == "800 × 600"));
    }

    #[test]
    fn the_window_under_the_pointer_is_tinted_round_and_named_nothing_dims() {
        let theme = theme();
        let input = input(&theme);
        let mut p = picker(ShotKind::Quick, ShotMode::Window);
        p.window = Some(WindowPick { rect: RectF::new(200.0, 150.0, 900.0, 600.0), name: "Терминал".into(), radius: 26.0 });
        let scene = build_shot(&input, &ShotView { picker: Some(p), ..Default::default() }, &mut Mono);
        assert!(!scene.below.iter().any(|p| matches!(p, Prim::Plate { id, .. } if id.starts_with("shot-dim"))), "as on a Mac");
        assert!(scene.below.iter().any(|p| matches!(p, Prim::Plate { id, style, .. } if id == "shot-win-tint" && style.radius == 26.0)));
        assert!(scene.below.iter().any(|p| matches!(p, Prim::Shadow { id, style, .. } if id.starts_with("shot-win-edge") && style.radius == 26.0)), "the line follows the corners");
        assert!(texts(&scene).iter().any(|t| t == "Терминал"));
    }
}
