// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An app's segmented controls, their chosen plate sliding to a new choice
//! as the shell's do (the kit's «Сегменты», [`nova_paint::Slides`]): it
//! moves on its spring, stretched by its speed and paler, and with less
//! motion it dissolves from the old choice into the new. The springs move
//! with the window's frames: an app takes this frame's [`Plates`] from
//! [`Segments::frame`] in [`App::draw`](crate::App::draw), lays each
//! control's plate with [`Plates::lay`], hands them back to
//! [`Segments::drawn`] and reports [`Segments::moving`] from
//! [`App::animating`](crate::App::animating), so frames come only while a
//! plate moves. The frame that first shows a new choice still has the
//! plate over the old one; it sets off from there.
//!
//! For a viewer that slides the plates itself (it took `Hint::Segment`)
//! each plate is drawn at rest over its choice, and its glass puts the
//! control's hint ([`nova_paint::hint::await_segment`]): the viewer moves
//! it on its own clock, no frames are asked for it here.
//!
//! ```ignore
//! fn draw(&mut self, look: &Look, m: &mut dyn Measure, out: &mut Vec<Prim>) {
//!     let mut plates = self.segments.frame(look.now, look.motion);
//!     // …for each segmented control, its segments laid out at `rects`:
//!     let plate = plates.lay("views", chosen, &rects);
//!     self.segments.drawn(plates);
//! }
//! ```

use nova_anim::RectF;
use nova_paint::hint::{self, HintKind};
#[cfg(test)]
use nova_paint::Glass;
use nova_paint::{SlideAt, Slides};
use std::time::Instant;

pub use nova_paint::slide::Plate;

/// The plates of a window's segmented controls, keyed by the app.
#[derive(Debug)]
pub struct Segments<K> {
    slides: Slides<K>,
    /// The time of the frame being laid out.
    now: Instant,
    /// Settings' motion switch, as of the last frame.
    motion: bool,
    /// A plate moves after the last frame.
    moving: bool,
}

impl<K> Default for Segments<K> {
    fn default() -> Self {
        Self { slides: Slides::default(), now: Instant::now(), motion: true, moving: false }
    }
}

impl<K: Clone + PartialEq> Segments<K> {
    /// A frame at `now`, `motion` as Settings has it: the plates move to
    /// it. Returns where each is, for the frame's layout. Call before
    /// laying out the frame.
    pub fn frame(&mut self, now: Instant, motion: bool) -> Plates<K> {
        self.now = now;
        self.motion = motion;
        self.moving = self.slides.tick(now);
        Plates { at: self.slides.view(), drawn: Vec::new(), viewers: Vec::new() }
    }

    /// The frame was laid out with `plates`: the plates of controls drawn
    /// with another choice set off there, and those of controls not drawn
    /// any more are forgotten (they come back simply there).
    pub fn drawn(&mut self, plates: Plates<K>) {
        // A plate the viewer slides is not this side's: forgotten here.
        let own = |k: &K| plates.drawn.iter().any(|(d, _)| d == k) && !plates.viewers.contains(k);
        self.slides.keep(own);
        for (key, chosen) in plates.drawn.iter().filter(|(k, _)| own(k)) {
            self.slides.aim(key.clone(), *chosen, self.now, self.motion);
        }
        // What set off moves, what is forgotten does not.
        self.moving = self.slides.tick(self.now);
    }

    /// Forget every plate: controls drawn next have theirs simply there
    /// (a new sheet's do not slide in from the last one's choices).
    pub fn forget(&mut self) {
        self.slides.keep(|_| false);
    }

    /// A plate moves: the next frame should come too.
    pub fn moving(&self) -> bool {
        self.moving
    }
}

/// One frame's plates, for its layout: where each control's plate is, and
/// which controls the layout drew with which segment chosen. A layout
/// tested alone takes [`Plates::default`]: every plate over its choice.
#[derive(Debug, Clone)]
pub struct Plates<K> {
    at: Vec<(K, SlideAt)>,
    drawn: Vec<(K, usize)>,
    /// The controls laid whose plate the viewer slides.
    viewers: Vec<K>,
}

impl<K> Default for Plates<K> {
    fn default() -> Self {
        Self { at: Vec::new(), drawn: Vec::new(), viewers: Vec::new() }
    }
}

impl<K: Clone + PartialEq> Plates<K> {
    /// `key`'s control, its segments laid out at `rects` (left to right),
    /// is drawn with segment `chosen` chosen: where its plate lies in this
    /// frame. Drawn for the first time, over its choice. For a viewer that
    /// slides it itself, at rest over its choice, its glass awaited there.
    pub fn lay(&mut self, key: K, chosen: usize, rects: &[RectF]) -> Plate {
        if hint::accepted(HintKind::Segment) {
            self.drawn.retain(|(k, _)| *k != key);
            self.drawn.push((key.clone(), chosen));
            self.viewers.push(key);
            let rect = rects.get(chosen).copied().unwrap_or_default();
            hint::await_segment(rect, rects, chosen as u16);
            return Plate { rect, alpha: 1.0, from: None };
        }
        let at = self.at.iter().find(|(k, _)| *k == key).map_or(SlideAt { at: chosen as f32, speed: 0.0, alpha: 1.0, from: None }, |(_, at)| *at);
        self.drawn.retain(|(k, _)| *k != key);
        self.drawn.push((key, chosen));
        let (rect, alpha) = at.plate(rects);
        Plate { rect, alpha, from: at.from_plate(rects) }
    }

    /// The controls laid so far and their choices.
    pub fn drawn(&self) -> &[(K, usize)] {
        &self.drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Three segments 40 px wide.
    const ROW: [RectF; 3] = [RectF { x: 10.0, y: 4.0, w: 40.0, h: 26.0 }, RectF { x: 50.0, y: 4.0, w: 40.0, h: 26.0 }, RectF { x: 90.0, y: 4.0, w: 40.0, h: 26.0 }];

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// A frame at `ms` drawing the control with `chosen` chosen: its plate.
    fn frame(s: &mut Segments<&'static str>, t0: Instant, ms: u64, motion: bool, chosen: usize) -> Plate {
        let mut plates = s.frame(at(t0, ms), motion);
        let plate = plates.lay("views", chosen, &ROW);
        s.drawn(plates);
        plate
    }

    #[test]
    fn first_drawn_the_plate_lies_over_its_choice_and_nothing_moves() {
        let t0 = Instant::now();
        let mut s = Segments::default();
        assert_eq!(frame(&mut s, t0, 0, true, 1), Plate { rect: ROW[1], alpha: 1.0, from: None });
        assert!(!s.moving(), "no frames for it");
        assert_eq!(Plates::<&str>::default().lay("views", 2, &ROW).rect, ROW[2], "a layout alone");
    }

    #[test]
    fn a_new_choice_shows_with_the_plate_still_there_then_it_slides_over() {
        let t0 = Instant::now();
        let mut s = Segments::default();
        frame(&mut s, t0, 0, true, 0);
        assert_eq!(frame(&mut s, t0, 500, true, 2).rect, ROW[0], "the frame showing the new choice");
        assert!(s.moving(), "it set off: the next frame comes");
        let mid = frame(&mut s, t0, 560, true, 2);
        let middle = mid.rect.x + mid.rect.w / 2.0;
        assert!(middle > 30.0 && middle < 110.0, "on its way: {mid:?}");
        assert!(mid.rect.w > 40.0 && mid.alpha < 1.0, "stretched and paler: {mid:?}");
        assert!(s.moving());
        let mut t = 560;
        while s.moving() {
            t += 16;
            assert!(t < 2000, "it comes to rest");
            frame(&mut s, t0, t, true, 2);
        }
        assert_eq!(frame(&mut s, t0, t + 16, true, 2), Plate { rect: ROW[2], alpha: 1.0, from: None });
        assert!(!s.moving(), "then nothing ticks");
    }

    #[test]
    fn with_less_motion_it_dissolves_from_the_old_choice() {
        let t0 = Instant::now();
        let mut s = Segments::default();
        frame(&mut s, t0, 0, false, 0);
        frame(&mut s, t0, 100, false, 2);
        let mid = frame(&mut s, t0, 160, false, 2);
        assert_eq!(mid.rect, ROW[2], "no sliding");
        let (from, left) = mid.from.expect("some of it still over the old choice");
        assert!(from == ROW[0] && mid.alpha > 0.0 && left > 0.0, "{mid:?}");
        frame(&mut s, t0, 240, false, 2);
        assert!(!s.moving());
        assert_eq!(frame(&mut s, t0, 256, false, 2).from, None);
    }

    #[test]
    fn a_control_not_drawn_is_forgotten_and_comes_back_simply_there() {
        let t0 = Instant::now();
        let mut s = Segments::default();
        frame(&mut s, t0, 0, true, 0);
        frame(&mut s, t0, 16, true, 2);
        let nothing = s.frame(at(t0, 32), true);
        s.drawn(nothing);
        assert!(!s.moving(), "what is not drawn does not move");
        assert_eq!(frame(&mut s, t0, 48, true, 1).rect, ROW[1]);
        assert!(!s.moving());
        s.forget();
        assert_eq!(frame(&mut s, t0, 64, true, 0).rect, ROW[0], "forgotten: a new sheet's plates are simply there");
        assert!(!s.moving());
    }

    #[test]
    fn the_plate_draws_its_glass_where_it_lies_the_old_one_under_it() {
        use nova_paint::{Ground, Tint};
        let theme = nova_theme::Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        let glass = Glass::in_groove(26.0, Tint::Clear, &Ground::new(theme.palette(nova_theme::Mode::Light), false));
        let rest = Plate { rect: ROW[1], alpha: 1.0, from: None }.prims("v", glass);
        assert_eq!(rest, glass.prims("v", ROW[1]), "at rest: the glass itself");
        let fading = Plate { rect: ROW[2], alpha: 0.25, from: Some((ROW[0], 0.75)) }.prims("v", glass);
        let mut want = glass.faded(0.75).prims("v-from", ROW[0]).to_vec();
        want.extend(glass.faded(0.25).prims("v", ROW[2]));
        assert_eq!(fading, want);
    }

    #[test]
    fn the_plate_is_nova_paints_own_not_a_copy() {
        use std::any::{type_name, TypeId};
        assert_eq!(TypeId::of::<Plate>(), TypeId::of::<nova_paint::slide::Plate>(), "{} is re-exported, not {}", type_name::<nova_paint::slide::Plate>(), type_name::<Plate>());
    }

    #[test]
    fn its_frames_draw_as_nova_paint_draws_them_with_and_without_motion() {
        use nova_paint::{Ground, Tint};
        let theme = nova_theme::Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        let glass = Glass::in_groove(26.0, Tint::Clear, &Ground::new(theme.palette(nova_theme::Mode::Light), false));
        for motion in [true, false] {
            let t0 = Instant::now();
            let mut s = Segments::default();
            // At rest, the frame showing the new choice, on its way, at rest again.
            for (ms, chosen) in [(0, 0), (100, 2), (160, 2), (1100, 2)] {
                let p = frame(&mut s, t0, ms, motion, chosen);
                let paint = nova_paint::slide::Plate { rect: p.rect, alpha: p.alpha, from: p.from };
                let got = p.prims("views", glass);
                assert!(!got.is_empty(), "motion {motion}, {ms} ms: drawn");
                assert_eq!(got, paint.prims("views", glass), "motion {motion}, {ms} ms: {p:?}");
            }
        }
    }

    #[test]
    fn controls_are_told_apart_by_their_keys() {
        let t0 = Instant::now();
        let mut s = Segments::default();
        let mut plates = s.frame(t0, true);
        plates.lay("table", 0, &ROW);
        plates.lay("fs", 1, &ROW);
        plates.lay("fs", 1, &ROW);
        assert_eq!(plates.drawn(), [("table", 0), ("fs", 1)], "each once");
        s.drawn(plates);
        let mut plates = s.frame(at(t0, 16), true);
        assert_eq!(plates.lay("table", 0, &ROW).rect, ROW[0]);
        assert_eq!(plates.lay("fs", 2, &ROW).rect, ROW[1]);
        s.drawn(plates);
        assert!(s.moving(), "only the one whose choice moved sets off");
        let mut plates = s.frame(at(t0, 80), true);
        assert_eq!(plates.lay("table", 0, &ROW).rect, ROW[0]);
        assert_ne!(plates.lay("fs", 2, &ROW).rect, ROW[1]);
    }

    // T46 (test-writer), by the acceptance of T46 in the backlog: for a
    // viewer that slides the plates itself (it took `Hint::Segment`) the
    // app draws each plate at rest over its choice, and the plate's glass
    // puts the hint `Segment { id, glass, rects, chosen }`: `Plates::lay`
    // says «a plate is awaited at rect R: rects, chosen», the nearest
    // `Glass::prims` at that rect adds its id and glass.

    use nova_paint::hint::{record_taking, Hint, HintKind};
    use nova_paint::{Ground, Prim, Tint};

    /// A second row of three segments, under [`ROW`].
    const SORT: [RectF; 3] = [RectF { x: 10.0, y: 40.0, w: 40.0, h: 26.0 }, RectF { x: 50.0, y: 40.0, w: 40.0, h: 26.0 }, RectF { x: 90.0, y: 40.0, w: 40.0, h: 26.0 }];

    /// The glass a segmented control's plate is drawn with, as the apps
    /// draw it (`Glass::in_groove`).
    fn groove() -> Glass {
        let theme = nova_theme::Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        Glass::in_groove(26.0, Tint::Clear, &Ground::new(theme.palette(nova_theme::Mode::Light), false))
    }

    /// The kinds of hints a viewer took, a bit each ([`HintKind::ALL`]).
    fn taking(kinds: &[HintKind]) -> u32 {
        kinds.iter().map(|k| 1 << HintKind::ALL.iter().position(|a| a == k).unwrap()).sum()
    }

    /// A frame at `ms` drawn for a viewer that took `kinds`, as the apps
    /// draw it: the control «views» laid with `chosen`, its plate drawn
    /// with the id `views-on`. Its plate, its prims and the hints put.
    fn remote(s: &mut Segments<&'static str>, t0: Instant, ms: u64, motion: bool, chosen: usize, kinds: u32) -> (Plate, Vec<Prim>, Vec<Hint>) {
        let ((plate, prims), hints) = record_taking(kinds, || {
            let mut plates = s.frame(at(t0, ms), motion);
            let plate = plates.lay("views", chosen, &ROW);
            let prims = plate.prims("views-on", groove());
            s.drawn(plates);
            (plate, prims)
        });
        (plate, prims, hints)
    }

    fn segment(id: &str, rects: &[RectF], chosen: u16) -> Hint {
        Hint::Segment { id: id.into(), glass: groove(), rects: rects.to_vec(), chosen }
    }

    /// T46: for a viewer that took `Hint::Segment` the frame showing a new
    /// choice already has the plate over it, at rest (not paler, nothing
    /// dissolving), and no frames are asked for it, with and without
    /// motion; the prims are the glass's own at rest.
    #[test]
    fn remote_plate_at_rest() {
        let kinds = taking(&[HintKind::Press, HintKind::Segment, HintKind::Scroll]);
        for motion in [true, false] {
            let t0 = Instant::now();
            let mut s = Segments::default();
            let (first, _, _) = remote(&mut s, t0, 0, motion, 0, kinds);
            assert_eq!(first, Plate { rect: ROW[0], alpha: 1.0, from: None }, "motion {motion}: first drawn, over its choice");
            for ms in [500, 516, 560, 1100] {
                let (plate, prims, _) = remote(&mut s, t0, ms, motion, 2, kinds);
                assert_eq!(plate, Plate { rect: ROW[2], alpha: 1.0, from: None }, "motion {motion}, {ms} ms: at rest over the new choice");
                assert_eq!(prims, groove().prims("views-on", ROW[2]), "motion {motion}, {ms} ms: the glass at rest");
                assert!(!s.moving(), "motion {motion}, {ms} ms: no frames for the plate");
            }
        }
    }

    /// T46: the plate's glass puts the hint of the control: the id it is
    /// drawn with, the glass at rest, the segments and the choice; a new
    /// choice, a new hint. Its prims are as without the recording.
    #[test]
    fn records_segment_hint() {
        let kinds = taking(&[HintKind::Segment]);
        let t0 = Instant::now();
        let mut s = Segments::default();
        let (_, prims, hints) = remote(&mut s, t0, 0, true, 1, kinds);
        assert_eq!(hints, [segment("views-on", &ROW, 1)]);
        assert_eq!(prims, groove().prims("views-on", ROW[1]), "the prims are the glass's own");
        let (_, _, hints) = remote(&mut s, t0, 500, true, 2, kinds);
        assert_eq!(hints, [segment("views-on", &ROW, 2)], "the frame of the new choice");
        let (_, _, hints) = remote(&mut s, t0, 516, true, 2, kinds);
        assert_eq!(hints, [segment("views-on", &ROW, 2)], "every frame has it");
    }

    /// T46: a glass drawn at another rect before the plate (a button)
    /// does not take the control's hint; two controls put one each, in
    /// the order the layout drew them.
    #[test]
    fn records_segment_hint_of_each_control_by_its_rect() {
        let kinds = taking(&[HintKind::Segment]);
        let (_, hints) = record_taking(kinds, || {
            let mut s: Segments<&'static str> = Segments::default();
            let mut plates = s.frame(Instant::now(), true);
            let views = plates.lay("views", 0, &ROW);
            groove().prims("button", RectF::new(200.0, 4.0, 80.0, 26.0));
            views.prims("views-on", groove());
            let sort = plates.lay("sort", 2, &SORT);
            sort.prims("sort-on", groove());
            s.drawn(plates);
        });
        assert_eq!(hints, [segment("views-on", &ROW, 0), segment("sort-on", &SORT, 2)]);
    }

    /// T46, guard: a viewer that did not take `Hint::Segment` (and a frame
    /// drawn with no recording on) gets no such hint, and the plate slides
    /// as locally: the frame of the new choice over the old one, then on
    /// its way, frames asked.
    #[test]
    fn plates_slide_themselves_for_a_viewer_without_segment() {
        for kinds in [taking(&[HintKind::Press, HintKind::Scroll]), 0] {
            let t0 = Instant::now();
            let mut s = Segments::default();
            let (_, _, hints) = remote(&mut s, t0, 0, true, 0, kinds);
            assert_eq!(hints, [], "kinds {kinds:#b}: no hint of a segment");
            let (plate, _, _) = remote(&mut s, t0, 500, true, 2, kinds);
            assert_eq!(plate.rect, ROW[0], "kinds {kinds:#b}: the frame of the new choice");
            assert!(s.moving(), "kinds {kinds:#b}: it set off");
            let (mid, _, _) = remote(&mut s, t0, 560, true, 2, kinds);
            assert!(mid.rect.x > ROW[0].x && mid.rect.x < ROW[2].x, "kinds {kinds:#b}: on its way: {mid:?}");
        }
        let (_, hints) = nova_paint::hint::record(|| Plates::<&str>::default().lay("views", 1, &ROW).prims("views-on", groove()));
        assert_eq!(hints, [], "a recording that took nothing");
    }
}
