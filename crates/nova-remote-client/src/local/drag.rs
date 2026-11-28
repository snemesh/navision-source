// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The window the pointer drags, moved here before the server has: each
//! frame names the last pointer motion the server laid it out with
//! ([`Moving::seq`]); this side remembers where its pointer was at each
//! motion it sent ([`Trail`]), and moves the window's prims and pixels by
//! how far the pointer went since. The server's next frame has the window
//! further on and an older motion further back, so what is drawn stays
//! under the pointer and settles on the server's own place when it stops.

use nova_paint::Prim;
use nova_remote_protocol::scene::local::Moving;
use std::collections::VecDeque;

/// How many motions are remembered: a second and more of a 120 Hz pointer,
/// longer than any frame takes to come back on a link that is usable at
/// all. A motion older than that is not found, and the window is drawn
/// where the server put it.
const TRAIL: usize = 256;

/// Where the pointer was at each motion sent, newest last.
#[derive(Debug, Default)]
pub struct Trail {
    motions: VecDeque<(u32, (f64, f64))>,
}

impl Trail {
    /// Motion `seq` went to `at` (logical points of the screen).
    pub fn sent(&mut self, seq: u32, at: (f64, f64)) {
        if self.motions.len() == TRAIL {
            self.motions.pop_front();
        }
        self.motions.push_back((seq, at));
    }

    /// Where motion `seq` went, if it is remembered.
    pub fn at(&self, seq: u32) -> Option<(f64, f64)> {
        self.motions.iter().rev().find(|(s, _)| *s == seq).map(|(_, at)| *at)
    }

    /// How far to move the window `moving` names, the hand that drags it
    /// being at `hand` (the pointer, or where the button was let go while
    /// the server still drags): by how far it went since the server's
    /// motion. A motion no longer remembered moves nothing.
    pub fn shift(&self, moving: &Moving, hand: (f64, f64)) -> Option<(f32, f32)> {
        let then = self.at(moving.seq)?;
        let d = ((hand.0 - then.0) as f32, (hand.1 - then.1) as f32);
        (d != (0.0, 0.0)).then_some(d)
    }

    /// A new connection: its motions count from the start again.
    pub fn clear(&mut self) {
        self.motions.clear();
    }
}

/// `prim` moved by `(dx, dy)`. A window's content is placed by its
/// `Place`, which the caller moves with it.
pub fn moved(prim: &Prim, (dx, dy): (f32, f32)) -> Prim {
    let r = |r: nova_anim::RectF| nova_anim::RectF::new(r.x + dx, r.y + dy, r.w, r.h);
    match prim {
        Prim::Shadow { id, frame, style } => Prim::Shadow { id: id.clone(), frame: r(*frame), style: *style },
        Prim::Plate { id, rect, style } => Prim::Plate { id: id.clone(), rect: r(*rect), style: *style },
        Prim::Backdrop { id, rect, style } => Prim::Backdrop { id: id.clone(), rect: r(*rect), style: *style },
        Prim::Text { pos, text, style } => Prim::Text { pos: (pos.0 + dx, pos.1 + dy), text: text.clone(), style: *style },
        Prim::Icon { rect, icon, color } => Prim::Icon { rect: r(*rect), icon: *icon, color: *color },
        Prim::Orb { rect, view } => Prim::Orb { rect: r(*rect), view: *view },
        Prim::Bitmap { rect, bitmap, src } => Prim::Bitmap { rect: r(*rect), bitmap: bitmap.clone(), src: *src },
        Prim::Wallpaper { id, rect, radius, look } => Prim::Wallpaper { id: id.clone(), rect: r(*rect), radius: *radius, look: *look },
        Prim::Clip(Some(rect)) => Prim::Clip(Some(r(*rect))),
        Prim::Content { .. } | Prim::Layers(_) | Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(None) => prim.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_core::WindowId;

    fn moving(seq: u32) -> Moving {
        Moving { window: WindowId(1), from: 0, to: 3, seq }
    }

    #[test]
    fn the_window_goes_as_far_as_the_pointer_went_since_the_server_had_it() {
        let mut trail = Trail::default();
        trail.sent(1, (100.0, 100.0));
        trail.sent(2, (110.0, 104.0));
        trail.sent(3, (130.0, 110.0));
        assert_eq!(trail.shift(&moving(1), (130.0, 110.0)), Some((30.0, 10.0)), "the server had the first motion");
        assert_eq!(trail.shift(&moving(3), (130.0, 110.0)), None, "it has caught up");
        assert_eq!(trail.shift(&moving(9), (130.0, 110.0)), None, "a motion not remembered");
    }

    #[test]
    fn the_trail_keeps_the_newest_motions() {
        let mut trail = Trail::default();
        for seq in 0..(TRAIL as u32 + 10) {
            trail.sent(seq, (f64::from(seq), 0.0));
        }
        assert_eq!(trail.at(5), None, "forgotten");
        assert_eq!(trail.at(TRAIL as u32 + 9), Some((f64::from(TRAIL as u32 + 9), 0.0)));
        assert_eq!(trail.motions.len(), TRAIL);
    }

    #[test]
    fn a_moved_prim_keeps_everything_but_its_place() {
        let plate = Prim::Plate { id: "frame-1".into(), rect: RectF::new(10.0, 20.0, 300.0, 200.0), style: nova_paint::PlateStyle::FLAT };
        let Prim::Plate { id, rect, .. } = moved(&plate, (5.0, -2.0)) else { panic!() };
        assert_eq!((id.as_str(), rect), ("frame-1", RectF::new(15.0, 18.0, 300.0, 200.0)));
        let content = Prim::Content { window: WindowId(1) };
        assert_eq!(moved(&content, (5.0, 5.0)), content, "its pixels go by their place");
        assert_eq!(moved(&Prim::Clip(Some(RectF::new(0.0, 0.0, 4.0, 4.0))), (1.0, 1.0)), Prim::Clip(Some(RectF::new(1.0, 1.0, 4.0, 4.0))));
    }
}
