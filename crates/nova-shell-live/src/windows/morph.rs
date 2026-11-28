// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window NovaOS gives another size (maximized, restored, made
//! fullscreen, a layout giving it another tile) morphs from the frame it
//! was drawn at to its new one instead of jumping there at its old size
//! and then to the new one a frame later, as in niri: the picture of it
//! taken before is drawn stretched to a frame that springs to the new one
//! ([`Role::GLIDE`]), and once its app has drawn the new size, a picture of
//! that fades in over it. When the frame arrives and the new picture is
//! in, the window itself is drawn again — the same pixels. An app that
//! has not drawn its new size by the time the frame arrives is drawn as it
//! is. A window resized again on its way goes on from where it is drawn.
//! With less motion nothing morphs. No time, GPU or Wayland in here: the
//! pictures are `P`.

use nova_anim::{AnimatedRect, RectF, Role, Tween};
use nova_core::{Rect, WindowId};

/// Size changes smaller than this are not worth a morph.
const STILL: f32 = 0.5;

/// A picture of a window: the size of its frame in it, and the room
/// around the frame its shadow takes: left, top, right, bottom.
pub struct Shot<P> {
    pub picture: P,
    pub frame: (f32, f32),
    pub margins: [f32; 4],
}

impl<P> Shot<P> {
    /// Where the picture goes when the window's frame is drawn at `frame`:
    /// stretched so that its frame covers that, the shadow with it.
    pub fn around(&self, frame: Rect) -> Rect {
        let [l, t, r, b] = self.margins;
        let (sx, sy) = (frame.w / self.frame.0.max(1.0), frame.h / self.frame.1.max(1.0));
        Rect::new(frame.x - l * sx, frame.y - t * sy, (l + self.frame.0 + r) * sx, (t + self.frame.1 + b) * sy)
    }
}

struct Morph<P> {
    /// The frame it is drawn at, on its way to the new one.
    rect: AnimatedRect,
    /// What it looked like before; let go once the new one is all in.
    old: Option<Shot<P>>,
    /// What it looks like at its new size, once its app drew that.
    new: Option<Shot<P>>,
    /// How far the new picture has faded in over the old, 0 to 1.
    fade: Tween,
}

pub struct Morphs<P> {
    list: Vec<(WindowId, Morph<P>)>,
}

impl<P> Default for Morphs<P> {
    fn default() -> Self {
        Self { list: Vec::new() }
    }
}

/// Whether a window whose frame was `from` and is `to` changed size.
pub fn resized(from: Rect, to: Rect) -> bool {
    (from.w - to.w).abs() >= STILL || (from.h - to.h).abs() >= STILL
}

fn rectf(r: Rect) -> RectF {
    RectF::new(r.x, r.y, r.w, r.h)
}

fn rect(r: RectF) -> Rect {
    Rect::new(r.x, r.y, r.w, r.h)
}

impl<P> Morphs<P> {
    pub fn is_still(&self) -> bool {
        self.list.is_empty()
    }

    fn get(&self, id: WindowId) -> Option<&Morph<P>> {
        self.list.iter().find(|(w, _)| *w == id).map(|(_, m)| m)
    }

    fn get_mut(&mut self, id: WindowId) -> Option<&mut Morph<P>> {
        self.list.iter_mut().find(|(w, _)| *w == id).map(|(_, m)| m)
    }

    pub fn has(&self, id: WindowId) -> bool {
        self.get(id).is_some()
    }

    /// The frame window `id` is drawn at while it morphs.
    pub fn frame(&self, id: WindowId) -> Option<Rect> {
        self.get(id).map(|m| rect(m.rect.current()))
    }

    /// Window `id` was drawn at `from` and goes to `to`, `old` a picture of
    /// it as it was (taken only for a window that does not morph yet).
    /// True when it morphs.
    pub fn start(&mut self, id: WindowId, from: Rect, to: Rect, old: Option<Shot<P>>, motion: bool) -> bool {
        if !motion {
            self.list.retain(|(w, _)| *w != id);
            return false;
        }
        if let Some(m) = self.get_mut(id) {
            // On from what it shows now, to the size its app is to draw next.
            if let Some(new) = m.new.take() {
                m.old = Some(new);
            }
            m.fade = Tween::new(0.0);
            m.rect.set_target(rectf(to));
            return true;
        }
        let Some(old) = old.filter(|_| resized(from, to)) else { return false };
        let mut r = AnimatedRect::new(rectf(from), Role::GLIDE.spring);
        r.set_target(rectf(to));
        self.list.push((id, Morph { rect: r, old: Some(old), new: None, fade: Tween::new(0.0) }));
        true
    }

    /// The windows morphing whose app has not drawn the new size yet, each
    /// with the frame it goes to.
    pub fn waiting(&self) -> Vec<(WindowId, Rect)> {
        self.list.iter().filter(|(_, m)| m.new.is_none()).map(|(id, m)| (*id, rect(m.rect.target()))).collect()
    }

    /// Window `id`'s app drew its new size: `new` fades in over the old.
    pub fn arrived(&mut self, id: WindowId, new: Shot<P>, motion: bool) {
        if let Some(m) = self.get_mut(id) {
            m.new = Some(new);
            Role::GLIDE.fade_to(&mut m.fade, 1.0, motion);
        }
    }

    /// The pictures window `id` is drawn as with its frame at `frame`,
    /// bottom first, each where it goes and how opaque.
    pub fn layers(&self, id: WindowId, frame: Rect) -> Vec<(&P, Rect, f32)> {
        let Some(m) = self.get(id) else { return Vec::new() };
        let old = m.old.iter().map(|s| (&s.picture, s.around(frame), 1.0));
        let new = m.new.iter().map(|s| (&s.picture, s.around(frame), m.fade.value().clamp(0.0, 1.0)));
        old.chain(new).collect()
    }

    /// Where the morphing windows are drawn and go: each from its frame now
    /// to its new one, as one rect.
    pub fn areas(&self) -> impl Iterator<Item = Rect> + '_ {
        self.list.iter().map(|(_, m)| {
            let (a, b) = (m.rect.current(), m.rect.target());
            let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
            Rect::new(x0, y0, (a.x + a.w).max(b.x + b.w) - x0, (a.y + a.h).max(b.y + b.h) - y0)
        })
    }

    /// Move on by `dt` seconds; a window whose frame arrived with its new
    /// picture in (or whose app drew nothing new on the way) is drawn
    /// itself again. True while one moves.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for (_, m) in &mut self.list {
            moving |= m.rect.step(dt) | m.fade.step(dt);
            if m.new.is_some() && m.fade.is_settled() {
                m.old = None;
            }
        }
        self.list.retain(|(_, m)| !m.rect.is_settled() || (m.new.is_some() && !m.fade.is_settled()));
        moving
    }

    /// Window `id` is drawn as itself from now on.
    pub fn stop(&mut self, id: WindowId) {
        self.list.retain(|(w, _)| *w != id);
    }

    /// Forget the windows `alive` says are gone.
    pub fn forget(&mut self, alive: impl Fn(WindowId) -> bool) {
        self.list.retain(|(id, _)| alive(*id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: WindowId = WindowId(1);
    const SMALL: Rect = Rect { x: 200.0, y: 150.0, w: 600.0, h: 400.0 };
    const BIG: Rect = Rect { x: 0.0, y: 30.0, w: 1280.0, h: 770.0 };

    fn shot(name: &'static str) -> Option<Shot<&'static str>> {
        Some(Shot { picture: name, frame: (600.0, 400.0), margins: [10.0, 5.0, 10.0, 20.0] })
    }

    fn run(m: &mut Morphs<&'static str>, secs: f32) -> bool {
        let mut moving = false;
        for _ in 0..(secs * 60.0) as usize {
            moving = m.step(1.0 / 60.0);
        }
        moving
    }

    #[test]
    fn maximized_it_grows_from_where_it_was_as_its_old_picture() {
        let mut m = Morphs::default();
        assert!(m.start(A, SMALL, BIG, shot("old"), true));
        assert_eq!(m.frame(A), Some(SMALL), "drawn where it was, at its old size");
        let layers = m.layers(A, SMALL);
        assert_eq!(layers, vec![(&"old", Rect::new(190.0, 145.0, 620.0, 425.0), 1.0)], "with its shadow's room around it");
        let twice = m.layers(A, Rect::new(0.0, 0.0, 1200.0, 800.0))[0].1;
        assert_eq!(twice, Rect::new(-20.0, -10.0, 1240.0, 850.0), "stretched, its frame over the frame drawn, the shadow too");
        run(&mut m, 0.1);
        let f = m.frame(A).unwrap();
        assert!(f.w > SMALL.w && f.w < BIG.w && f.x < SMALL.x && f.x > BIG.x, "on its way, in size and place: {f:?}");
    }

    #[test]
    fn once_its_app_drew_the_new_size_that_fades_in_and_it_is_itself_again() {
        let mut m = Morphs::default();
        m.start(A, SMALL, BIG, shot("old"), true);
        assert_eq!(m.waiting(), vec![(A, BIG)]);
        run(&mut m, 0.05);
        m.arrived(A, shot("new").unwrap(), true);
        assert!(m.waiting().is_empty());
        run(&mut m, 0.05);
        let f = m.frame(A).unwrap();
        let layers = m.layers(A, f);
        assert_eq!(layers.len(), 2);
        assert_eq!((layers[0].0, layers[0].2), (&"old", 1.0), "the old under it, whole");
        assert!(layers[1].0 == &"new" && layers[1].2 > 0.0 && layers[1].2 < 1.0, "the new fading in: {:?}", layers[1]);
        assert!(!run(&mut m, 2.0) && m.is_still(), "arrived: the window itself again");
    }

    #[test]
    fn an_app_that_draws_nothing_new_is_drawn_as_it_is_once_the_frame_arrived() {
        let mut m = Morphs::default();
        m.start(A, SMALL, BIG, shot("old"), true);
        let mut t = 0.0;
        while m.step(1.0 / 60.0) {
            t += 1.0 / 60.0;
            assert!(t < 3.0, "it arrives");
        }
        assert!(m.is_still() && t > 0.1);
    }

    #[test]
    fn resized_again_on_its_way_it_goes_on_from_where_it_is_drawn() {
        let mut m = Morphs::default();
        m.start(A, SMALL, BIG, shot("old"), true);
        run(&mut m, 0.1);
        m.arrived(A, shot("big").unwrap(), true);
        run(&mut m, 0.05);
        let mid = m.frame(A).unwrap();
        assert!(m.start(A, BIG, SMALL, None, true), "no new picture needed: it has one");
        assert_eq!(m.frame(A), Some(mid), "no jump");
        let layers = m.layers(A, mid);
        assert_eq!(layers.iter().map(|l| *l.0).collect::<Vec<_>>(), ["big"], "from what it shows now");
        assert_eq!(m.waiting(), vec![(A, SMALL)], "waiting for the small one");
    }

    /// T52 (test-writer): the Mac's pictures are a window's content, not
    /// its whole frame: inside the frame, the margins are less than
    /// nothing. Stretched, the content lands where it does in the
    /// compositor's whole picture, and the new one is all in 200 ms after
    /// its app drew it (`Fade::APPEAR`), as the compositor's.
    #[test]
    fn a_picture_of_the_content_alone_stretches_with_the_frame_and_the_new_is_in_within_200_ms() {
        let content = Shot { picture: "old", frame: (600.0, 400.0), margins: [0.0, -44.0, 0.0, 0.0] };
        assert_eq!(content.around(SMALL), Rect::new(200.0, 194.0, 600.0, 356.0), "at its frame: under the title bar");
        assert_eq!(content.around(Rect::new(0.0, 0.0, 1200.0, 800.0)), Rect::new(0.0, 88.0, 1200.0, 712.0), "stretched, the title bar's room with it");
        let mut m = Morphs::default();
        m.start(A, SMALL, BIG, Some(content), true);
        m.arrived(A, Shot { picture: "new", frame: (1280.0, 770.0), margins: [0.0, -44.0, 0.0, 0.0] }, true);
        run(&mut m, 0.1);
        let half = m.layers(A, m.frame(A).unwrap())[1].2;
        assert!(half > 0.0 && half < 1.0, "half way: {half}");
        run(&mut m, 0.11);
        let layers = m.frame(A).map(|f| m.layers(A, f)).unwrap_or_default();
        assert!(layers.iter().all(|l| *l.0 == "new" && l.2 == 1.0), "200 ms on, the new one alone, all in: {:?}", layers);
    }

    #[test]
    fn a_move_without_new_size_or_less_motion_does_not_morph() {
        let mut m = Morphs::default();
        assert!(!m.start(A, SMALL, Rect { x: 0.0, ..SMALL }, shot("old"), true), "only a move: that glides");
        assert!(!m.start(A, SMALL, BIG, None, true), "no picture of it: nothing to morph");
        assert!(!m.start(A, SMALL, BIG, shot("old"), false) && m.is_still());
        m.start(A, SMALL, BIG, shot("old"), true);
        m.forget(|id| id != A);
        assert!(m.is_still());
    }
}
