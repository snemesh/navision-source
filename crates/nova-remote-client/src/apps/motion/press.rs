// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A glass button the client presses itself (`Hint::Press`). It lies on
//! its frame by its glass's plate. The mouse's button down over the window
//! presses the topmost glass under the pointer (a plate, a lens or a
//! picture: what is not a button the frame hints at presses nothing; text,
//! icons and a picture wholly on a button do not cover; what its `Clip`
//! cuts off is not there); the button goes in on the Mac's clock as the
//! app's `Buttons` move it locally, its prims drawn again with its glass
//! pressed. A button the next frame does not have lets go at once.

use super::{glass, Skip};
use nova_anim::RectF;
use nova_paint::hint::HintKind;
use nova_paint::press::share;
use nova_paint::{Presses, Prim};
use nova_remote_protocol::scene::{Lenient, Piece};
use nova_remote_protocol::surface::Hint;
use std::time::Instant;

/// Whether the button `id` is in the frame's `list`.
pub(super) fn lies(id: &str, list: &[Lenient<Piece>]) -> Result<(), Skip> {
    glass(HintKind::Press, id, list)
}

/// Something in the last frame that takes the pointer.
#[derive(Debug)]
struct Hit {
    /// Its position in the frame's list.
    at: u32,
    /// Where the app laid it out, and the `Clip` it is drawn in.
    rect: RectF,
    clip: Option<RectF>,
    /// The button it is the plate of (none: it only covers).
    button: Option<String>,
}

impl Hit {
    /// Where it shows, drawn `by` from where the app laid it (a list the
    /// Mac scrolled); none: its clip cuts it all off.
    fn shows(&self, by: (f32, f32)) -> Option<RectF> {
        let rect = moved(self.rect, by);
        match self.clip {
            Some(c) => meet(rect, c),
            None => Some(rect),
        }
    }
}

/// The buttons of one window pressed on the Mac's clock.
#[derive(Debug, Default)]
pub(super) struct Clock {
    presses: Presses<String>,
    /// What takes the pointer in the last frame, bottom first.
    hits: Vec<Hit>,
    /// The ids of the buttons the last frame hints at.
    pressable: Vec<String>,
    /// Something moved in the last frame drawn, or a press began since.
    moving: bool,
}

impl Clock {
    /// A new frame, `list` being its pieces and `laid` its hints that lie
    /// on it: what takes the pointer there; a held button it does not have
    /// (or no hint names any more) lets go at once.
    pub(super) fn lay(&mut self, laid: &[Hint], list: &[Lenient<Piece>]) {
        self.pressable = laid.iter().filter_map(|h| if let Hint::Press { id, .. } = h { Some(id.clone()) } else { None }).collect();
        self.hits.clear();
        let mut clip: Option<RectF> = None;
        for (at, piece) in (0u32..).zip(list) {
            let Some(piece) = piece.known() else { continue };
            let (rect, button) = match piece {
                Piece::Prim(Prim::Clip(r)) => {
                    clip = *r;
                    continue;
                }
                Piece::Prim(Prim::Plate { id, rect, .. }) => (*rect, self.pressable.contains(id).then(|| id.clone())),
                // A picture wholly on the button under it (its label of an
                // emoji, rastered) does not cover it, as its text would not.
                Piece::Bitmap { rect, .. } if self.on_button(*rect) => continue,
                Piece::Prim(Prim::Backdrop { rect, .. }) | Piece::Bitmap { rect, .. } => (*rect, None),
                Piece::Prim(_) => continue,
            };
            self.hits.push(Hit { at, rect, clip, button });
        }
        if self.presses.held().is_some_and(|held| !self.pressable.contains(held)) {
            self.presses = Presses::default();
            self.moving = false;
        }
    }

    /// Whether `rect` lies wholly on the plate of a button, the topmost of
    /// what it is over.
    fn on_button(&self, rect: RectF) -> bool {
        let under = self.hits.iter().rev().find(|h| h.shows((0.0, 0.0)).is_some_and(|s| meet(s, rect).is_some()));
        under.is_some_and(|h| h.button.is_some() && within(rect, h.rect))
    }

    /// The topmost of what takes the pointer at `pos`, each drawn `by` its
    /// position from where the app laid it.
    fn under(&self, pos: (f32, f32), by: &dyn Fn(u32) -> (f32, f32)) -> Option<&Hit> {
        self.hits.iter().rev().find(|h| h.shows(by(h.at)).is_some_and(|s| inside(s, pos)))
    }

    /// The position in the frame's list of the topmost of what takes the
    /// pointer at `pos` (see [`Clock::press`]).
    pub(super) fn top(&self, pos: (f32, f32), by: &dyn Fn(u32) -> (f32, f32)) -> Option<u32> {
        self.under(pos, by).map(|h| h.at)
    }

    /// The mouse's button went down at `pos`: the topmost glass under it
    /// (each drawn `by` its position from where the app laid it), when it
    /// is a button, goes in from `now`, lit where it was touched (on its
    /// plate as the frame draws it).
    pub(super) fn press(&mut self, pos: (f32, f32), now: Instant, by: &dyn Fn(u32) -> (f32, f32)) {
        let Some(hit) = self.under(pos, by) else { return };
        let Some(id) = hit.button.clone() else { return };
        let plate = moved(hit.rect, by(hit.at));
        self.presses.press(id, share(plate, pos), now, true);
        self.moving = true;
    }

    /// The mouse's button went up at `now`: the button it pressed springs
    /// back (none pressed: nothing changes).
    pub(super) fn release(&mut self, now: Instant) {
        if self.presses.release(now, true).is_some() {
            self.moving = true;
        }
    }

    /// The frame at `now`: the springs move, and each button pressed or
    /// springing back has its glass's prims drawn pressed, at its plate.
    pub(super) fn frame(&mut self, laid: &[Hint], prims: &mut Vec<(u32, Prim)>, now: Instant) {
        if self.presses.view().is_empty() {
            self.moving = false;
            return;
        }
        let pressable = &self.pressable;
        self.moving = self.presses.tick(now, |id| pressable.contains(id));
        for (id, look) in self.presses.view() {
            let Some(Hint::Press { glass, .. }) = laid.iter().find(|h| matches!(h, Hint::Press { id: of, .. } if *of == id)) else { continue };
            let Some(at) = prims.iter().position(|(_, p)| matches!(p, Prim::Plate { id: of, .. } if *of == id)) else { continue };
            let Prim::Plate { rect, .. } = prims[at].1 else { continue };
            let mut from = at;
            let shadow = Prim::shadow_id(&id, 0);
            if from > 0 && matches!(&prims[from - 1].1, Prim::Shadow { id: of, .. } if *of == shadow) {
                from -= 1;
            }
            let lens = format!("{id}-lens");
            if from > 0 && matches!(&prims[from - 1].1, Prim::Backdrop { id: of, .. } if *of == lens) {
                from -= 1;
            }
            let places: Vec<u32> = prims[from..=at].iter().map(|(pos, _)| *pos).collect();
            let drawn = glass.pressed(look).prims(&id, rect);
            let placed = drawn.into_iter().enumerate().map(|(i, p)| (places.get(i).copied().unwrap_or(u32::MAX), p));
            prims.splice(from..=at, placed);
        }
    }

    /// Whether a button moves: the window is drawn again for it.
    pub(super) fn moving(&self) -> bool {
        self.moving
    }
}

/// `rect` moved by `(dx, dy)`.
fn moved(rect: RectF, (dx, dy): (f32, f32)) -> RectF {
    RectF::new(rect.x + dx, rect.y + dy, rect.w, rect.h)
}

/// Whether `pos` is on `rect`.
fn inside(rect: RectF, (x, y): (f32, f32)) -> bool {
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

/// Whether `a` lies wholly on `b`.
fn within(a: RectF, b: RectF) -> bool {
    a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h
}

/// Where `a` and `b` overlap, if they do.
fn meet(a: RectF, b: RectF) -> Option<RectF> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (r, bottom) = ((a.x + a.w).min(b.x + b.w), (a.y + a.h).min(b.y + b.h));
    (r > x && bottom > y).then(|| RectF::new(x, y, r - x, bottom - y))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{glass, known, op};
    use super::super::{Input, Motion, Route};
    use nova_anim::RectF;
    use nova_paint::press::share;
    use nova_paint::{Bitmap, Glass, Icon, PlateStyle, Press, Presses, Prim, TextStyle};
    use nova_remote_protocol::scene::{BitmapRef, Lenient, Piece};
    use nova_remote_protocol::BlobId;
    use nova_remote_protocol::surface::Hint;
    use nova_theme::Color;
    use std::time::{Duration, Instant};

    /// The window's button «Сохранить».
    const SAVE: RectF = RectF { x: 100.0, y: 10.0, w: 80.0, h: 32.0 };

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn prim(p: Prim) -> Piece {
        Piece::Prim(p)
    }

    fn plate(id: &str, rect: RectF) -> Prim {
        let c = Color::hex(0x336699);
        Prim::Plate { id: id.into(), rect, style: PlateStyle::fill(8.0, c, c) }
    }

    /// The window's card under everything: a plate no hint names.
    fn card() -> Piece {
        prim(plate("card", RectF::new(0.0, 0.0, 400.0, 300.0)))
    }

    fn text(pos: (f32, f32), text: &str) -> Piece {
        let style = TextStyle { size: 13.0, weight: 500, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        prim(Prim::Text { pos, text: text.into(), style })
    }

    /// The glass the app draws a button with, and the frame lights it
    /// from: a lens over what is under it (`Backdrop`, `Shadow`, `Plate`).
    fn base() -> Glass {
        glass().over_content(Color::WHITE)
    }

    /// The glass of the button as the app in the remote mode draws it and
    /// puts it in its hint: pressable, at rest.
    fn shown() -> Glass {
        base().pressed(Press::REST)
    }

    /// A window with the button `id` at `rect` drawn with `look`: the card,
    /// the button, its label and an icon over it.
    fn window(id: &str, rect: RectF, look: Glass) -> Vec<Piece> {
        let mut list = vec![card(), op(1.0)];
        list.extend(look.prims(id, rect).into_iter().map(prim));
        list.push(text((rect.x + 10.0, rect.y + 8.0), "Сохранить"));
        list.push(prim(Prim::Icon { rect: RectF::new(rect.x + rect.w - 24.0, rect.y + 8.0, 16.0, 16.0), icon: Icon::Wifi, color: Color::WHITE }));
        list
    }

    fn rest(list: &[Piece]) -> Vec<Prim> {
        list.iter().map(|p| p.prim(&mut |_| None).expect("no bitmaps here")).collect()
    }

    fn hint(id: &str, rect: RectF) -> Lenient<Hint> {
        Lenient::Known(Hint::Press { id: id.into(), rect, glass: shown() })
    }

    /// The window's frame drawn by the client at `now` from the frame at
    /// rest `list`.
    fn drawn(motion: &mut Motion, list: &[Piece], now: Instant) -> Vec<Prim> {
        let mut prims = rest(list);
        motion.frame(&mut prims, now);
        prims
    }

    /// The local path of an app's button (`nova_app::press::Buttons`,
    /// which this crate cannot build on: it is `Presses` with the clock of
    /// `Instant::now()`): pressed at `pos` on `rect` at `t0`, its springs
    /// moved to each frame, its look at it.
    struct Local {
        presses: Presses<&'static str>,
    }

    impl Local {
        fn pressed(key: &'static str, rect: RectF, pos: (f32, f32), t0: Instant) -> Self {
            let mut presses = Presses::default();
            presses.press(key, share(rect, pos), t0, true);
            Self { presses }
        }

        /// The look of `key` at `now`, and whether it still moves.
        fn frame(&mut self, key: &'static str, now: Instant) -> (Press, bool) {
            let moving = self.presses.tick(now, |_| true);
            (self.presses.look(&key).unwrap_or(Press::REST), moving)
        }

        /// T45b: the mouse's button let go at `now` (`Buttons::release`).
        fn release(&mut self, now: Instant) {
            self.presses.release(now, true);
        }
    }

    /// T45b: the mouse's button let go after a press on a glass button:
    /// the button springs back on the Mac's clock as the app's `Buttons`
    /// let it go locally (at the release, in the middle, at the end its
    /// prims are `glass.pressed(look).prims(id, rect)`), and comes to rest:
    /// drawn as the app laid it out, no more frames asked. The same let go
    /// while it still goes in, and once held still. The release goes to
    /// the server as before.
    #[test]
    fn release_returns_glass_to_rest() {
        let list = window("save", SAVE, shown());
        let pos = (120.0, 18.0);
        for held_ms in [40, 300] {
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
            let t0 = Instant::now();
            motion.input(Input::Press { pos }, t0);
            let mut local = Local::pressed("save", SAVE, pos, t0);
            for ms in [0, 16, held_ms] {
                let (look, _) = local.frame("save", at(t0, ms));
                assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&window("save", SAVE, base().pressed(look))), "held {held_ms} ms: pressed at {ms} ms");
            }
            let t1 = at(t0, held_ms);
            assert_eq!(motion.input(Input::Release, t1), Route::Server, "held {held_ms} ms: the release goes to the server as before");
            local.release(t1);
            // The local path first: under way in the middle, at rest at the end.
            let back: Vec<(u64, Press, bool)> = [0, 16, 40, 80, 160, 320, 3000]
                .into_iter()
                .map(|ms| {
                    let (look, moving) = local.frame("save", at(t1, ms));
                    (ms, look, moving)
                })
                .collect();
            let middle = back[2].1;
            assert!(middle.depth > 0.0 && middle.depth < 1.0, "the harness, held {held_ms} ms: the middle is under way: {middle:?}");
            let (_, look, moving) = back[6];
            assert!(look == Press::REST && !moving, "the harness, held {held_ms} ms: the local button is back at rest: {look:?}");
            for (ms, look, moving) in back {
                assert_eq!(drawn(&mut motion, &list, at(t1, ms)), rest(&window("save", SAVE, base().pressed(look))), "held {held_ms} ms: {ms} ms after the release");
                assert_eq!(motion.moving(at(t1, ms)), moving, "held {held_ms} ms, {ms} ms after the release: drawn again while it springs back");
            }
            let end = at(t1, 3000);
            assert_eq!(drawn(&mut motion, &list, end), rest(&list), "held {held_ms} ms: back at rest, drawn as laid out");
            assert!(!motion.moving(end), "held {held_ms} ms: at rest, no frames");
        }
    }

    /// T45b: a release with nothing pressed (the press was off every
    /// button, or nothing was pressed at all) changes nothing: the frame
    /// is drawn as laid out and asks for no frames. A press after a
    /// release presses the button afresh.
    #[test]
    fn release_without_a_press_changes_nothing() {
        let list = window("save", SAVE, shown());
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
        let t0 = Instant::now();
        assert_eq!(motion.input(Input::Release, t0), Route::Server, "nothing pressed: to the server as before");
        motion.input(Input::Press { pos: (20.0, 200.0) }, at(t0, 10));
        motion.input(Input::Release, at(t0, 20));
        for ms in [20, 60, 400] {
            assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&list), "{ms} ms: nothing pressed");
            assert!(!motion.moving(at(t0, ms)), "{ms} ms");
        }

        let pos = (120.0, 18.0);
        let t1 = at(t0, 500);
        motion.input(Input::Press { pos }, t1);
        motion.input(Input::Release, at(t1, 300));
        let back = at(t1, 3300);
        drawn(&mut motion, &list, at(t1, 300));
        assert_eq!(drawn(&mut motion, &list, back), rest(&list), "let go, back at rest");
        let t2 = at(back, 100);
        motion.input(Input::Press { pos }, t2);
        let mut local = Local::pressed("save", SAVE, pos, t2);
        for ms in [0, 40, 1000] {
            let (look, _) = local.frame("save", at(t2, ms));
            assert_eq!(drawn(&mut motion, &list, at(t2, ms)), rest(&window("save", SAVE, base().pressed(look))), "pressed afresh, {ms} ms");
        }
    }

    /// T45 (1), (3): the mouse's button down on a glass button the frame
    /// hints at: the client presses it itself, from the frame of the press
    /// on, on its own clock; at the start, in the middle and at the end
    /// its prims are those the app draws locally (`glass.pressed(look)
    /// .prims(id, rect)`, its lens, shadow and plate); the label and the
    /// icon over it do not cover it. The press still goes to the server;
    /// the window is drawn again while the button goes in, and not once
    /// it is held still.
    #[test]
    fn press_matches_local_buttons() {
        let list = window("save", SAVE, shown());
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), [], "the press lies on its frame");
        let t0 = Instant::now();
        let pos = (120.0, 18.0);
        assert_eq!(motion.input(Input::Press { pos }, t0), Route::Server, "the press goes to the server as before");
        let mut local = Local::pressed("save", SAVE, pos, t0);
        for ms in [0, 16, 40, 80, 160, 1000] {
            let (look, moving) = local.frame("save", at(t0, ms));
            assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&window("save", SAVE, base().pressed(look))), "{ms} ms");
            assert_eq!(motion.moving(at(t0, ms)), moving, "{ms} ms: drawn again while it goes in");
        }
        let (middle, _) = Local::pressed("save", SAVE, pos, t0).frame("save", at(t0, 40));
        assert!(middle.depth > 0.0 && middle.light > 0.0, "the middle is under way: {middle:?}");
        let (end, moving) = local.frame("save", at(t0, 1000));
        assert_eq!(end, Press { depth: 1.0, light: 1.0, at: share(SAVE, pos) }, "held: in and lit where touched");
        assert!(!moving && !motion.moving(at(t0, 1000)), "held still: no frames");
        assert_ne!(drawn(&mut motion, &list, at(t0, 1000)), rest(&list), "and it stays in");
    }

    /// T45 (1): a glass button cut off by its `Clip` (a list's row below
    /// its view) is not pressed where it is cut, only where it shows; a
    /// button after the clip ends (`Clip(None)`) is pressed where the clip
    /// was. What is not pressed draws as the app laid it out and asks for
    /// no frames.
    #[test]
    fn clipped_glass_not_hit() {
        let view = RectF::new(0.0, 40.0, 300.0, 200.0);
        let row = RectF::new(20.0, 224.0, 80.0, 32.0);
        let free = RectF::new(200.0, 250.0, 80.0, 32.0);
        let laid = |row_look: Glass, free_look: Glass| {
            let mut list = vec![card(), prim(Prim::Clip(Some(view)))];
            list.extend(row_look.prims("row", row).into_iter().map(prim));
            list.push(prim(Prim::Clip(None)));
            list.extend(free_look.prims("free", free).into_iter().map(prim));
            list.push(op(1.0));
            list
        };
        let list = laid(shown(), shown());
        let hints = [hint("row", row), hint("free", free)];
        let t0 = Instant::now();

        // In the row, below the view: cut off, not pressed.
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&hints, &known(&list)), []);
        motion.input(Input::Press { pos: (40.0, 248.0) }, t0);
        for ms in [0, 40, 160] {
            assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&list), "cut off, {ms} ms: as laid out");
            assert!(!motion.moving(at(t0, ms)), "cut off, {ms} ms: nothing moves");
        }

        // In the row, inside the view: pressed.
        let mut motion = Motion::default();
        motion.bind(&hints, &known(&list));
        let pos = (40.0, 230.0);
        motion.input(Input::Press { pos }, t0);
        let mut local = Local::pressed("row", row, pos, t0);
        for ms in [0, 40, 160] {
            let (look, _) = local.frame("row", at(t0, ms));
            assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&laid(base().pressed(look), shown())), "shown part, {ms} ms");
        }
        assert!(motion.moving(at(t0, 40)), "it goes in");

        // After the clip ends: pressed below the view too.
        let mut motion = Motion::default();
        motion.bind(&hints, &known(&list));
        let pos = (210.0, 260.0);
        motion.input(Input::Press { pos }, t0);
        let mut local = Local::pressed("free", free, pos, t0);
        for ms in [0, 40, 160] {
            let (look, _) = local.frame("free", at(t0, ms));
            assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&laid(shown(), base().pressed(look))), "after the clip, {ms} ms");
        }
    }

    /// T45 (1): the topmost plate under the pointer is what is pressed: a
    /// popover's plate over the button covers it (it is not pressed there,
    /// only where it shows), and so does a plate no hint names; a press on
    /// the card, or off everything, presses nothing.
    #[test]
    fn covered_glass_not_hit() {
        let popover = RectF::new(140.0, 0.0, 120.0, 100.0);
        let mut list = window("save", SAVE, shown());
        list.push(prim(plate("popover", popover)));
        let t0 = Instant::now();
        for pos in [(150.0, 20.0), (20.0, 200.0), (500.0, 500.0)] {
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
            assert_eq!(motion.input(Input::Press { pos }, t0), Route::Server);
            for ms in [0, 40] {
                assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&list), "{pos:?}, {ms} ms: nothing pressed");
                assert!(!motion.moving(at(t0, ms)), "{pos:?}, {ms} ms");
            }
        }
        let mut motion = Motion::default();
        motion.bind(&[hint("save", SAVE)], &known(&list));
        let pos = (110.0, 20.0);
        motion.input(Input::Press { pos }, t0);
        let (look, _) = Local::pressed("save", SAVE, pos, t0).frame("save", at(t0, 0));
        let (look_40, _) = {
            let mut local = Local::pressed("save", SAVE, pos, t0);
            local.frame("save", at(t0, 0));
            local.frame("save", at(t0, 40))
        };
        let pressed = |look: Press| {
            let mut list = window("save", SAVE, base().pressed(look));
            list.push(prim(plate("popover", popover)));
            rest(&list)
        };
        assert_eq!(drawn(&mut motion, &list, at(t0, 0)), pressed(look), "where it shows it is pressed");
        assert_eq!(drawn(&mut motion, &list, at(t0, 40)), pressed(look_40));
    }

    /// T45 (1): the button is pressed where its frame draws it: a list
    /// scrolled after its glass put the hint (`scrolled()` moves the
    /// prims, not the hint) has its plate elsewhere than the hint's rect;
    /// the light's place and the prims come from the frame's plate, and
    /// the hint's old place, off the plate, presses nothing.
    #[test]
    fn pressed_where_the_frame_draws_it() {
        let drawn_at = RectF::new(SAVE.x, SAVE.y + 40.0, SAVE.w, SAVE.h);
        let list = window("save", drawn_at, shown());
        let t0 = Instant::now();

        let mut motion = Motion::default();
        assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
        motion.input(Input::Press { pos: (120.0, 18.0) }, t0);
        assert_eq!(drawn(&mut motion, &list, at(t0, 40)), rest(&list), "the hint's old place: off the plate");
        assert!(!motion.moving(at(t0, 40)));

        let mut motion = Motion::default();
        motion.bind(&[hint("save", SAVE)], &known(&list));
        let pos = (120.0, 58.0);
        motion.input(Input::Press { pos }, t0);
        let mut local = Local::pressed("save", drawn_at, pos, t0);
        for ms in [0, 40, 1000] {
            let (look, _) = local.frame("save", at(t0, ms));
            assert_eq!(drawn(&mut motion, &list, at(t0, ms)), rest(&window("save", drawn_at, base().pressed(look))), "{ms} ms");
        }
    }

    /// T45 (1): a button pressed that the next frame does not have (its
    /// window part closed by it, or it is not pressable any more: no hint
    /// names it) lets go: that frame is drawn as laid out and asks for no
    /// more frames, and the button coming back is at rest. The same when
    /// the next frame keeps the hints but not the button.
    #[test]
    fn gone_button_unpresses() {
        let list = window("save", SAVE, shown());
        let without: Vec<Piece> = vec![card(), op(1.0), text((10.0, 10.0), "Готово")];
        let t0 = Instant::now();
        let pos = (120.0, 18.0);
        let pressed_at = |motion: &mut Motion| {
            assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
            motion.input(Input::Press { pos }, t0);
            assert_ne!(drawn(motion, &list, at(t0, 16)), rest(&list), "pressed");
            assert!(motion.moving(at(t0, 16)));
        };
        let back_at_rest = |motion: &mut Motion, from: u64| {
            assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
            for ms in [from, from + 40, from + 1000] {
                assert_eq!(drawn(motion, &list, at(t0, ms)), rest(&list), "back, {ms} ms: at rest");
                assert!(!motion.moving(at(t0, ms)), "back, {ms} ms");
            }
        };

        // Gone from the frame.
        let mut motion = Motion::default();
        pressed_at(&mut motion);
        assert_eq!(motion.bind(&[], &known(&without)), []);
        assert_eq!(drawn(&mut motion, &without, at(t0, 32)), rest(&without), "gone: as laid out");
        assert!(!motion.moving(at(t0, 32)), "gone: no frames for it");
        back_at_rest(&mut motion, 48);

        // Still drawn, no hint names it.
        let mut motion = Motion::default();
        pressed_at(&mut motion);
        assert_eq!(motion.bind(&[], &known(&list)), []);
        assert_eq!(drawn(&mut motion, &list, at(t0, 32)), rest(&list), "not pressable: as laid out");
        assert!(!motion.moving(at(t0, 32)));
        back_at_rest(&mut motion, 48);

        // A frame that keeps the hints, without the button.
        let mut motion = Motion::default();
        pressed_at(&mut motion);
        assert_eq!(motion.keep(&known(&without)).len(), 1, "the press does not lie on it");
        assert_eq!(drawn(&mut motion, &without, at(t0, 32)), rest(&without), "kept hints, gone: as laid out");
        assert!(!motion.moving(at(t0, 32)));
        back_at_rest(&mut motion, 48);
    }

    // T49b (3).

    /// A line's picture (T49: a label with an emoji goes rastered) at `rect`.
    fn picture_at(rect: RectF, picture: &Bitmap) -> Piece {
        Piece::Bitmap { rect, bitmap: BitmapRef { width: picture.width, height: picture.height, blob: BlobId([7; 32]) }, src: None }
    }

    /// The prims of `list`, its pictures being `picture`.
    fn with_pictures(list: &[Piece], picture: &Bitmap) -> Vec<Prim> {
        list.iter().map(|p| p.prim(&mut |_| Some(picture.clone())).expect("the picture is here")).collect()
    }

    /// [`window`] whose label «👍 Готово» came as its picture at `label`.
    fn pictured(look: Glass, label: RectF, picture: &Bitmap) -> Vec<Piece> {
        let mut list = vec![card(), op(1.0)];
        list.extend(look.prims("save", SAVE).into_iter().map(prim));
        list.push(picture_at(label, picture));
        list
    }

    /// T49b (3): a glass button whose label has an emoji: the label comes
    /// as its picture over the glass, lying wholly on the button's plate.
    /// It does not cover the button, as its text would not: a press on it
    /// presses the button on the Mac's clock, its prims those the app
    /// draws locally, the picture over them as it was. A picture that is
    /// not wholly on the plate (one over its edge, one bigger than it)
    /// covers as before: nothing is pressed under it.
    #[test]
    fn label_picture_does_not_cover_its_button() {
        let picture = Bitmap::new(2, 1, vec![255; 8]);
        let label = RectF::new(SAVE.x + 10.0, SAVE.y + 8.0, 52.0, 16.0);
        let list = pictured(shown(), label, &picture);
        let t0 = Instant::now();
        let pos = (label.x + 20.0, label.y + 8.0);
        let mut motion = Motion::default();
        assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
        assert_eq!(motion.input(Input::Press { pos }, t0), Route::Server, "the press goes to the server as before");
        let mut local = Local::pressed("save", SAVE, pos, t0);
        for ms in [0, 16, 40, 1000] {
            let (look, moving) = local.frame("save", at(t0, ms));
            let mut prims = with_pictures(&list, &picture);
            motion.frame(&mut prims, at(t0, ms));
            assert_eq!(prims, with_pictures(&pictured(base().pressed(look), label, &picture), &picture), "pressed through its label's picture, {ms} ms");
            assert_eq!(motion.moving(at(t0, ms)), moving, "{ms} ms: drawn again while it goes in");
        }

        let over_edge = RectF::new(SAVE.x + 60.0, SAVE.y + 8.0, 40.0, 16.0);
        let bigger = RectF::new(SAVE.x - 10.0, SAVE.y - 10.0, SAVE.w + 20.0, SAVE.h + 20.0);
        for cover in [over_edge, bigger] {
            let list = pictured(shown(), cover, &picture);
            let mut motion = Motion::default();
            assert_eq!(motion.bind(&[hint("save", SAVE)], &known(&list)), []);
            motion.input(Input::Press { pos: (SAVE.x + 70.0, SAVE.y + 16.0) }, t0);
            for ms in [0, 40] {
                let mut prims = with_pictures(&list, &picture);
                motion.frame(&mut prims, at(t0, ms));
                assert_eq!(prims, with_pictures(&list, &picture), "a picture not wholly on the plate {cover:?} covers it, {ms} ms");
                assert!(!motion.moving(at(t0, ms)), "{cover:?}, {ms} ms: nothing moves");
            }
        }
    }
}
