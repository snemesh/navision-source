// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An app's glass buttons held down, as the shell's are (the kit's
//! «Нажатие», [`nova_paint::Presses`]): the left button down on one
//! lights it up from where it was touched and swells it; it acts when let
//! go over it, and lets go when the pointer leaves it (coming back presses
//! it again). The springs move with the window's frames: an app steps them
//! in [`App::draw`](crate::App::draw) with [`Buttons::frame`] and reports
//! [`Buttons::moving`] from [`App::animating`](crate::App::animating), so
//! frames come only while one moves. For a viewer that presses them
//! itself (it took [`HintKind::Press`]) they are drawn at rest and ask for
//! no frames: the client moves them; what is held and acts stays here.
//!
//! ```ignore
//! Event::Press { pos, .. } => match self.hit_at(pos) {
//!     Some(h) if is_glass(&h.action) => self.buttons.press(h.action.clone(), h.rect, pos),
//!     ..
//! },
//! Event::Motion { pos, .. } => redraw |= self.buttons.follow(self.hit_at(pos).map(|h| (&h.action, h.rect)), pos),
//! Event::Release { pos, .. } => if let Some(a) = self.buttons.release(self.hit(pos).as_ref()) { self.act(a) },
//! ```

use nova_anim::RectF;
use nova_paint::hint::{self, HintKind};
use nova_paint::press::share;
use nova_paint::{Press, Presses};
use std::time::Instant;

/// The glass buttons of a window held down or springing back, keyed by
/// what they do.
#[derive(Debug)]
pub struct Buttons<K> {
    presses: Presses<K>,
    /// Settings' motion switch, as of the last frame.
    motion: bool,
    /// Something moved in the last frame.
    moving: bool,
    /// The last frame was drawn for a viewer that presses the buttons
    /// itself ([`hint::accepted`]).
    remote: bool,
}

impl<K> Default for Buttons<K> {
    fn default() -> Self {
        Self { presses: Presses::default(), motion: true, moving: false, remote: false }
    }
}

impl<K: Clone + PartialEq> Buttons<K> {
    /// The left button went down at `pos` on the glass button `key`, drawn
    /// at `rect`: it goes in and lights up there, and waits for the release.
    pub fn press(&mut self, key: K, rect: RectF, pos: (f32, f32)) {
        self.presses.press(key, share(rect, pos), Instant::now(), self.motion);
        self.moving = !self.remote;
    }

    /// The pointer moved to `pos`; `under` is the topmost button under it
    /// and where it is drawn. While a button is held, the light follows
    /// the pointer on it, and off it the button springs back. Returns
    /// whether the window looks different.
    pub fn follow(&mut self, under: Option<(&K, RectF)>, pos: (f32, f32)) -> bool {
        let Some(held) = self.presses.held() else { return false };
        let at = under.filter(|(k, _)| *k == held).map(|(_, r)| share(r, pos));
        let changed = self.presses.over(at, Instant::now(), self.motion);
        self.moving |= changed && !self.remote;
        changed && !self.remote
    }

    /// The left button went up; `under` is the button under the pointer.
    /// The held one springs back, and is returned when the pointer is
    /// still on it: then it acts.
    pub fn release(&mut self, under: Option<&K>) -> Option<K> {
        let held = self.presses.release(Instant::now(), self.motion)?;
        self.moving = !self.remote;
        (under == Some(&held)).then_some(held)
    }

    /// The button held down, if any.
    pub fn held(&self) -> Option<&K> {
        self.presses.held()
    }

    /// A frame at `now`, `motion` as Settings has it: the springs move;
    /// buttons not `shown` any more (the last frame had none for them)
    /// stop. Call before laying out the frame, inside the app's draw.
    pub fn frame(&mut self, now: Instant, motion: bool, shown: impl Fn(&K) -> bool) {
        self.motion = motion;
        self.remote = hint::accepted(HintKind::Press);
        self.moving = self.presses.tick(now, shown) && !self.remote;
    }

    /// Something moves: the next frame should come too.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// How `key`'s button is pressed in this frame.
    pub fn look(&self, key: &K) -> Press {
        if self.remote {
            return Press::REST;
        }
        self.presses.look(key).unwrap_or(Press::REST)
    }

    /// Every button pressed or springing back, for a layout that takes
    /// them as data.
    pub fn view(&self) -> Vec<(K, Press)> {
        if self.remote {
            return Vec::new();
        }
        self.presses.view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_paint::hint::{record_taking, HintKind};
    use std::time::Duration;

    #[derive(Debug, Clone, PartialEq)]
    enum Act {
        Save,
        Cancel,
    }

    const SAVE: RectF = RectF { x: 100.0, y: 10.0, w: 80.0, h: 40.0 };

    /// Frames every 16 ms for `ms`: whether the last one still moved.
    fn run(b: &mut Buttons<Act>, ms: u64) -> bool {
        let t0 = Instant::now();
        for t in (0..=ms).step_by(16) {
            b.frame(t0 + Duration::from_millis(t), true, |_| true);
        }
        b.moving()
    }

    #[test]
    fn let_go_over_the_button_it_acts() {
        let mut b = Buttons::default();
        b.press(Act::Save, SAVE, (120.0, 20.0));
        assert!(b.moving(), "the first frame comes");
        assert_eq!(b.held(), Some(&Act::Save));
        assert!(run(&mut b, 32), "it goes in");
        assert_eq!(b.look(&Act::Save).at, (0.25, 0.25), "lit where it was touched");
        assert!(!run(&mut b, 600), "held still: no frames");
        assert_eq!(b.look(&Act::Save).depth, 1.0);
        assert_eq!(b.release(Some(&Act::Save)), Some(Act::Save));
        assert!(b.moving(), "it springs back");
        assert!(!run(&mut b, 2000));
        assert_eq!(b.look(&Act::Save), Press::REST, "and rests");
    }

    #[test]
    fn let_go_elsewhere_it_does_not() {
        let mut b = Buttons::default();
        b.press(Act::Save, SAVE, (120.0, 20.0));
        assert_eq!(b.release(Some(&Act::Cancel)), None);
        assert_eq!(b.held(), None);
        b.press(Act::Save, SAVE, (120.0, 20.0));
        assert_eq!(b.release(None), None);
        assert_eq!(Buttons::<Act>::default().release(Some(&Act::Save)), None, "nothing held");
    }

    #[test]
    fn the_light_follows_the_pointer_and_leaving_lets_go() {
        let mut b = Buttons::default();
        b.press(Act::Save, SAVE, (120.0, 20.0));
        run(&mut b, 600);
        assert!(b.follow(Some((&Act::Save, SAVE)), (160.0, 40.0)));
        assert_eq!(b.look(&Act::Save).at, (0.75, 0.75));
        assert!(!b.follow(Some((&Act::Save, SAVE)), (160.0, 40.0)), "nothing new");
        assert!(b.follow(Some((&Act::Cancel, SAVE)), (10.0, 10.0)), "off it: it springs back");
        run(&mut b, 2000);
        assert_eq!(b.look(&Act::Save).depth, 0.0);
        assert_eq!(b.held(), Some(&Act::Save), "still held: back on it, it goes in again");
        assert!(b.follow(Some((&Act::Save, SAVE)), (110.0, 30.0)));
        assert_eq!(b.release(Some(&Act::Save)), Some(Act::Save));
    }

    #[test]
    fn without_motion_it_jumps_and_draws_no_frames_for_it() {
        let mut b = Buttons::default();
        b.frame(Instant::now(), false, |_| true);
        b.press(Act::Cancel, SAVE, (100.0, 10.0));
        b.frame(Instant::now(), false, |_| true);
        assert!(!b.moving());
        assert_eq!(b.look(&Act::Cancel).depth, 1.0);
        assert!(!Buttons::<Act>::default().follow(None, (0.0, 0.0)), "nothing held, nothing to follow");
    }

    #[test]
    fn a_button_not_drawn_any_more_stops() {
        let mut b = Buttons::default();
        b.press(Act::Save, SAVE, (120.0, 20.0));
        b.release(Some(&Act::Save));
        b.frame(Instant::now(), true, |_| false);
        assert!(!b.moving() && b.view().is_empty(), "its window part is gone: nothing animates unseen");
    }

    /// The kinds of hints a viewer took, a bit each ([`HintKind::ALL`]).
    fn taking(kinds: &[HintKind]) -> u32 {
        kinds.iter().map(|k| 1 << HintKind::ALL.iter().position(|a| a == k).unwrap()).sum()
    }

    /// A frame drawn for a viewer that took `kinds`: the springs moved to
    /// `now`, what the layout sees of the buttons.
    fn drawn(b: &mut Buttons<Act>, kinds: u32, now: Instant) -> (Vec<(Act, Press)>, Press) {
        let (seen, _) = record_taking(kinds, || {
            b.frame(now, true, |_| true);
            (b.view(), b.look(&Act::Save))
        });
        seen
    }

    /// T45 (2): for a viewer that presses the buttons itself (it took
    /// `Hint::Press`) the app draws them at rest: nothing in the view, the
    /// look at rest, no frames for them, also right after the press; what
    /// is held and what acts on the release stay as locally.
    #[test]
    fn remote_buttons_rest() {
        let kinds = taking(&[HintKind::Press, HintKind::Scroll]);
        let t0 = Instant::now();
        let mut b = Buttons::default();
        drawn(&mut b, kinds, t0);
        b.press(Act::Save, SAVE, (120.0, 20.0));
        assert_eq!(b.held(), Some(&Act::Save), "held as locally");
        assert!(!b.moving(), "no frames for the press");
        for ms in [16, 48, 600] {
            let (view, look) = drawn(&mut b, kinds, t0 + Duration::from_millis(ms));
            assert!(view.is_empty(), "{ms} ms: nothing pressed in the frame: {view:?}");
            assert_eq!(look, Press::REST, "{ms} ms");
            assert!(!b.moving(), "{ms} ms: no frames");
        }
        assert_eq!(b.release(Some(&Act::Save)), Some(Act::Save), "let go over it, it acts");
        assert!(!b.moving(), "no frames for springing back");
        let (view, look) = drawn(&mut b, kinds, t0 + Duration::from_millis(700));
        assert!(view.is_empty() && look == Press::REST && !b.moving());
        b.press(Act::Save, SAVE, (120.0, 20.0));
        assert_eq!(b.release(Some(&Act::Cancel)), None, "let go elsewhere, it does not");
        assert_eq!(b.held(), None);
    }

    /// T45 (2), guard: a viewer that did not take `Hint::Press` (and a
    /// window drawn with no viewer's recording on) sees the buttons move
    /// as locally.
    #[test]
    fn buttons_move_themselves_for_a_viewer_without_press() {
        let kinds = taking(&[HintKind::Scroll, HintKind::Turn]);
        let t0 = Instant::now();
        let mut b = Buttons::default();
        drawn(&mut b, kinds, t0);
        b.press(Act::Save, SAVE, (120.0, 20.0));
        assert!(b.moving(), "the first frame comes");
        let (view, look) = drawn(&mut b, kinds, t0 + Duration::from_millis(48));
        assert_eq!(view.len(), 1, "pressed in the frame");
        assert!(look.depth > 0.0 && look.at == (0.25, 0.25), "going in, lit where touched: {look:?}");
        assert!(b.moving());
    }
}
