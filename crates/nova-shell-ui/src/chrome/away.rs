// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Parts of the chrome on their way out and back (the dock sliding down
//! off the screen, the top bar drawing in to its clock): [`Away`] says how
//! far one has gone and how faded it is, and [`Ctx::fade_from`] and
//! [`Ctx::shrink_from`] draw what was laid out at home that way.

use super::*;

/// How far a part of the chrome has gone from its place, 0 at home to 1
/// gone, and the opacity of what goes with it. The compositor moves both
/// on its frame clock; at rest they are [`Away::HOME`] or [`Away::GONE`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Away {
    pub way: f32,
    pub alpha: f32,
}

impl Away {
    pub const HOME: Away = Away { way: 0.0, alpha: 1.0 };
    pub const GONE: Away = Away { way: 1.0, alpha: 0.0 };

    /// Nothing of it shows: it is not drawn at all.
    pub fn gone(self) -> bool {
        self.alpha <= 0.0
    }

    /// It takes clicks: home, or more than half way back.
    pub fn live(self) -> bool {
        self.way < 0.5
    }
}

impl Default for Away {
    fn default() -> Self {
        Self::HOME
    }
}

impl Ctx<'_, '_> {
    /// Draw the prims from index `from` on at `alpha`: one
    /// [`Prim::Opacity`] span around them.
    pub(super) fn fade_from(&mut self, from: usize, alpha: f32) {
        if alpha >= 1.0 || from >= self.prims.len() {
            return;
        }
        self.prims.insert(from, Prim::Opacity(alpha.max(0.0)));
        self.prims.push(Prim::Opacity(1.0));
    }

    /// Shrink the prims from index `from` on about `centre` by `k`, as CSS
    /// `scale()` would: plates and shadows with their shapes, text and
    /// icons only in their places, so the glyphs keep their size and stay
    /// sharp (what shrinks fades out with it).
    pub(super) fn shrink_from(&mut self, from: usize, (cx, cy): (f32, f32), k: f32) {
        if k == 1.0 {
            return;
        }
        let at = |x: f32, y: f32| (cx + (x - cx) * k, cy + (y - cy) * k);
        let rect = |r: RectF| {
            let (x, y) = at(r.x, r.y);
            RectF::new(x, y, r.w * k, r.h * k)
        };
        for p in self.prims.iter_mut().skip(from) {
            match p {
                Prim::Plate { rect: r, style, .. } => {
                    *r = rect(*r);
                    style.radius *= k;
                }
                Prim::Shadow { frame, style, .. } => {
                    *frame = rect(*frame);
                    style.radius *= k;
                    style.offset_y *= k;
                    style.blur *= k;
                    style.spread *= k;
                }
                Prim::Backdrop { rect: r, style, .. } => {
                    *r = rect(*r);
                    style.radius *= k;
                }
                Prim::Text { pos, .. } => *pos = at(pos.0, pos.1),
                Prim::Icon { rect: r, .. } | Prim::Bitmap { rect: r, .. } => {
                    let (x, y) = at(r.x + r.w / 2.0, r.y + r.h / 2.0);
                    *r = RectF::new(x - r.w / 2.0, y - r.h / 2.0, r.w, r.h);
                }
                _ => {}
            }
        }
    }
}

/// `a` on the way to `b`, `t` of the way.
pub(super) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::super::testkit::*;
    use super::*;

    fn ctx<'a, 'b>(input: &'a ShellInput<'b>) -> Ctx<'a, 'b> {
        Ctx::new(input)
    }

    #[test]
    fn a_fade_wraps_what_was_drawn_after_the_mark() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        c.plate("before", RectF::new(0.0, 0.0, 10.0, 10.0), PlateStyle::fill(2.0, Color::WHITE, Color::WHITE));
        let from = c.prims.len();
        c.plate("faded", RectF::new(0.0, 0.0, 10.0, 10.0), PlateStyle::fill(2.0, Color::WHITE, Color::WHITE));
        c.fade_from(from, 0.25);
        assert_eq!(c.prims[1], Prim::Opacity(0.25));
        assert!(matches!(&c.prims[2], Prim::Plate { id, .. } if id == "faded"));
        assert_eq!(c.prims.last(), Some(&Prim::Opacity(1.0)), "what comes after is drawn as it is");
        let n = c.prims.len();
        c.fade_from(0, 1.0);
        c.fade_from(n, 0.5);
        assert_eq!(c.prims.len(), n, "nothing to fade, no marks");
    }

    #[test]
    fn shrinking_keeps_the_centre_and_the_glyphs_size() {
        let t = theme();
        let inp = input(&t, &[]);
        let mut c = ctx(&inp);
        c.raised("pill", RectF::new(0.0, 0.0, 100.0, 40.0), PlateStyle::fill(20.0, Color::WHITE, Color::WHITE), &[(8.0, 18.0, -8.0, Color::TRANSPARENT)]);
        c.icon(RectF::new(10.0, 12.0, 16.0, 16.0), Icon::Wifi, Color::TRANSPARENT);
        c.shrink_from(0, (50.0, 20.0), 0.9);
        let s = Scene { prims: c.prims, ..Scene::default() };
        let r = plate(&s, "pill").unwrap();
        assert!((r.x - 5.0).abs() < 1e-4 && (r.w - 90.0).abs() < 1e-4 && (r.y - 2.0).abs() < 1e-4 && (r.h - 36.0).abs() < 1e-4, "{r:?}");
        assert_eq!(plate_style(&s, "pill").radius, 18.0);
        let icon = s.prims.iter().find_map(|p| match p { Prim::Icon { rect, .. } => Some(*rect), _ => None }).unwrap();
        assert_eq!((icon.w, icon.h), (16.0, 16.0), "a glyph keeps its size");
        assert!((icon.x + 8.0 - (50.0 + (18.0 - 50.0) * 0.9)).abs() < 1e-4, "its centre moves in");
        let blur = s.prims.iter().find_map(|p| match p { Prim::Shadow { style, .. } => Some(style.blur), _ => None }).unwrap();
        assert!((blur - 16.2).abs() < 1e-4);
    }

    #[test]
    fn the_glass_under_a_pane_shrinks_with_it() {
        let t = theme();
        let inp = ShellInput { blur: true, ..input(&t, &[]) };
        let mut c = ctx(&inp);
        c.glass_pane("pill", RectF::new(0.0, 0.0, 100.0, 40.0), 20.0, &[]);
        c.shrink_from(0, (50.0, 20.0), 0.5);
        let Some(Prim::Backdrop { rect, style, .. }) = c.prims.first() else { panic!("{:?}", c.prims) };
        assert_eq!((*rect, style.radius), (RectF::new(25.0, 10.0, 50.0, 20.0), 10.0), "under the plate, as small");
    }

    #[test]
    fn away_is_live_until_half_way_and_gone_once_faded() {
        assert!(Away::HOME.live() && !Away::HOME.gone());
        assert!(!Away::GONE.live() && Away::GONE.gone());
        assert!(!Away { way: 0.6, alpha: 0.2 }.live() && !Away { way: 0.6, alpha: 0.2 }.gone());
        assert_eq!(lerp(10.0, 20.0, 0.25), 12.5);
    }
}
