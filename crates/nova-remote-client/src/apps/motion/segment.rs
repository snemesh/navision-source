// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A row of segments whose plate the client slides itself
//! (`Hint::Segment`). It lies on its frame by its glass's plate. The Mac
//! keeps a [`Slides`] by the glass's id: a frame with a new choice aims it
//! at the first frame drawn after it came (with less motion as the frame
//! says), and the plate goes on the Mac's clock as the app's `Segments`
//! move it locally, its prims [`Plate::prims`] in place of the glass's at
//! rest. A control first seen is simply there; one a frame does not have
//! is forgotten.

use super::{glass, Skip};
use nova_anim::RectF;
use nova_paint::hint::HintKind;
use nova_paint::slide::Plate;
use nova_paint::{Prim, Slides};
use nova_remote_protocol::scene::{Lenient, Piece};
use nova_remote_protocol::surface::Hint;
use std::time::Instant;

/// Whether the plate `id` is in the frame's `list`.
pub(super) fn lies(id: &str, list: &[Lenient<Piece>]) -> Result<(), Skip> {
    glass(HintKind::Segment, id, list)
}

/// The plates of one window's segmented controls on the Mac's clock.
#[derive(Debug, Default)]
pub(super) struct Clock {
    slides: Slides<String>,
    /// The choices of the last frame, aimed at the next frame drawn.
    aims: Vec<(String, usize)>,
    /// A plate moves after the last frame drawn.
    moving: bool,
}

impl Clock {
    /// A new frame's hints that lie on it: the controls it does not have
    /// are forgotten, its choices aimed at the next frame drawn.
    pub(super) fn lay(&mut self, laid: &[Hint]) {
        let chosen = |h: &Hint| if let Hint::Segment { id, chosen, .. } = h { Some((id.clone(), usize::from(*chosen))) } else { None };
        self.aims = laid.iter().filter_map(chosen).collect();
        let aims = &self.aims;
        self.slides.keep(|k| aims.iter().any(|(id, _)| id == k));
    }

    /// The frame at `now`, things moving or not as `moves`: the plates move
    /// on, each on its way drawn where it is in place of the glass the
    /// frame laid (moved with it, as a list the Mac scrolls moved it); one
    /// at rest is drawn as sent. Then the new choices set off from there.
    pub(super) fn frame(&mut self, laid: &[Hint], prims: &mut Vec<(u32, Prim)>, now: Instant, moves: bool) {
        self.slides.tick(now);
        for hint in laid {
            let Hint::Segment { id, glass, rects, chosen } = hint else { continue };
            let Some(at) = self.slides.look(id) else { continue };
            let chosen = usize::from(*chosen);
            if !self.slides.moving().any(|k| k == id) && at.at.round() == chosen as f32 {
                continue;
            }
            let rects = shifted(prims, id, rects, chosen);
            let (rect, alpha) = at.plate(&rects);
            let drawn = Plate { rect, alpha, from: at.from_plate(&rects) }.prims(id, *glass);
            replace(prims, id, drawn);
        }
        for (id, chosen) in self.aims.drain(..) {
            self.slides.aim(id, chosen, now, moves);
        }
        self.moving = self.slides.moving().next().is_some();
    }

    /// Whether a plate moves: the window is drawn again for it.
    pub(super) fn moving(&self) -> bool {
        self.moving
    }
}

/// The segments' `rects` moved as the list moved the plate `id` in
/// `prims` (a list the Mac scrolls): by where the plate lies now minus the
/// rect of the `chosen` segment the frame laid it over.
fn shifted(prims: &[(u32, Prim)], id: &str, rects: &[RectF], chosen: usize) -> Vec<RectF> {
    let lies = prims.iter().find_map(|(_, p)| match p {
        Prim::Plate { id: of, rect, .. } if of == id => Some(*rect),
        _ => None,
    });
    let (dx, dy) = match (lies, rects.get(chosen)) {
        (Some(now), Some(laid)) => (now.x - laid.x, now.y - laid.y),
        _ => (0.0, 0.0),
    };
    rects.iter().map(|r| RectF { x: r.x + dx, y: r.y + dy, ..*r }).collect()
}

/// The glass `id` in `prims` (its lens, shadow and plate) drawn as `drawn`,
/// at its positions in the frame's list (what is more has none: `u32::MAX`).
fn replace(prims: &mut Vec<(u32, Prim)>, id: &str, drawn: Vec<Prim>) {
    let Some(at) = prims.iter().position(|(_, p)| matches!(p, Prim::Plate { id: of, .. } if of == id)) else { return };
    let mut from = at;
    let shadow = Prim::shadow_id(id, 0);
    if from > 0 && matches!(&prims[from - 1].1, Prim::Shadow { id: of, .. } if *of == shadow) {
        from -= 1;
    }
    let lens = format!("{id}-lens");
    if from > 0 && matches!(&prims[from - 1].1, Prim::Backdrop { id: of, .. } if *of == lens) {
        from -= 1;
    }
    let places: Vec<u32> = prims[from..=at].iter().map(|(pos, _)| *pos).collect();
    let placed = drawn.into_iter().enumerate().map(|(i, p)| (places.get(i).copied().unwrap_or(u32::MAX), p));
    prims.splice(from..=at, placed);
}

#[cfg(test)]
mod tests {
    //! T46, by the acceptance of T46 in the backlog: the Mac
    //! keeps a `nova_paint::Slides` by the glass's id; the frame with a new
    //! `chosen` aims it (at the first frame drawn after it came, with
    //! `AppFrame.motion` as `Motion::of_frame` was told), and the plate goes
    //! on the Mac's own clock, its prims `Plate::prims(id, glass)` in place
    //! of the glass's at rest; at 0, in the middle and at the end the same
    //! as the app's `Segments` locally.

    use super::super::tests::known;
    use super::super::Motion;
    use nova_anim::RectF;
    use nova_paint::slide::Plate;
    use nova_paint::{Glass, Ground, PlateStyle, Prim, SlideAt, Slides, TextStyle, Tint};
    use nova_remote_protocol::scene::{Lenient, Piece};
    use nova_remote_protocol::surface::Hint;
    use nova_theme::{Color, Mode, Theme};
    use std::time::{Duration, Instant};

    /// Three segments 40 px wide, and a second row under them.
    const ROW: [RectF; 3] = [RectF { x: 10.0, y: 4.0, w: 40.0, h: 26.0 }, RectF { x: 50.0, y: 4.0, w: 40.0, h: 26.0 }, RectF { x: 90.0, y: 4.0, w: 40.0, h: 26.0 }];
    const SORT: [RectF; 3] = [RectF { x: 10.0, y: 40.0, w: 40.0, h: 26.0 }, RectF { x: 50.0, y: 40.0, w: 40.0, h: 26.0 }, RectF { x: 90.0, y: 40.0, w: 40.0, h: 26.0 }];
    const SIZE: (f32, f32) = (400.0, 300.0);

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// The glass of a segment's plate, as the apps draw it.
    fn groove() -> Glass {
        let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        Glass::in_groove(26.0, Tint::Clear, &Ground::new(theme.palette(Mode::Light), false))
    }

    fn hint(id: &str, rects: &[RectF], chosen: u16) -> Hint {
        Hint::Segment { id: id.into(), glass: groove(), rects: rects.to_vec(), chosen }
    }

    /// A window: its card, then each control (its groove, its plate's
    /// prims `plate`, a label over each segment), then a piece more.
    fn window(controls: &[(&str, &[RectF], Vec<Prim>)]) -> Vec<Prim> {
        let c = Color::hex(0x336699);
        let mut out = vec![Prim::Plate { id: "card".into(), rect: RectF::new(0.0, 0.0, SIZE.0, SIZE.1), style: PlateStyle::fill(8.0, c, c) }];
        for (id, rects, plate) in controls {
            let groove = RectF::new(rects[0].x - 2.0, rects[0].y - 2.0, rects.len() as f32 * 40.0 + 4.0, 30.0);
            out.push(Prim::Plate { id: format!("{id}-groove"), rect: groove, style: PlateStyle::fill(15.0, c, c) });
            out.extend(plate.iter().cloned());
            let style = TextStyle { size: 13.0, weight: 600, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
            out.extend(rects.iter().map(|r| Prim::Text { pos: (r.x + 8.0, r.y + 6.0), text: "Вид".into(), style }));
        }
        out.push(Prim::Opacity(1.0));
        out
    }

    /// The frame as the app in the remote mode sends it: each plate at
    /// rest over its choice.
    fn sent(controls: &[(&str, &[RectF], usize)]) -> Vec<Piece> {
        let rest: Vec<(&str, &[RectF], Vec<Prim>)> = controls.iter().map(|(id, rects, chosen)| (*id, *rects, groove().prims(id, rects[*chosen]))).collect();
        window(&rest).into_iter().map(Piece::Prim).collect()
    }

    /// The client's side: frames from the server, the window drawn.
    struct Mac {
        motion: Motion,
        serial: u64,
        moves: bool,
        list: Vec<Piece>,
    }

    impl Mac {
        fn new(moves: bool) -> Self {
            Self { motion: Motion::default(), serial: 0, moves, list: Vec::new() }
        }

        /// A frame came with `hints` (none: the last kept) and `list`.
        fn frame(&mut self, hints: Option<&[Hint]>, list: Vec<Piece>) {
            self.serial += 1;
            self.list = list;
            let pieces = known(&self.list);
            let skipped = match hints {
                Some(hints) => self.motion.bind(&hints.iter().cloned().map(Lenient::Known).collect::<Vec<_>>(), &pieces),
                None => self.motion.keep(&pieces),
            };
            assert_eq!(skipped, [], "the harness: the hints lie on the frame");
            self.motion.of_frame(self.serial, self.moves, SIZE);
        }

        /// The window drawn at `now`, and whether it is asked again.
        fn drawn(&mut self, now: Instant) -> (Vec<Prim>, bool) {
            let mut prims: Vec<Prim> = self.list.iter().map(|p| p.prim(&mut |_| None).expect("no bitmaps here")).collect();
            self.motion.frame(&mut prims, now);
            (prims, self.motion.moving(now))
        }
    }

    /// The local path, `nova_app::slide::Segments` (which this crate cannot
    /// build on: it is `Slides` moved to each frame's time): a frame at
    /// `now` lays the control `key` with `chosen` where its plate is, then
    /// aims it at `chosen`.
    struct Local {
        slides: Slides<&'static str>,
        motion: bool,
    }

    impl Local {
        fn new(motion: bool) -> Self {
            Self { slides: Slides::default(), motion }
        }

        /// The plate of `key` in the frame at `now`, and whether a plate
        /// still moves after it.
        fn frame(&mut self, key: &'static str, rects: &[RectF], chosen: usize, now: Instant) -> (Plate, bool) {
            self.slides.tick(now);
            let at = self.slides.look(&key).unwrap_or(SlideAt { at: chosen as f32, speed: 0.0, alpha: 1.0, from: None });
            let (rect, alpha) = at.plate(rects);
            let plate = Plate { rect, alpha, from: at.from_plate(rects) };
            self.slides.aim(key, chosen, now, self.motion);
            (plate, self.slides.tick(now))
        }
    }

    /// The window as the local path draws it: `views` with its plate.
    fn local(plate: &Plate) -> Vec<Prim> {
        window(&[("views", &ROW, plate.prims("views", groove()))])
    }

    /// T46: a frame with a new choice sets the plate off on the Mac's
    /// clock: at the frame, in the middle and at the end the window is
    /// drawn as the app's `Segments` draw it locally (sliding, stretched
    /// and paler; with less motion dissolving from the old choice), drawn
    /// again while it moves, then at rest as the app laid it out.
    #[test]
    fn segment_matches_local() {
        for moves in [true, false] {
            let t0 = Instant::now();
            let mut mac = Mac::new(moves);
            let mut here = Local::new(moves);
            mac.frame(Some(&[hint("views", &ROW, 0)]), sent(&[("views", &ROW, 0)]));
            let (plate, _) = here.frame("views", &ROW, 0, t0);
            assert_eq!(mac.drawn(t0), (local(&plate), false), "motion {moves}: at rest before");
            let t1 = at(t0, 500);
            mac.frame(Some(&[hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
            let path: Vec<(u64, Plate, bool)> = [0, 16, 40, 80, 160, 320, 3000]
                .into_iter()
                .map(|ms| {
                    let (plate, moving) = here.frame("views", &ROW, 2, at(t1, ms));
                    (ms, plate, moving)
                })
                .collect();
            assert_eq!(path[0].1.rect, ROW[0], "the harness, motion {moves}: the frame of the new choice has the plate over the old one");
            let mid = path[2].1;
            if moves {
                assert!(mid.rect.x > ROW[0].x && mid.rect.x < ROW[2].x && mid.alpha < 1.0, "the harness: on its way: {mid:?}");
            } else {
                assert!(mid.rect == ROW[2] && mid.from.is_some(), "the harness: dissolving: {mid:?}");
            }
            assert_eq!(path[6].1, Plate { rect: ROW[2], alpha: 1.0, from: None }, "the harness, motion {moves}: at rest at the end");
            assert!(!path[6].2, "the harness, motion {moves}");
            for (ms, plate, moving) in path {
                let (prims, again) = mac.drawn(at(t1, ms));
                assert_eq!(prims, local(&plate), "motion {moves}: {ms} ms after the new choice came");
                assert_eq!(again, moving, "motion {moves}, {ms} ms: drawn again while it moves");
            }
        }
    }

    /// T46: the server's next frames while the plate slides (the same
    /// choice hinted again, or the hints kept) do not set it off again: it
    /// goes on as locally.
    #[test]
    fn segment_frames_on_its_way_do_not_restart_it() {
        let t0 = Instant::now();
        let mut mac = Mac::new(true);
        let mut here = Local::new(true);
        mac.frame(Some(&[hint("views", &ROW, 0)]), sent(&[("views", &ROW, 0)]));
        mac.drawn(t0);
        here.frame("views", &ROW, 0, t0);
        mac.frame(Some(&[hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
        for ms in [0, 16, 40, 60, 100, 160, 3000] {
            if ms == 40 {
                mac.frame(Some(&[hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
            }
            if ms == 100 {
                mac.frame(None, sent(&[("views", &ROW, 2)]));
            }
            let (plate, moving) = here.frame("views", &ROW, 2, at(t0, 500 + ms));
            assert_eq!(mac.drawn(at(t0, 500 + ms)), (local(&plate), moving), "{ms} ms after the new choice");
        }
    }

    /// T46: a new choice while the plate is on its way turns it from where
    /// it is, as locally.
    #[test]
    fn segment_new_choice_on_its_way_turns_from_where_it_is() {
        let t0 = Instant::now();
        let mut mac = Mac::new(true);
        let mut here = Local::new(true);
        mac.frame(Some(&[hint("views", &ROW, 0)]), sent(&[("views", &ROW, 0)]));
        mac.drawn(t0);
        here.frame("views", &ROW, 0, t0);
        mac.frame(Some(&[hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
        for ms in [0, 16, 40] {
            let (plate, moving) = here.frame("views", &ROW, 2, at(t0, 500 + ms));
            assert_eq!(mac.drawn(at(t0, 500 + ms)), (local(&plate), moving), "{ms} ms after the first choice");
        }
        mac.frame(Some(&[hint("views", &ROW, 1)]), sent(&[("views", &ROW, 1)]));
        for ms in [60, 76, 120, 3000] {
            let (plate, moving) = here.frame("views", &ROW, 1, at(t0, 500 + ms));
            assert_eq!(mac.drawn(at(t0, 500 + ms)), (local(&plate), moving), "{ms} ms after the first choice, the second at 60 ms");
        }
    }

    /// T46: controls are told apart by their glass's id: only the one whose
    /// choice changed slides, the other stays as the app laid it out.
    #[test]
    fn segment_only_the_changed_control_slides() {
        let t0 = Instant::now();
        let mut mac = Mac::new(true);
        let mut here = Local::new(true);
        let both = |sort: u16| [hint("views", &ROW, 1), hint("sort", &SORT, sort)];
        mac.frame(Some(&both(0)), sent(&[("views", &ROW, 1), ("sort", &SORT, 0)]));
        mac.drawn(t0);
        here.frame("sort", &SORT, 0, t0);
        mac.frame(Some(&both(2)), sent(&[("views", &ROW, 1), ("sort", &SORT, 2)]));
        let mut moved = false;
        for ms in [0, 16, 40, 80, 3000] {
            let (plate, moving) = here.frame("sort", &SORT, 2, at(t0, 500 + ms));
            moved |= plate.rect != SORT[2];
            let want = window(&[("views", &ROW, groove().prims("views", ROW[1])), ("sort", &SORT, plate.prims("sort", groove()))]);
            assert_eq!(mac.drawn(at(t0, 500 + ms)), (want, moving), "{ms} ms after the new choice of «sort»");
        }
        assert!(moved, "the harness: «sort» was on its way");
    }

    /// T46, guard: a control first seen is simply there, whatever its
    /// choice; nothing moves for it.
    #[test]
    fn segment_first_seen_is_simply_there() {
        let t0 = Instant::now();
        let mut mac = Mac::new(true);
        let list = sent(&[("views", &ROW, 2)]);
        mac.frame(Some(&[hint("views", &ROW, 2)]), list);
        for ms in [0, 16, 300] {
            let (prims, again) = mac.drawn(at(t0, ms));
            assert_eq!(prims, window(&[("views", &ROW, groove().prims("views", ROW[2]))]), "{ms} ms");
            assert!(!again, "{ms} ms: nothing to draw again");
        }
    }

    /// T46, guard: a control a frame does not have is forgotten: back with
    /// another choice, its plate is simply there (it does not slide from
    /// the old choice).
    #[test]
    fn segment_gone_is_forgotten() {
        let t0 = Instant::now();
        let mut mac = Mac::new(true);
        mac.frame(Some(&[hint("views", &ROW, 0)]), sent(&[("views", &ROW, 0)]));
        mac.drawn(t0);
        mac.frame(Some(&[]), sent(&[]));
        mac.drawn(at(t0, 100));
        mac.frame(Some(&[hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
        for ms in [200, 216, 260] {
            let (prims, again) = mac.drawn(at(t0, ms));
            assert_eq!(prims, window(&[("views", &ROW, groove().prims("views", ROW[2]))]), "{ms} ms");
            assert!(!again, "{ms} ms");
        }
    }

    mod t46b {
        //! T46b, by the acceptance of T46b in the backlog: the
        //! plate of a segment inside a list the Mac scrolls itself goes with
        //! the list (its shift is where its plate lies in the list now minus
        //! the hint's rect of the chosen segment; every segment's rect moves
        //! by it), and a plate at rest is not replaced. Drawn through the
        //! whole `Motion` (the scroll's clock, then the segment's), the Mac
        //! scrolling without a new frame of the server.

        use super::*;
        use super::super::super::{Input, Route};
        use nova_paint::hint::Axis;
        use nova_remote_protocol::input::ScrollSource;

        /// The window's body «body» the Mac scrolls (Мониторинг in a
        /// narrow window, «Процессы»: the filter inside it): seen over the
        /// whole window, everything but its card and its last piece.
        const BODY: RectF = RectF { x: 0.0, y: 0.0, w: 400.0, h: 300.0 };
        const IN_BODY: (f32, f32) = (200.0, 150.0);

        fn body(list: &[Piece]) -> Hint {
            Hint::Scroll { key: "body".into(), axis: Axis::Vertical, range: (1, list.len() as u32 - 1), view: BODY, laid: 0.0, max: 400.0, serial: 0, stiff: false }
        }

        impl Mac {
            /// A notch of the wheel over the body at `now`.
            fn notch(&mut self, now: Instant, dy: f32) {
                let route = self.motion.input(Input::Wheel { pos: IN_BODY, by: (0.0, dy), source: ScrollSource::Wheel, stop: false }, now);
                assert_eq!(route, Route::Own, "the harness: the wheel over the body is the Mac's");
            }
        }

        /// How far down the body's first label is drawn in `drawn` from
        /// where `rest` has it.
        fn label_down(drawn: &[Prim], rest: &[Prim]) -> f32 {
            let first = |ps: &[Prim]| ps.iter().find_map(|p| if let Prim::Text { pos, .. } = p { Some(pos.1) } else { None }).expect("a label");
            first(drawn) - first(rest)
        }

        /// The window `prims` with its body (all but the card and the last
        /// piece) drawn `by` further down.
        fn scrolled(mut prims: Vec<Prim>, by: f32) -> Vec<Prim> {
            let end = prims.len() - 1;
            for p in &mut prims[1..end] {
                nova_shell_ui::shift_prim(p, by);
            }
            prims
        }

        /// Within this the Mac draws a prim where the app would (1/256 px):
        /// the plate's shift is taken from where it lies, not from the
        /// scroll's offset, and may differ from it by a rounding.
        const EPS: f32 = 1.0 / 256.0;

        /// `drawn` as `want`, the prims' places along y within [`EPS`].
        fn same(drawn: &[Prim], want: &[Prim], what: &str) {
            assert_eq!(drawn.len(), want.len(), "{what}: the prims drawn: {drawn:?}");
            fn y(p: &mut Prim) -> Option<&mut f32> {
                match p {
                    Prim::Plate { rect, .. } | Prim::Backdrop { rect, .. } => Some(&mut rect.y),
                    Prim::Shadow { frame, .. } => Some(&mut frame.y),
                    Prim::Text { pos, .. } => Some(&mut pos.1),
                    _ => None,
                }
            }
            for (i, (d, w)) in drawn.iter().zip(want).enumerate() {
                let (mut d, mut w) = (d.clone(), w.clone());
                let wy = y(&mut w).map(|v| *v);
                if let (Some(dy), Some(wy)) = (y(&mut d), wy) {
                    assert!((*dy - wy).abs() <= EPS, "{what}: prim {i} at y {dy}, {wy} wanted");
                    *dy = wy;
                }
                assert_eq!(d, w, "{what}: prim {i}");
            }
        }

        /// `prims` with its prims `from..to` drawn `by` further down.
        fn scrolled_in(mut prims: Vec<Prim>, (from, to): (usize, usize), by: f32) -> Vec<Prim> {
            for p in &mut prims[from..to] {
                nova_shell_ui::shift_prim(p, by);
            }
            prims
        }

        /// T46b: a segment at rest inside the body; the Mac scrolls it, no
        /// new frame of the server comes: the plate goes with its labels
        /// and its groove, at every frame and at rest after.
        #[test]
        fn t46b_plate_at_rest_rides_the_mac_scroll_with_its_labels() {
            for moves in [true, false] {
                let t0 = Instant::now();
                let mut mac = Mac::new(moves);
                let list = sent(&[("views", &ROW, 1)]);
                let body = body(&list);
                mac.frame(Some(&[body, hint("views", &ROW, 1)]), list);
                let rest = window(&[("views", &ROW, groove().prims("views", ROW[1]))]);
                assert_eq!(mac.drawn(t0).0, rest, "motion {moves}: before the wheel, as the app laid it out");
                mac.notch(at(t0, 10), 40.0);
                let mut moved = false;
                for ms in [10, 26, 42, 90, 200, 3000] {
                    let (prims, _) = mac.drawn(at(t0, ms));
                    let by = label_down(&prims, &rest);
                    moved |= by.abs() > 1.0;
                    same(&prims, &scrolled(rest.clone(), by), &format!("motion {moves}, {ms} ms after the wheel: the plate goes with its labels ({by} px)"));
                }
                assert!(moved, "the harness, motion {moves}: the Mac scrolled the body");
                let (prims, again) = mac.drawn(at(t0, 3016));
                assert!(!again, "motion {moves}: at rest after, nothing to draw again");
                let by = label_down(&prims, &rest);
                same(&prims, &scrolled(rest, by), &format!("motion {moves}: at rest after the scroll"));
            }
        }

        /// T46b: a new choice comes, then the Mac scrolls the body while
        /// the plate slides (or dissolves with less motion): the plate is
        /// where the app's `Segments` would have it, moved with its labels.
        #[test]
        fn t46b_sliding_plate_rides_the_mac_scroll_with_its_labels() {
            for moves in [true, false] {
                let t0 = Instant::now();
                let mut mac = Mac::new(moves);
                let mut here = Local::new(moves);
                let first = sent(&[("views", &ROW, 0)]);
                let body = body(&first);
                mac.frame(Some(&[body.clone(), hint("views", &ROW, 0)]), first);
                mac.drawn(t0);
                here.frame("views", &ROW, 0, t0);
                let t1 = at(t0, 500);
                mac.frame(Some(&[body, hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
                mac.notch(t1, 40.0);
                let mut moved = false;
                let mut on_its_way = false;
                for ms in [0, 16, 40, 80, 160, 320, 3000] {
                    let (plate, _) = here.frame("views", &ROW, 2, at(t1, ms));
                    on_its_way |= plate != Plate { rect: ROW[2], alpha: 1.0, from: None };
                    let want = local(&plate);
                    let (prims, _) = mac.drawn(at(t1, ms));
                    let by = label_down(&prims, &want);
                    moved |= by.abs() > 1.0 && plate.rect != ROW[2];
                    same(&prims, &scrolled(want, by), &format!("motion {moves}, {ms} ms after the new choice: the plate goes with its labels ({by} px)"));
                }
                assert!(on_its_way, "the harness, motion {moves}: the plate was on its way");
                assert!(moved, "the harness, motion {moves}: the body was scrolled while the plate was on its way");
            }
        }

        /// T46b, guard: a plate at rest is not replaced: the frame's own
        /// prims of it are drawn as the app sent them (here of another
        /// glass than the hint's), at once and later.
        #[test]
        fn t46b_plate_at_rest_is_drawn_as_sent() {
            let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
            let theirs = Glass::in_groove(26.0, Tint::Clear, &Ground::new(theme.palette(Mode::Dark), false));
            assert_ne!(theirs.prims("views", ROW[1]), groove().prims("views", ROW[1]), "the harness: the frame's plate differs from the hint's glass");
            let rest = window(&[("views", &ROW, theirs.prims("views", ROW[1]))]);
            let t0 = Instant::now();
            let mut mac = Mac::new(true);
            mac.frame(Some(&[hint("views", &ROW, 1)]), rest.iter().cloned().map(Piece::Prim).collect());
            for ms in [0, 16, 300] {
                let (prims, again) = mac.drawn(at(t0, ms));
                assert_eq!(prims, rest, "{ms} ms: the plate at rest as the app sent it");
                assert!(!again, "{ms} ms");
            }
        }

        /// T46b, guard: a plate at rest after it slid is not replaced
        /// either: the server's next frame (its plate of another glass than
        /// the hint's) is drawn as the app sent it.
        #[test]
        fn t46b_plate_at_rest_after_its_slide_is_drawn_as_sent() {
            let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
            let theirs = Glass::in_groove(26.0, Tint::Clear, &Ground::new(theme.palette(Mode::Dark), false));
            let t0 = Instant::now();
            let mut mac = Mac::new(true);
            mac.frame(Some(&[hint("views", &ROW, 0)]), sent(&[("views", &ROW, 0)]));
            mac.drawn(t0);
            mac.frame(Some(&[hint("views", &ROW, 2)]), sent(&[("views", &ROW, 2)]));
            for ms in [500, 516, 560, 3500] {
                mac.drawn(at(t0, ms));
            }
            let (_, again) = mac.drawn(at(t0, 3516));
            assert!(!again, "the harness: the slide is over");
            let rest = window(&[("views", &ROW, theirs.prims("views", ROW[2]))]);
            mac.frame(Some(&[hint("views", &ROW, 2)]), rest.iter().cloned().map(Piece::Prim).collect());
            for ms in [3600, 3616, 4000] {
                let (prims, again) = mac.drawn(at(t0, ms));
                assert_eq!(prims, rest, "{ms} ms: the plate at rest as the app sent it");
                assert!(!again, "{ms} ms");
            }
        }

        /// T46b, guard: a plate outside the list the Mac scrolls does not go
        /// with it: «views» above the body slides where the app's
        /// `Segments` would have it, unmoved; «sort» inside the body goes
        /// with its labels.
        #[test]
        fn t46b_plate_outside_the_scroll_stays() {
            for moves in [true, false] {
                let t0 = Instant::now();
                let mut mac = Mac::new(moves);
                let mut here = Local::new(moves);
                let frame = |views: usize| {
                    let list = sent(&[("views", &ROW, views), ("sort", &SORT, 0)]);
                    let from = list.iter().position(|p| matches!(p, Piece::Prim(Prim::Plate { id, .. }) if id == "sort-groove")).expect("the sort's groove") as u32;
                    let body = Hint::Scroll { key: "body".into(), axis: Axis::Vertical, range: (from, list.len() as u32 - 1), view: BODY, laid: 0.0, max: 400.0, serial: 0, stiff: false };
                    (list, [body, hint("views", &ROW, views as u16), hint("sort", &SORT, 0)])
                };
                let (list, hints) = frame(0);
                mac.frame(Some(&hints), list);
                mac.drawn(t0);
                here.frame("views", &ROW, 0, t0);
                let t1 = at(t0, 500);
                let (list, hints) = frame(2);
                mac.frame(Some(&hints), list);
                mac.notch(t1, 40.0);
                let mut moved = false;
                for ms in [0, 16, 40, 80, 160, 320, 3000] {
                    let (plate, _) = here.frame("views", &ROW, 2, at(t1, ms));
                    let want = window(&[("views", &ROW, plate.prims("views", groove())), ("sort", &SORT, groove().prims("sort", SORT[0]))]);
                    let from = want.iter().position(|p| matches!(p, Prim::Plate { id, .. } if id == "sort-groove")).expect("the sort's groove");
                    let (prims, _) = mac.drawn(at(t1, ms));
                    let last = |ps: &[Prim]| ps.iter().rev().find_map(|p| if let Prim::Text { pos, .. } = p { Some(pos.1) } else { None }).expect("a label");
                    let by = last(&prims) - last(&want);
                    moved |= by.abs() > 1.0 && plate.rect != ROW[2];
                    let end = want.len() - 1;
                    same(&prims, &scrolled_in(want, (from, end), by), &format!("motion {moves}, {ms} ms: «views» unmoved, «sort» with the body ({by} px)"));
                }
                assert!(moved, "the harness, motion {moves}: the body was scrolled while «views» was on its way");
            }
        }
    }
}
