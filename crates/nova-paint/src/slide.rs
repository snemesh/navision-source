// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chosen segment's plate sliding to the next choice, after the kit's
//! «Сегменты»: it moves on [`Role::SEGMENT`], about 0.22 s, and on its way
//! it stretches from its middle with its speed (`width × (1 + min(|v| /
//! 3000, 0.14))`) and pales a little (`1 − min(|v| / 9000, 0.15)`). With
//! less motion the plate dissolves from the old choice into the new
//! ([`nova_anim::Fade::DISSOLVE`], 120 ms) instead.
//!
//! Where a plate is, is told in segments, not pixels: 1.4 is two fifths of
//! the way from the second segment to the third. So whoever draws the
//! segments lays the plate over them as they are laid out in that frame
//! ([`SlideAt::plate`]), and a plate never trails a control that moves. The
//! drawer says which segment is chosen ([`Slides::aim`]); the springs move to
//! the time of each frame ([`Slides::tick`]), and frames are asked for only
//! while one moves. Segmented controls are told apart by a key of the caller's.

use crate::{Glass, Prim};
use nova_anim::{Animated, RectF, Role, Tween};
use std::time::Instant;

/// Where a control's plate is: over which segment, how fast it goes there,
/// and with less motion the segment it dissolves from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlideAt {
    /// The segment it lies over, fractions on its way between two.
    pub at: f32,
    /// Segments a second.
    pub speed: f32,
    /// How opaque it is over `at` while it dissolves in, else 1.
    pub alpha: f32,
    /// The segment it dissolves from, and how much of it is left there.
    pub from: Option<(usize, f32)>,
}

impl SlideAt {
    /// The plate over segments laid out at `rects` (left to right): where
    /// it is, stretched from its middle by its speed, and how opaque.
    pub fn plate(&self, rects: &[RectF]) -> (RectF, f32) {
        let Some(last) = rects.len().checked_sub(1) else { return (RectF::default(), 0.0) };
        let at = self.at.clamp(0.0, last as f32);
        let i = (at.floor() as usize).min(last.saturating_sub(1));
        let (a, b) = (rects[i], rects[(i + 1).min(last)]);
        let t = at - i as f32;
        let lerp = |p: f32, q: f32| p + (q - p) * t;
        let (x, w) = (lerp(a.x, b.x), lerp(a.w, b.w));
        // Pixels a second: the segments' pitch where it is.
        let pitch = (b.x + b.w / 2.0) - (a.x + a.w / 2.0);
        let speed = (self.speed * pitch).abs();
        let stretched = w * (1.0 + (speed / 3000.0).min(0.14));
        let rect = RectF::new(x - (stretched - w) / 2.0, lerp(a.y, b.y), stretched, lerp(a.h, b.h));
        (rect, self.alpha * (1.0 - (speed / 9000.0).min(0.15)))
    }

    /// With less motion, the plate it dissolves from over `rects`.
    pub fn from_plate(&self, rects: &[RectF]) -> Option<(RectF, f32)> {
        let (i, alpha) = self.from?;
        Some((*rects.get(i)?, alpha))
    }
}

/// Where a control's plate lies in a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plate {
    pub rect: RectF,
    /// How opaque it is: paler on its way, fading in with less motion.
    pub alpha: f32,
    /// With less motion, the plate it dissolves from and how much of it is
    /// left; laid under the other.
    pub from: Option<(RectF, f32)>,
}

impl Plate {
    /// The plate of `glass` (as it rests over a choice), where it lies and
    /// as opaque as it is; with less motion the one it dissolves from
    /// first, under it.
    pub fn prims(&self, id: &str, glass: Glass) -> Vec<Prim> {
        let mut out = Vec::with_capacity(4);
        if let Some((rect, left)) = self.from {
            out.extend(glass.faded(left).prims(&format!("{id}-from"), rect));
        }
        let glass = if self.alpha < 1.0 { glass.faded(self.alpha) } else { glass };
        out.extend(glass.prims(id, self.rect));
        out
    }
}

#[derive(Debug, Clone)]
struct Slide<K> {
    key: K,
    at: Animated,
    /// With less motion: the segment it was over, fading as the new one shows.
    from: Option<(usize, Tween)>,
}

impl<K> Slide<K> {
    fn moving(&self) -> bool {
        !self.at.is_settled() || self.from.is_some()
    }

    fn step(&mut self, dt: f32) {
        self.at.step(dt);
        if let Some((_, t)) = &mut self.from {
            if !t.step(dt) {
                self.from = None;
            }
        }
    }

    fn look(&self) -> SlideAt {
        match &self.from {
            Some((from, t)) => SlideAt { at: self.at.target(), speed: 0.0, alpha: t.value(), from: Some((*from, 1.0 - t.value())) },
            None => SlideAt { at: self.at.value(), speed: self.at.velocity(), alpha: 1.0, from: None },
        }
    }
}

/// The plates of segmented controls: where each is and where it goes.
#[derive(Debug)]
pub struct Slides<K> {
    list: Vec<Slide<K>>,
    /// When the springs were last moved; none while nothing moves.
    stepped: Option<Instant>,
}

impl<K> Default for Slides<K> {
    fn default() -> Self {
        Self { list: Vec::new(), stepped: None }
    }
}

impl<K: Clone + PartialEq> Slides<K> {
    /// `key`'s control was drawn with segment `chosen` chosen: seen for the
    /// first time its plate is simply there; another one before, the plate
    /// slides over from where it is (dissolves, without `motion`). Returns
    /// whether it set off.
    pub fn aim(&mut self, key: K, chosen: usize, now: Instant, motion: bool) -> bool {
        self.advance(now);
        let to = chosen as f32;
        let Some(s) = self.list.iter_mut().find(|s| s.key == key) else {
            self.list.push(Slide { key, at: Animated::new(to, Role::SEGMENT.spring), from: None });
            return false;
        };
        if s.at.target() == to {
            return false;
        }
        if motion {
            s.at.set_target(to);
        } else {
            let was = s.at.target().round().max(0.0) as usize;
            s.at.snap(to);
            let mut t = Tween::new(0.0);
            Role::SEGMENT.fade_to(&mut t, 1.0, false);
            s.from = Some((was, t));
        }
        if self.stepped.is_none() {
            self.stepped = Some(now);
        }
        true
    }

    /// Forget the controls not drawn any more.
    pub fn keep(&mut self, drawn: impl Fn(&K) -> bool) {
        self.list.retain(|s| drawn(&s.key));
    }

    /// Move every plate to `now`. Returns whether any still moves.
    pub fn tick(&mut self, now: Instant) -> bool {
        self.advance(now);
        let moving = self.list.iter().any(Slide::moving);
        if !moving {
            self.stepped = None;
        }
        moving
    }

    /// The controls whose plates still move.
    pub fn moving(&self) -> impl Iterator<Item = &K> {
        self.list.iter().filter(|s| s.moving()).map(|s| &s.key)
    }

    /// Where `key`'s plate is now.
    pub fn look(&self, key: &K) -> Option<SlideAt> {
        self.list.iter().find(|s| s.key == *key).map(Slide::look)
    }

    /// Where every known plate is: at rest over the segment last chosen,
    /// which a frame that shows a new choice draws it over still, before
    /// it sets off.
    pub fn view(&self) -> Vec<(K, SlideAt)> {
        self.list.iter().map(|s| (s.key.clone(), s.look())).collect()
    }

    fn advance(&mut self, now: Instant) {
        let Some(last) = self.stepped else { return };
        let dt = nova_anim::clock::between(last, now);
        for s in &mut self.list {
            s.step(dt);
        }
        self.stepped = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Three segments: 60, 90 and 50 px wide.
    const ROW: [RectF; 3] = [RectF { x: 104.0, y: 20.0, w: 60.0, h: 24.0 }, RectF { x: 164.0, y: 20.0, w: 90.0, h: 24.0 }, RectF { x: 254.0, y: 20.0, w: 50.0, h: 24.0 }];

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn first_drawn_a_plate_lies_over_its_choice() {
        let t0 = Instant::now();
        let mut s = Slides::default();
        assert!(!s.aim("seg", 1, t0, true));
        assert!(!s.tick(at(t0, 16)));
        assert_eq!(s.look(&"seg").unwrap().plate(&ROW), (ROW[1], 1.0));
    }

    #[test]
    fn a_new_choice_slides_the_plate_over_stretching_it_on_its_way() {
        let t0 = Instant::now();
        let mut s = Slides::default();
        s.aim("seg", 0, t0, true);
        assert_eq!(s.view()[0].1.plate(&ROW), (ROW[0], 1.0), "the frame showing the new choice still has it here");
        assert!(s.aim("seg", 2, at(t0, 100), true), "it sets off");
        assert!(s.tick(at(t0, 160)));
        let (r, alpha) = s.look(&"seg").unwrap().plate(&ROW);
        let middle = r.x + r.w / 2.0;
        assert!(middle > 134.0 && middle < 279.0, "on its way: {r:?}");
        assert!((0.85..1.0).contains(&alpha), "paler with its speed: {alpha}");
        assert_eq!((r.y, r.h), (20.0, 24.0));
        assert!(s.tick(at(t0, 320)));
        assert!(s.look(&"seg").unwrap().at > 1.8, "most of the way by 220 ms");
        assert!(!s.tick(at(t0, 1100)), "then it rests");
        assert_eq!(s.look(&"seg").unwrap().plate(&ROW), (ROW[2], 1.0));
    }

    #[test]
    fn on_its_way_it_stretches_with_its_speed_within_limits() {
        let fast = SlideAt { at: 0.5, speed: 100.0, alpha: 1.0, from: None };
        let (r, alpha) = fast.plate(&ROW);
        assert!((r.w - 75.0 * 1.14).abs() < 1e-3 && (alpha - 0.85).abs() < 1e-6, "{r:?} {alpha}");
        assert!((r.x + r.w / 2.0 - (134.0 + 209.0) / 2.0).abs() < 1e-3, "from its middle");
        let slow = SlideAt { at: 0.5, speed: 2.0, alpha: 1.0, from: None };
        let (r, alpha) = slow.plate(&ROW);
        // 2 segments a second at a pitch of 75 px: 150 px/s.
        assert!((r.w - 75.0 * 1.05).abs() < 1e-3 && (alpha - (1.0 - 150.0 / 9000.0)).abs() < 1e-6, "{r:?} {alpha}");
    }

    #[test]
    fn it_lies_over_the_segments_as_they_are_laid_out_in_each_frame() {
        let t0 = Instant::now();
        let mut s = Slides::default();
        s.aim("seg", 1, t0, true);
        let moved: Vec<RectF> = ROW.iter().map(|r| RectF { x: r.x + 300.0, ..*r }).collect();
        assert_eq!(s.look(&"seg").unwrap().plate(&moved).0, moved[1], "the control moved, the plate with it, at once");
        assert_eq!(s.look(&"seg").unwrap().plate(&ROW[..1]).0, ROW[0], "fewer segments: the last there is");
    }

    #[test]
    fn with_less_motion_the_plate_dissolves_into_its_new_place_in_120_ms() {
        let t0 = Instant::now();
        let mut s = Slides::default();
        s.aim("seg", 0, t0, false);
        assert!(s.aim("seg", 2, t0, false));
        assert!(s.tick(at(t0, 60)));
        let look = s.look(&"seg").unwrap();
        let (r, alpha) = look.plate(&ROW);
        let (from, left) = look.from_plate(&ROW).unwrap();
        assert_eq!((r, from), (ROW[2], ROW[0]), "no sliding");
        assert!(alpha > 0.0 && alpha < 1.0 && (left + alpha - 1.0).abs() < 1e-6, "{alpha} {left}");
        assert!(!s.tick(at(t0, 130)));
        assert_eq!(s.look(&"seg").unwrap().from, None);
    }

    #[test]
    fn controls_no_longer_drawn_are_forgotten() {
        let t0 = Instant::now();
        let mut s = Slides::default();
        s.aim("a", 0, t0, true);
        s.aim("b", 0, t0, true);
        s.aim("b", 2, t0, true);
        s.keep(|k| *k == "a");
        assert!(!s.tick(at(t0, 16)), "what is not drawn does not move");
        assert!(!s.aim("b", 2, at(t0, 20), true), "and comes back simply there");
    }

    fn glass() -> Glass {
        use crate::{Ground, Tint};
        let theme = nova_theme::Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        Glass::in_groove(24.0, Tint::Clear, &Ground::new(theme.palette(nova_theme::Mode::Light), false))
    }

    /// The plate as a drawer lays it over `ROW` (what `nova_app`'s
    /// `Plates::lay` does with a [`SlideAt`]).
    fn laid(look: SlideAt) -> Plate {
        let (rect, alpha) = look.plate(&ROW);
        Plate { rect, alpha, from: look.from_plate(&ROW) }
    }

    #[test]
    fn a_sliding_plate_draws_its_glass_where_it_is_paler_on_its_way() {
        let (t0, glass) = (Instant::now(), glass());
        let mut s = Slides::default();
        s.aim("seg", 0, t0, true);
        let start = laid(s.view()[0].1);
        assert_eq!(start, Plate { rect: ROW[0], alpha: 1.0, from: None }, "the frame showing the new choice");
        assert_eq!(start.prims("seg", glass), glass.prims("seg", ROW[0]), "at rest: the glass itself, not faded");
        assert!(s.aim("seg", 2, at(t0, 100), true));
        assert!(s.tick(at(t0, 160)));
        let mid = laid(s.look(&"seg").unwrap());
        assert!(mid.alpha > 0.0 && mid.alpha < 1.0 && mid.from.is_none(), "on its way, paler: {mid:?}");
        assert!(!ROW.contains(&mid.rect), "between two segments: {mid:?}");
        assert_eq!(mid.prims("seg", glass), glass.faded(mid.alpha).prims("seg", mid.rect), "one glass, faded by its alpha");
        assert!(!s.tick(at(t0, 1100)), "then it rests");
        let end = laid(s.look(&"seg").unwrap());
        assert_eq!(end, Plate { rect: ROW[2], alpha: 1.0, from: None });
        assert_eq!(end.prims("seg", glass), glass.prims("seg", ROW[2]), "at rest over the new choice: the glass itself");
    }

    #[test]
    fn with_less_motion_the_plate_draws_the_old_glass_fading_under_the_new() {
        let (t0, glass) = (Instant::now(), glass());
        let mut s = Slides::default();
        s.aim("seg", 0, t0, false);
        assert!(s.aim("seg", 2, t0, false));
        let start = laid(s.look(&"seg").unwrap());
        let (from, left) = start.from.expect("it starts over the old choice");
        assert_eq!((start.rect, from), (ROW[2], ROW[0]), "no sliding");
        let mut want = glass.faded(left).prims("seg-from", ROW[0]);
        want.extend(glass.faded(start.alpha).prims("seg", ROW[2]));
        assert_eq!(start.prims("seg", glass), want, "the moment it sets off: both, the old one under");
        assert!(s.tick(at(t0, 60)));
        let mid = laid(s.look(&"seg").unwrap());
        let (from, left) = mid.from.expect("some of it still over the old choice");
        assert!(from == ROW[0] && mid.alpha > 0.0 && left > 0.0 && (mid.alpha + left - 1.0).abs() < 1e-6, "{mid:?}");
        let prims = mid.prims("seg", glass);
        let old = glass.faded(left).prims("seg-from", ROW[0]);
        assert_eq!(prims.get(..old.len()), Some(&old[..]), "first the old one, named «-from»");
        assert_eq!(&prims[old.len()..], &glass.faded(mid.alpha).prims("seg", ROW[2])[..], "then the new one over it");
        assert!(!s.tick(at(t0, 130)), "dissolved in 120 ms");
        let end = laid(s.look(&"seg").unwrap());
        assert_eq!(end, Plate { rect: ROW[2], alpha: 1.0, from: None });
        assert_eq!(end.prims("seg", glass), glass.prims("seg", ROW[2]), "then the glass itself");
    }

    #[test]
    fn a_plate_dissolving_from_a_segment_no_longer_laid_draws_only_the_new_one() {
        let glass = glass();
        let look = SlideAt { at: 0.0, speed: 0.0, alpha: 0.5, from: Some((5, 0.5)) };
        let plate = laid(look);
        assert_eq!(plate, Plate { rect: ROW[0], alpha: 0.5, from: None }, "segment 5 is not there");
        assert_eq!(plate.prims("seg", glass), glass.faded(0.5).prims("seg", ROW[0]));
    }

    #[test]
    fn the_controls_still_moving_are_named() {
        let t0 = Instant::now();
        let mut s = Slides::default();
        s.aim("a", 0, t0, true);
        s.aim("b", 0, t0, true);
        assert_eq!(s.moving().count(), 0, "first seen, simply there");
        s.aim("b", 2, t0, true);
        assert_eq!(s.moving().collect::<Vec<_>>(), [&"b"]);
    }
}
