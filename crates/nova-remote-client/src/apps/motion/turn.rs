// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A Settings page turning (`Hint::Turn`). It lies on its frame by the
//! range of the new page. The client turns it on its own clock from the
//! frame's coming (its first draw after it), `ago_ms` on, by the same
//! `settings::turn::at` Settings draws it from; the server's next frames
//! carry the same event, which goes on rather than over again. The page
//! left comes as a frame's body does, each picture by the hash of its
//! pixels, drawn from the client's cache; one not there yet (or a piece
//! this client cannot read) is left out, and the turn goes on without it.

use super::{range, span, Paint, Skip};
use nova_anim::clock;
use nova_paint::hint::HintKind;
use nova_paint::{Bitmap, Prim};
use nova_remote_protocol::scene::{BitmapRef, Lenient, Piece};
use nova_remote_protocol::surface::Hint;
use nova_shell_ui::settings::turn::{self, IN};
use std::time::Instant;

/// Whether the `page` lies in a list of `len` pieces.
pub(super) fn lies(page: (u32, u32), len: usize) -> Result<(), Skip> {
    range(HintKind::Turn, page, len)
}

/// The turn running on the Mac's clock: its event, when it came and how
/// far the server's turn was then (seconds of motion).
#[derive(Debug)]
struct Run {
    event: u32,
    came: Instant,
    ago: f32,
}

impl Run {
    /// Seconds of motion into the turn at `now`.
    fn t(&self, now: Instant) -> f32 {
        self.ago + clock::between(self.came, now)
    }
}

/// The page turning in one window.
#[derive(Debug, Default)]
pub(super) struct Clock {
    run: Option<Run>,
}

impl Clock {
    /// `prims` (the frame at rest, each at its position in its list) as
    /// the turn among the `laid` hints draws it at `now`, the pictures of
    /// the page left from `paint`'s cache (without it, none); a new event
    /// starts its clock here. The page is the prims of its positions that
    /// are drawn: one left out (a picture not here yet) is not turned, the
    /// rest are.
    pub(super) fn frame(&mut self, laid: &[Hint], prims: &mut Vec<(u32, Prim)>, now: Instant, paint: Option<&mut Paint<'_>>) {
        let Some(Hint::Turn { event, ago_ms, page, area, side, leaving }) = laid.iter().find(|h| h.kind() == HintKind::Turn) else {
            self.run = None;
            return;
        };
        if !matches!(&self.run, Some(run) if run.event == *event) {
            self.run = Some(Run { event: *event, came: now, ago: seconds(*ago_ms) });
        }
        let Some(run) = &self.run else { return };
        let t = run.t(now);
        if t >= IN.as_secs_f32() {
            return;
        }
        let page = span(prims, *page);
        let after = prims.split_off(page.end);
        let turning: Vec<Prim> = prims.split_off(page.start).into_iter().map(|(_, prim)| prim).collect();
        let turned = turn::at(t, &left(leaving, paint), &turning, 0..turning.len(), *area, *side);
        prims.extend(turned.into_iter().map(|prim| (u32::MAX, prim)));
        prims.extend(after);
    }

    /// Whether the turn among the `laid` hints moves at `now`.
    pub(super) fn moving(&self, laid: &[Hint], now: Instant) -> bool {
        let Some(Hint::Turn { event, ago_ms, .. }) = laid.iter().find(|h| h.kind() == HintKind::Turn) else { return false };
        let t = match &self.run {
            Some(run) if run.event == *event => run.t(now),
            _ => seconds(*ago_ms),
        };
        t < IN.as_secs_f32()
    }
}

/// The prims of the page left: its pictures from `paint`'s cache, one not
/// there and a piece this client cannot read left out.
fn left(leaving: &[Lenient<Piece>], paint: Option<&mut Paint<'_>>) -> Vec<Prim> {
    let mut none = |_: &BitmapRef| None;
    let bitmap_of: &mut dyn FnMut(&BitmapRef) -> Option<Bitmap> = match paint {
        Some(paint) => &mut *paint.bitmap,
        None => &mut none,
    };
    leaving.iter().filter_map(|piece| piece.known()?.prim(bitmap_of)).collect()
}

/// `ms` milliseconds of the server's turn, in seconds.
fn seconds(ms: u32) -> f32 {
    ms as f32 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::super::tests::known;
    use super::super::Motion;
    use nova_anim::RectF;
    use nova_paint::{PlateStyle, Prim};
    use nova_remote_protocol::surface::Hint;
    use nova_remote_protocol::scene::{Lenient, Piece};
    use nova_shell_ui::settings::turn::{self, IN};
    use nova_theme::Color;
    use std::time::{Duration, Instant};

    /// Right of the sidebar: the title band and the page.
    const AREA: RectF = RectF { x: 200.0, y: 0.0, w: 600.0, h: 500.0 };
    /// The new page's positions in the frame's list.
    const PAGE: (u32, u32) = (2, 5);

    fn plate(id: &str, x: f32, y: f32) -> Prim {
        let c = Color::hex(0x336699);
        Prim::Plate { id: id.into(), rect: RectF::new(x, y, 100.0, 30.0), style: PlateStyle::fill(4.0, c, c) }
    }

    /// A frame of Settings at rest, as the server sends it while a page
    /// turns: the sidebar's two plates, the page (two rows and a fade of
    /// its own) at `PAGE`, the title strip's plate after it.
    fn rest() -> Vec<Prim> {
        vec![plate("side", 0.0, 0.0), plate("side-row", 10.0, 60.0), plate("row", 220.0, 100.0), Prim::Opacity(0.5), plate("row-2", 220.0, 140.0), plate("strip", 0.0, 0.0)]
    }

    fn list() -> Vec<Lenient<Piece>> {
        known(&rest().into_iter().map(Piece::Prim).collect::<Vec<_>>())
    }

    /// The page left, as Settings puts it: renamed, as `turn::at` takes it.
    fn leaving() -> Vec<Prim> {
        turn::renamed(vec![plate("row", 220.0, 80.0), plate("row-3", 220.0, 120.0)])
    }

    fn hint(event: u32, ago_ms: u32, side: f32) -> Lenient<Hint> {
        let leaving = known(&leaving().into_iter().map(Piece::Prim).collect::<Vec<_>>());
        Lenient::Known(Hint::Turn { event, ago_ms, page: PAGE, area: AREA, side, leaving })
    }

    /// The frame Settings draws locally `ms` into the turn (its
    /// `Turn::frame` is `turn::at`: nova-settings-app turn.rs,
    /// `a_turn_draws_the_frames_of_the_shells_turn`).
    fn local(ms: u64, side: f32) -> Vec<Prim> {
        let t = Duration::from_millis(ms).as_secs_f32();
        turn::at(t, &leaving(), &rest(), PAGE.0 as usize..PAGE.1 as usize, AREA, side)
    }

    /// The window's frame drawn by the client at `now`.
    fn drawn(motion: &mut Motion, now: Instant) -> Vec<Prim> {
        let mut prims = rest();
        motion.frame(&mut prims, now);
        prims
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    /// T39: the client turns the page itself on its own clock from the
    /// frame's coming (its first draw after it), `ago_ms` being how far the
    /// server's turn was when it laid the frame out: its frames at the
    /// start, in the middle and at the end are those of Settings locally,
    /// from below, from above and in place; the window is drawn again while
    /// it turns and at rest after [`IN`].
    #[test]
    fn turn_matches_local_settings() {
        let in_ms = IN.as_millis() as u64;
        for side in [1.0, -1.0, 0.0] {
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[hint(1, 0, side)], &list()), [], "the turn lies on its frame");
            let t0 = Instant::now();
            for ms in [0, 16, 70, 150, 299, 300, 400] {
                assert_eq!(drawn(&mut motion, at(t0, ms)), local(ms, side), "side {side}, {ms} ms");
                assert_eq!(motion.moving(at(t0, ms)), ms < in_ms, "side {side}, {ms} ms: drawn again while it turns");
            }
        }
        // `ago_ms` (eighths of a second, so the sums are exact): the turn
        // goes on from where the server's was.
        let mut motion = Motion::default();
        motion.bind(&[hint(1, 125, 1.0)], &list());
        let t0 = Instant::now();
        for ms in [0, 125, 250] {
            assert_eq!(drawn(&mut motion, at(t0, ms)), local(125 + ms, 1.0), "125 ms ago, then {ms} ms");
        }
        assert!(!motion.moving(at(t0, 250)), "over by then");
    }

    /// T39: the server's next frames carry the same turn (the same event):
    /// it goes on, not over again from the start, nor does a frame that
    /// keeps the hints; a new event is a new turn, from its own `ago_ms`.
    #[test]
    fn the_same_event_does_not_restart() {
        let mut motion = Motion::default();
        motion.bind(&[hint(7, 0, 1.0)], &list());
        let t0 = Instant::now();
        assert_eq!(drawn(&mut motion, t0), local(0, 1.0));
        assert_eq!(motion.keep(&list()), [], "a frame that keeps the hints");
        assert_eq!(drawn(&mut motion, at(t0, 125)), local(125, 1.0), "goes on after a frame that kept the hints");
        motion.bind(&[hint(7, 125, 1.0)], &list());
        assert_eq!(drawn(&mut motion, at(t0, 250)), local(250, 1.0), "goes on after the same event again");
        assert!(motion.moving(at(t0, 250)));
        motion.bind(&[hint(8, 0, -1.0)], &list());
        let t1 = at(t0, 250);
        assert_eq!(drawn(&mut motion, t1), local(0, -1.0), "a new event: a new turn from its start");
        assert_eq!(drawn(&mut motion, at(t1, 125)), local(125, -1.0));
    }

    // T44b: the old page's pictures (the wallpapers' miniatures) come in
    // `leaving` by the hash of their pixels, as the frame's body has them
    // (`Vec<Lenient<Piece>>`), and the client draws each from its cache.
    // The hint is read off the wire, as the client gets it from the
    // daemon, so these tests do not name the type `leaving` is held in.

    mod t44b {
        use super::super::super::{Motion, Paint};
        use super::{at, list, plate, rest, AREA, PAGE};
        use crate::local::testkit::Mono;
        use nova_anim::RectF;
        use nova_paint::{Bitmap, Prim};
        use nova_remote_protocol::surface::Hint;
        use nova_remote_protocol::scene::{BitmapRef, Lenient, Piece};
        use nova_remote_protocol::{wire, BlobId};
        use nova_shell_ui::settings::turn::{self, IN};
        use nova_theme::{Mode, Theme};
        use serde::Serialize;
        use std::sync::OnceLock;
        use std::time::{Duration, Instant};

        /// `Hint::Turn` as the daemon sends it: `leaving` in the form of a
        /// frame's body.
        #[derive(Serialize)]
        enum WireHint {
            Turn { event: u32, ago_ms: u32, page: (u32, u32), area: RectF, side: f32, leaving: Vec<Lenient<Piece>> },
        }

        const PIXELS: [u8; 16] = [200; 16];

        /// The miniature's pixels, as the client's cache gives them back:
        /// the same [`Bitmap`] every time (two bitmaps are equal only when
        /// they are the same one).
        fn picture() -> Bitmap {
            static PICTURE: OnceLock<Bitmap> = OnceLock::new();
            PICTURE.get_or_init(|| Bitmap::new(2, 2, PIXELS.to_vec())).clone()
        }

        /// The miniature by the hash of its pixels, as the daemon names it.
        fn picture_ref() -> BitmapRef {
            BitmapRef { width: 2, height: 2, blob: BlobId::of(&PIXELS) }
        }

        /// The page left, with a miniature between its rows: renamed, as
        /// Settings leaves it and `turn::at` takes it.
        fn pictured() -> Vec<Prim> {
            let miniature = Prim::Bitmap { rect: RectF::new(240.0, 110.0, 2.0, 2.0), bitmap: picture(), src: None };
            turn::renamed(vec![plate("row", 220.0, 80.0), miniature, plate("row-3", 220.0, 140.0)])
        }

        /// [`pictured`] without its miniature: the page left before the
        /// picture has come.
        fn without_picture() -> Vec<Prim> {
            pictured().into_iter().filter(|p| !matches!(p, Prim::Bitmap { .. })).collect()
        }

        /// `prims` as the daemon puts them in `leaving`: a picture by its hash.
        fn pieces(prims: &[Prim]) -> Vec<Lenient<Piece>> {
            prims.iter().map(|p| Lenient::Known(Piece::of(p, &mut |_| picture_ref().blob))).collect()
        }

        /// The turn with `leaving`, read as the client reads it off the wire.
        fn wired(event: u32, leaving: Vec<Lenient<Piece>>) -> Lenient<Hint> {
            let bytes = wire::encode(&WireHint::Turn { event, ago_ms: 0, page: PAGE, area: AREA, side: 1.0, leaving }).unwrap();
            wire::decode(&bytes).expect("a hint reads, known or not")
        }

        /// What Settings draws locally `ms` into the turn from `leaving`.
        fn local(ms: u64, leaving: &[Prim]) -> Vec<Prim> {
            let t = Duration::from_millis(ms).as_secs_f32();
            turn::at(t, leaving, &rest(), PAGE.0 as usize..PAGE.1 as usize, AREA, 1.0)
        }

        fn theme() -> Theme {
            Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap()
        }

        /// The window's frame drawn at `now` with the client's cache of
        /// pictures `cache` (what [`Paint::bitmap`] gives).
        fn drawn_with(motion: &mut Motion, now: Instant, cache: &mut dyn FnMut(&BitmapRef) -> Option<Bitmap>) -> Vec<Prim> {
            let theme = theme();
            let mut prims = rest();
            let mut paint = Paint { theme: &theme, mode: Mode::Light, size: (800.0, 500.0), m: &mut Mono, bitmap: cache };
            motion.frame_in(&mut prims, now, Some(&mut paint));
            prims
        }

        /// T44b: a picture in `leaving` comes by the hash of its pixels and
        /// is drawn from the client's cache: the turn's frames at the start,
        /// in the middle and at the end are Settings' own with the picture
        /// in its place, and the cache is asked for that very picture.
        #[test]
        fn turn_leaving_pictures_come_from_the_cache() {
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[wired(1, pieces(&pictured()))], &list()), [], "the turn with a picture in leaving reads and lies on its frame");
            assert!(matches!(motion.laid(), [Hint::Turn { .. }]), "the turn is kept: {:?}", motion.laid());
            let t0 = Instant::now();
            let mut asked = Vec::new();
            let mut cache = |r: &BitmapRef| {
                asked.push(*r);
                (*r == picture_ref()).then(picture)
            };
            for ms in [0, 16, 70, 150, 299, 300] {
                assert_eq!(drawn_with(&mut motion, at(t0, ms), &mut cache), local(ms, &pictured()), "{ms} ms: the page left with its picture");
            }
            assert!(!asked.is_empty(), "the picture is taken from the cache");
            assert!(asked.iter().all(|r| *r == picture_ref()), "by its hash, nothing else: {asked:?}");
        }

        /// T44b: a picture that has not come yet is left out of the page
        /// left, as a frame's placeholder is (`scene.rs`): the turn goes on
        /// without it rather than waiting at rest, and the picture shows in
        /// its place once it is in the cache, the turn not over again. So
        /// is a piece of a kind this build does not know, and a frame drawn
        /// without the cache at hand (`Motion::frame`).
        #[test]
        fn a_picture_not_come_yet_is_left_out_of_the_turn() {
            let mut leaving = pieces(&pictured());
            leaving.insert(1, Lenient::Unknown);
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[wired(2, leaving)], &list()), [], "the turn reads and lies on its frame");
            let t0 = Instant::now();
            let mut none = |_: &BitmapRef| None;
            for ms in [0, 70] {
                assert_eq!(drawn_with(&mut motion, at(t0, ms), &mut none), local(ms, &without_picture()), "{ms} ms: on, without the picture");
                assert!(motion.moving(at(t0, ms)), "{ms} ms: it turns meanwhile");
            }
            let mut prims = rest();
            motion.frame(&mut prims, at(t0, 100));
            assert_eq!(prims, local(100, &without_picture()), "drawn without the cache: on, without the picture");
            let mut cache = |r: &BitmapRef| (*r == picture_ref()).then(picture);
            assert_eq!(drawn_with(&mut motion, at(t0, 150), &mut cache), local(150, &pictured()), "the picture came: in its place, the turn going on");
            let over = IN.as_millis() as u64;
            assert_eq!(drawn_with(&mut motion, at(t0, over), &mut cache), rest(), "at rest at IN");
            assert!(!motion.moving(at(t0, over)));
        }
    }
}
