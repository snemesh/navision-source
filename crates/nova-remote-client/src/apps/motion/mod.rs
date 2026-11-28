// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The hints of an app's frame: what moves in the window on the Mac's own
//! clock (a button's press, a segment's plate, a list's scroll, a
//! Settings page turning, the launcher's wave), so it answers the person
//! at once instead of after the server's next frames (`docs/REMOTE.md`).
//!
//! A hint lies on its frame by the glass it names (a `Prim::Plate` of that
//! id) or by its range of positions in the frame's list. One that does not
//! lie (its glass is not there, its range runs past the end) is left out
//! and the frame is drawn as it is; a hint of a kind this client does not
//! know (a newer server) is left out too and said once. The app logs what
//! [`Motion::bind`] says was left out (debug: the kind, the window, why).

mod press;
mod scroll;
mod segment;
mod turn;
mod wave;

use nova_paint::hint::HintKind;
use nova_paint::{Bitmap, Measure, Prim};
use nova_remote_protocol::input::ScrollSource;
use nova_remote_protocol::scene::{BitmapRef, Lenient, Piece};
use nova_remote_protocol::surface::Hint;
use nova_theme::{Mode, Theme};
use std::ops::Range;
use std::time::Instant;

pub use scroll::At;

/// A hint left out of a frame, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    /// A range of its positions runs past the end of the frame's list.
    PastEnd { kind: HintKind, range: (u32, u32), len: usize },
    /// The glass it names is not in the frame.
    NoGlass { kind: HintKind, id: String },
    /// A kind this client does not know: said once.
    Unknown,
}

/// The person's input over an app's window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Input {
    /// The mouse button went down at `pos` (the window's logical points).
    Press { pos: (f32, f32) },
    /// The mouse button went up: the glass button it pressed springs back.
    Release,
    /// The wheel or the trackpad moved by `by` at `pos`; `source` says
    /// which (a wheel's notch or fingers on the trackpad), `stop` that the
    /// fingers left the trackpad (the gesture's end: inertia may start).
    Wheel { pos: (f32, f32), by: (f32, f32), source: ScrollSource, stop: bool },
}

/// Where an [`Input`] goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The client answers it itself (a press, a scroll of its own).
    Own,
    /// To the server, as before.
    Server,
}

/// What a motion that redraws a part of the app's own (the launcher's
/// icons in its wave) draws it with: the session's theme and mode, the
/// window's size in logical points, the text's measure and the pictures by
/// their hash.
pub struct Paint<'a> {
    pub theme: &'a Theme,
    pub mode: Mode,
    pub size: (f32, f32),
    pub m: &'a mut dyn Measure,
    pub bitmap: &'a mut dyn FnMut(&BitmapRef) -> Option<Bitmap>,
}

/// The hints of one window, as they lie on its last frame.
#[derive(Debug, Default)]
pub struct Motion {
    laid: Vec<Hint>,
    /// A hint of an unknown kind was said already.
    told_unknown: bool,
    /// A Settings page turning on the Mac's clock.
    turn: turn::Clock,
    /// The launcher's wave on the Mac's clock.
    wave: wave::Clock,
    /// The glass buttons pressed on the Mac's clock.
    press: press::Clock,
    /// The lists scrolled on the Mac's clock.
    scroll: scroll::Clock,
    /// The segments' plates slid on the Mac's clock.
    segment: segment::Clock,
}

impl Motion {
    /// The hints of a new frame, `list` being its pieces: those that lie
    /// on it are kept, what was left out is returned for the log.
    pub fn bind(&mut self, hints: &[Lenient<Hint>], list: &[Lenient<Piece>]) -> Vec<Skip> {
        let mut skipped = Vec::new();
        self.laid.clear();
        for hint in hints {
            match hint {
                Lenient::Known(hint) => match lies(hint, list) {
                    Ok(()) => self.laid.push(hint.clone()),
                    Err(skip) => skipped.push(skip),
                },
                Lenient::Unknown if !self.told_unknown => {
                    self.told_unknown = true;
                    skipped.push(Skip::Unknown);
                }
                Lenient::Unknown => {}
            }
        }
        self.press.lay(&self.laid, list);
        self.segment.lay(&self.laid);
        skipped
    }

    /// A new frame that kept the last hints: those that no longer lie on
    /// its `list` are left out and returned for the log. Only the hints
    /// that lay are looked at again, so one left out is said once.
    pub fn keep(&mut self, list: &[Lenient<Piece>]) -> Vec<Skip> {
        let mut skipped = Vec::new();
        self.laid.retain(|hint| match lies(hint, list) {
            Ok(()) => true,
            Err(skip) => {
                skipped.push(skip);
                false
            }
        });
        self.press.lay(&self.laid, list);
        self.segment.lay(&self.laid);
        skipped
    }

    /// The hints that lay on the last frame, in the frame's order.
    pub fn laid(&self) -> &[Hint] {
        &self.laid
    }

    /// The window's frame drawn now (its prims in the order of its list),
    /// the hints' motions put in: a page turning, without the pictures of
    /// the page left; the rest stays as the app laid it out. The launcher's
    /// wave runs its clock but stays at rest: it is drawn by
    /// [`Motion::frame_in`].
    pub fn frame(&mut self, prims: &mut Vec<Prim>, now: Instant) {
        self.frame_in(prims, now, None);
    }

    /// [`Motion::frame`], the launcher's wave and the pictures of a page
    /// left drawn with `paint`.
    pub fn frame_in(&mut self, prims: &mut Vec<Prim>, now: Instant, paint: Option<&mut Paint<'_>>) {
        let mut placed: Vec<(u32, Prim)> = (0..).zip(std::mem::take(prims)).collect();
        self.frame_at(&mut placed, now, paint);
        prims.extend(placed.into_iter().map(|(_, prim)| prim));
    }

    /// [`Motion::frame_in`] of the prims the window draws, each with its
    /// position in the frame's list, ascending (a piece this client cannot
    /// read and a picture not here yet left out): the hints find their
    /// ranges by these positions. A prim a motion puts in has none
    /// (`u32::MAX`); the motions run in turn, and only the first that puts
    /// prims in sees the positions ascending (a window has one of them: a
    /// Settings page turning or the launcher's wave). The lists' scroll
    /// moves prims in place before them, a segment's plate and then a
    /// pressed glass are put in after them (at its plate as the list has
    /// it now).
    #[allow(clippy::ptr_arg)] // a `Vec`: the motions put prims in and take them out
    pub fn frame_at(&mut self, prims: &mut Vec<(u32, Prim)>, now: Instant, mut paint: Option<&mut Paint<'_>>) {
        self.scroll.frame(prims, now);
        self.turn.frame(&self.laid, prims, now, paint.as_deref_mut());
        self.wave.frame(&self.laid, prims, now, paint);
        self.segment.frame(&self.laid, prims, now, self.scroll.moves);
        self.press.frame(&self.laid, prims, now);
    }

    /// Whether a hint moves at `now`: the window is drawn again for it.
    pub fn moving(&self, now: Instant) -> bool {
        self.turn.moving(&self.laid, now) || self.wave.moving(&self.laid, now) || self.press.moving() || self.scroll.moving() || self.segment.moving()
    }

    /// Whether a wheel at `pos` scrolls a list here (one is there, nothing
    /// on top of it).
    pub fn scrolls(&self, pos: (f32, f32)) -> bool {
        let top = self.press.top(pos, &|at| self.scroll.by(at));
        self.scroll.under(pos, top).is_some()
    }

    /// Where the person's input over the window goes: the wheel and the
    /// fingers over a hinted list (nothing on top of it there) are the
    /// client's, the rest the server's, as before; a press also presses
    /// the glass button under it here (where the list has it now), a
    /// release lets it go, and what the lists moved is told before it.
    pub fn input(&mut self, input: Input, now: Instant) -> Route {
        let scroll = &mut self.scroll;
        match input {
            Input::Press { pos } => {
                scroll.press();
                self.press.press(pos, now, &|at| scroll.by(at));
            }
            Input::Release => self.press.release(now),
            Input::Wheel { pos, by, source, stop } => {
                let top = self.press.top(pos, &|at| scroll.by(at));
                if scroll.wheel(pos, by, source, stop, top, now) {
                    return Route::Own;
                }
            }
        }
        Route::Server
    }
}

/// Whether `hint` lies on the frame's `list`.
fn lies(hint: &Hint, list: &[Lenient<Piece>]) -> Result<(), Skip> {
    match hint {
        Hint::Press { id, .. } => press::lies(id, list),
        Hint::Segment { id, .. } => segment::lies(id, list),
        Hint::Scroll { range, .. } => scroll::lies(*range, list.len()),
        Hint::Turn { page, .. } => turn::lies(*page, list.len()),
        Hint::Wave { cells, .. } => wave::lies(cells, list.len()),
    }
}

/// A hint of `kind` by the glass `id`: its plate is in `list`.
fn glass(kind: HintKind, id: &str, list: &[Lenient<Piece>]) -> Result<(), Skip> {
    let here = |piece: &Lenient<Piece>| matches!(piece.known(), Some(Piece::Prim(Prim::Plate { id: plate, .. })) if plate == id);
    if list.iter().any(here) {
        Ok(())
    } else {
        Err(Skip::NoGlass { kind, id: id.to_owned() })
    }
}

/// A hint of `kind` by the positions `from..to` of a list of `len` pieces.
fn range(kind: HintKind, (from, to): (u32, u32), len: usize) -> Result<(), Skip> {
    if from <= to && to as usize <= len {
        Ok(())
    } else {
        Err(Skip::PastEnd { kind, range: (from, to), len })
    }
}

/// Where the positions `from..to` of the frame's list are in `prims` (each
/// at its position, ascending): the prims of those positions that are
/// drawn, whatever before them is left out.
fn span(prims: &[(u32, Prim)], (from, to): (u32, u32)) -> Range<usize> {
    point(prims, from)..point(prims, to)
}

/// Where position `at` of the frame's list is in `prims`, or would be.
fn point(prims: &[(u32, Prim)], at: u32) -> usize {
    prims.partition_point(|(pos, _)| *pos < at)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_paint::hint::{Axis, Face, WaveCell};
    use nova_paint::{Glass, Ground, Tint};
    use nova_theme::{Color, Mode, Theme};
    use std::time::Duration;

    pub(crate) fn glass() -> Glass {
        let theme = Theme::from_json(include_str!("../../../../../design/tokens.json")).unwrap();
        Glass::button(32.0, Tint::Clear, &Ground::new(theme.palette(Mode::Light), false))
    }

    pub(crate) fn op(a: f32) -> Piece {
        Piece::Prim(Prim::Opacity(a))
    }

    /// A window's list: `before` other pieces, then the glass button `id`
    /// at `rect` (its lens, shadow and plate), then two more pieces.
    pub(crate) fn with_button(before: usize, id: &str, rect: RectF) -> Vec<Piece> {
        let mut list: Vec<Piece> = (0..before).map(|i| op(i as f32 / 100.0)).collect();
        list.extend(glass().prims(id, rect).into_iter().map(Piece::Prim));
        list.extend([op(0.5), op(0.75)]);
        list
    }

    pub(crate) fn known(list: &[Piece]) -> Vec<Lenient<Piece>> {
        list.iter().cloned().map(Lenient::Known).collect()
    }

    pub(crate) fn press(id: &str, rect: RectF) -> Hint {
        Hint::Press { id: id.into(), rect, glass: glass() }
    }

    pub(crate) fn scroll(key: &str, range: (u32, u32)) -> Hint {
        let view = RectF::new(0.0, 40.0, 300.0, 200.0);
        Hint::Scroll { key: key.into(), axis: Axis::Vertical, range, view, laid: 0.0, max: 400.0, serial: 0, stiff: false }
    }

    pub(crate) fn turn(page: (u32, u32)) -> Hint {
        Hint::Turn { event: 1, ago_ms: 0, page, area: RectF::new(0.0, 0.0, 300.0, 200.0), side: 1.0, leaving: vec![] }
    }

    pub(crate) fn wave(ranges: &[(u32, u32)]) -> Hint {
        let cell = |(i, range): (usize, &(u32, u32))| WaveCell {
            range: *range,
            row: 0,
            col: i as u16,
            rect: RectF::new(10.0 + 80.0 * i as f32, 10.0, 64.0, 64.0),
            id: format!("apps-{i}"),
            face: Face::Letter { letter: "Ф".into(), fill: [Color::WHITE; 2] },
        };
        Hint::Wave { event: 1, ago_ms: 0, cells: ranges.iter().enumerate().map(cell).collect() }
    }

    pub(crate) fn segment(id: &str, rect: RectF) -> Hint {
        let next = RectF::new(rect.x + rect.w, rect.y, rect.w, rect.h);
        Hint::Segment { id: id.into(), glass: glass(), rects: vec![rect, next], chosen: 0 }
    }

    fn hints(hints: &[Hint]) -> Vec<Lenient<Hint>> {
        hints.iter().cloned().map(Lenient::Known).collect()
    }

    /// T26 (2): a hint of a kind this build does not know (a newer
    /// server) is left out and said once, not on every frame it comes
    /// with; the hints it knows next to it still lie.
    #[test]
    fn unknown_hint_kind_is_skipped() {
        let rect = RectF::new(20.0, 10.0, 80.0, 32.0);
        let list = known(&with_button(1, "save", rect));
        let mut motion = Motion::default();
        let with_unknown = vec![Lenient::Unknown, Lenient::Known(press("save", rect))];
        assert_eq!(motion.bind(&with_unknown, &list), [Skip::Unknown], "the first frame with an unknown kind says so");
        assert_eq!(motion.laid(), [press("save", rect)], "the press next to it still lies");
        assert_eq!(motion.bind(&with_unknown, &list), [], "the next frame with it says nothing again");
        assert_eq!(motion.laid(), [press("save", rect)]);
        let two_unknown = vec![Lenient::Known(press("save", rect)), Lenient::Unknown, Lenient::Unknown];
        assert_eq!(motion.bind(&two_unknown, &list), [], "nor more of them later");
        assert_eq!(motion.laid(), [press("save", rect)]);
    }

    /// T26 (2), the other side: a hint of each kind that lies on its frame
    /// (by its glass's id or by its ranges) is kept, nothing is left out.
    #[test]
    fn hints_that_lie_are_kept() {
        let rect = RectF::new(20.0, 10.0, 80.0, 32.0);
        let list = known(&with_button(4, "save", rect));
        let all = [press("save", rect), segment("save", rect), scroll("files", (0, 4)), turn((1, 3)), wave(&[(0, 2), (2, 4)])];
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&hints(&all), &list), [], "nothing is left out");
        assert_eq!(motion.laid(), all, "each kind lies, in the frame's order");
    }

    /// T26 (3): the kinds' motions do not move yet: a frame with a hint of
    /// each kind on it is drawn as the app laid it out, at once and later.
    #[test]
    fn hints_leave_the_frame_at_rest_for_now() {
        let rect = RectF::new(20.0, 10.0, 80.0, 32.0);
        let pieces = with_button(4, "save", rect);
        let list = known(&pieces);
        // A turn moves on the Mac's clock since T39 (motion/turn.rs), the
        // wave since T40 (motion/wave.rs).
        let all = [press("save", rect), segment("save", rect), scroll("files", (0, 4))];
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&hints(&all), &list), []);
        assert_eq!(motion.laid().len(), all.len(), "a hint of each kind lies on the frame");
        let rest: Vec<Prim> = pieces.iter().map(|p| p.prim(&mut |_| None).expect("no bitmaps here")).collect();
        let now = Instant::now();
        for at in [now, now + Duration::from_millis(120), now + Duration::from_secs(2)] {
            let mut prims = rest.clone();
            motion.frame(&mut prims, at);
            assert_eq!(prims, rest, "at rest at {:?}", at - now);
            assert!(!motion.moving(at), "nothing moves, nothing to draw again");
        }
    }

    /// T26 (4): a press or a wheel over the window goes to the server, also
    /// a press over a button the frame hints at (the client presses it
    /// here and the server still hears it). A wheel over the hinted list
    /// is the client's since T48 (motion/scroll.rs): here it is off the
    /// list, above its view.
    #[test]
    fn presses_and_wheels_over_the_window_go_to_the_server_for_now() {
        let rect = RectF::new(20.0, 10.0, 80.0, 32.0);
        let list = known(&with_button(4, "save", rect));
        let mut motion = Motion::default();
        motion.bind(&hints(&[press("save", rect), scroll("files", (0, 4))]), &list);
        let now = Instant::now();
        let over_button = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
        assert_eq!(motion.input(Input::Press { pos: over_button }, now), Route::Server);
        assert_eq!(motion.input(Input::Wheel { pos: (150.0, 20.0), by: (0.0, -24.0), source: ScrollSource::Finger, stop: false }, now), Route::Server);
        assert_eq!(motion.input(Input::Press { pos: (500.0, 500.0) }, now), Route::Server, "outside anything hinted");
    }

    /// T37d, acceptance (5), guard: a wheel's input over the
    /// window says where it comes from, the mouse's wheel or fingers on
    /// the trackpad, and when the fingers lift (the gesture ends there);
    /// off the hinted list (above its view) each goes to the server (over
    /// it the client scrolls itself since T48).
    #[test]
    fn t37d_a_wheel_says_its_source_and_when_the_fingers_lift() {
        let list = known(&with_button(4, "save", RectF::new(20.0, 10.0, 80.0, 32.0)));
        let mut motion = Motion::default();
        motion.bind(&hints(&[scroll("files", (0, 4))]), &list);
        let now = Instant::now();
        let notch = Input::Wheel { pos: (150.0, 20.0), by: (0.0, 40.0), source: ScrollSource::Wheel, stop: false };
        let fingers = Input::Wheel { pos: (150.0, 20.0), by: (0.0, -6.5), source: ScrollSource::Finger, stop: false };
        let lift = Input::Wheel { pos: (150.0, 20.0), by: (0.0, 0.0), source: ScrollSource::Finger, stop: true };
        assert_ne!(notch, Input::Wheel { pos: (150.0, 20.0), by: (0.0, 40.0), source: ScrollSource::Finger, stop: false }, "the source tells a notch from fingers");
        assert_ne!(lift, Input::Wheel { pos: (150.0, 20.0), by: (0.0, 0.0), source: ScrollSource::Finger, stop: false }, "the lift is told");
        for input in [notch, fingers, lift] {
            assert_eq!(motion.input(input, now), Route::Server, "{input:?}");
        }
    }
}
