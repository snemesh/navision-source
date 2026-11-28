// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the picture is in the window, and the way between the window's
//! logical pixels and the picture's.

use nova_anim::RectF;
use nova_shot::Pt;

/// The window body's smallest size: the toolbar fits.
pub const MIN_SIZE: (u32, u32) = (960, 520);
/// Room for the toolbar above the picture.
pub const TOP: f32 = 76.0;
/// Margin around the picture.
pub const PAD: f32 = 22.0;
/// How far the stage under the picture reaches past its room, into the margin.
pub const STAGE: f32 = 8.0;
/// The largest window the editor opens with, logical px.
const MAX_SIZE: (f32, f32) = (1320.0, 900.0);

/// The window that fits a picture of `px` pixels, as large as the
/// picture or [`MAX_SIZE`], at least [`MIN_SIZE`].
pub fn window_size((w, h): (u32, u32)) -> (u32, u32) {
    let room = (MAX_SIZE.0 - 2.0 * PAD, MAX_SIZE.1 - TOP - PAD);
    let k = (room.0 / w.max(1) as f32).min(room.1 / h.max(1) as f32).min(1.0);
    let (bw, bh) = (w as f32 * k + 2.0 * PAD, h as f32 * k + TOP + PAD);
    (bw.round().max(MIN_SIZE.0 as f32) as u32, bh.round().max(MIN_SIZE.1 as f32) as u32)
}

/// A picture this big opens in a maximized window: a whole screen's
/// screenshot wants the room (the compositor gives a new window ~60 % of it).
pub fn opens_maximized((w, h): (u32, u32)) -> bool {
    w >= 1200 || h >= 700
}

/// The closest zoom: logical px per picture pixel.
pub const MAX_ZOOM: f32 = 8.0;
/// The farthest: this part of the fitted size, room around the picture to
/// draw marks into (the canvas grows to them).
pub const MIN_OUT: f32 = 0.5;

/// The picture zoomed in (or out, smaller than it fits): `k` logical px
/// per picture pixel, `center` (a picture point) in the middle of the room
/// when the picture overflows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub k: f32,
    pub center: Pt,
}

/// What the AI card takes from the body, logical px: a band at the bottom
/// (under the picture) or at the right (beside it).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edges {
    pub right: f32,
    pub bottom: f32,
}

/// The part `region` of the picture (its pixels) shown in `rect`
/// (logical px): all of `whole` fitted, or a part of it zoomed in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub rect: RectF,
    pub region: RectF,
    /// Logical px per picture pixel.
    pub k: f32,
    /// What can be shown: the crop (all of the picture while cropping).
    pub whole: RectF,
    /// The room for the picture: below the toolbar, beside or above the AI card.
    pub room: RectF,
    /// The `k` at which `whole` fits the room.
    pub fit: f32,
}

impl View {
    /// `whole` fitted into the body below the toolbar and clear of `edges`
    /// (the AI card's room), centred, never larger than its own pixels; or
    /// at `zoom`: a picture larger than the room shows the part around the
    /// zoom's centre (kept on the picture).
    pub fn show(body: (f32, f32), whole: RectF, edges: Edges, zoom: Option<Zoom>) -> View {
        let below = edges.bottom.max(PAD);
        let room = RectF::new(PAD, TOP, (body.0 - 2.0 * PAD - edges.right).max(1.0), (body.1 - TOP - below).max(1.0));
        let fit = (room.w / whole.w.max(1.0)).min(room.h / whole.h.max(1.0)).min(1.0);
        let k = zoom.map_or(fit, |z| z.k.clamp(fit * MIN_OUT, MAX_ZOOM.max(fit)));
        let center = zoom.map_or((whole.x + whole.w / 2.0, whole.y + whole.h / 2.0), |z| z.center);
        // Each way: centred when it fits, else the part around the centre.
        let axis = |start: f32, len: f32, room_at: f32, room_len: f32, c: f32| {
            if len * k <= room_len + 0.5 {
                ((room_at + (room_len - len * k) / 2.0).round(), len * k, start, len)
            } else {
                let seen = room_len / k;
                let c = c.clamp(start + seen / 2.0, start + len - seen / 2.0);
                (room_at, room_len, c - seen / 2.0, seen)
            }
        };
        let (x, w, rx, rw) = axis(whole.x, whole.w, room.x, room.w, center.0);
        let (y, h, ry, rh) = axis(whole.y, whole.h, room.y, room.h, center.1);
        View { rect: RectF::new(x, y, w, h), region: RectF::new(rx, ry, rw, rh), k, whole, room, fit }
    }

    /// Closer than fitted.
    pub fn zoomed(self) -> bool {
        self.k > self.fit * 1.001
    }

    /// As large as the room lets it be: neither zoomed in nor out.
    pub fn fitted(self) -> bool {
        (self.k / self.fit - 1.0).abs() <= 0.001
    }

    /// Where marks can be drawn: the room and the stage's rim around it.
    pub fn stage(self) -> RectF {
        RectF::new(self.room.x - STAGE, self.room.y - STAGE, self.room.w + 2.0 * STAGE, self.room.h + 2.0 * STAGE)
    }

    /// The picture point at `pos`, kept on the stage: a drag past the
    /// window's edge stays where marks can be seen.
    pub fn on_stage(self, pos: (f32, f32)) -> Pt {
        let s = self.stage();
        self.to_picture((pos.0.clamp(s.x, s.x + s.w), pos.1.clamp(s.y, s.y + s.h)))
    }

    /// The picture point in the middle of what is shown.
    pub fn center(self) -> Pt {
        (self.region.x + self.region.w / 2.0, self.region.y + self.region.h / 2.0)
    }

    pub fn to_picture(self, pos: (f32, f32)) -> Pt {
        (self.region.x + (pos.0 - self.rect.x) / self.k, self.region.y + (pos.1 - self.rect.y) / self.k)
    }

    pub fn to_window(self, p: Pt) -> (f32, f32) {
        (self.rect.x + (p.0 - self.region.x) * self.k, self.rect.y + (p.1 - self.region.y) * self.k)
    }

    pub fn window_rect(self, r: RectF) -> RectF {
        let (x, y) = self.to_window((r.x, r.y));
        RectF::new(x, y, r.w * self.k, r.h * self.k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_fits_below_the_toolbar_and_points_go_both_ways() {
        let v = View::show((1000.0, 700.0), RectF::new(0.0, 0.0, 3840.0, 2160.0), Edges::default(), None);
        assert!(v.rect.y >= TOP && v.rect.x >= PAD && v.rect.x + v.rect.w <= 1000.0 - PAD + 0.5);
        assert!((v.rect.w / v.rect.h - 16.0 / 9.0).abs() < 0.01);
        let p = v.to_picture(v.to_window((1234.0, 567.0)));
        assert!((p.0 - 1234.0).abs() < 0.01 && (p.1 - 567.0).abs() < 0.01);
        // A small picture is not blown up.
        assert_eq!(View::show((1000.0, 700.0), RectF::new(0.0, 0.0, 200.0, 100.0), Edges::default(), None).k, 1.0);
        // The AI card's room is left free.
        let short = View::show((1000.0, 700.0), RectF::new(0.0, 0.0, 3840.0, 2160.0), Edges { bottom: 300.0, right: 0.0 }, None);
        assert!(short.rect.y + short.rect.h <= 400.0 + 0.5);
        let narrow = View::show((1000.0, 700.0), RectF::new(0.0, 0.0, 300.0, 3000.0), Edges { bottom: 0.0, right: 400.0 }, None);
        assert!(narrow.room.x + narrow.room.w <= 1000.0 - PAD - 400.0 + 0.5);
        // A crop shows its own part.
        let c = View::show((1000.0, 700.0), RectF::new(100.0, 50.0, 400.0, 300.0), Edges::default(), None);
        assert_eq!(c.to_picture((c.rect.x, c.rect.y)), (100.0, 50.0));
    }

    #[test]
    fn zoomed_in_the_room_shows_the_part_around_the_centre() {
        let whole = RectF::new(0.0, 0.0, 3840.0, 2160.0);
        let fit = View::show((1000.0, 700.0), whole, Edges::default(), None);
        assert!(!fit.zoomed() && fit.region == whole);
        let z = View::show((1000.0, 700.0), whole, Edges::default(), Some(Zoom { k: 1.0, center: (1000.0, 1000.0) }));
        assert!(z.zoomed());
        assert_eq!(z.rect, z.room, "the picture fills the room");
        assert_eq!(z.center(), (1000.0, 1000.0));
        assert_eq!((z.region.w, z.region.h), (z.room.w, z.room.h), "one picture pixel per logical pixel");
        let p = z.to_picture(z.to_window((1234.0, 567.0)));
        assert!((p.0 - 1234.0).abs() < 0.01 && (p.1 - 567.0).abs() < 0.01);
        // The centre stays where the picture still fills the room.
        let edge = View::show((1000.0, 700.0), whole, Edges::default(), Some(Zoom { k: 1.0, center: (-500.0, 9000.0) }));
        assert_eq!((edge.region.x, edge.region.y + edge.region.h), (0.0, 2160.0));
        // Too far out is half the fitted size, centred, with room around;
        // a narrow picture stays centred across.
        let out = View::show((1000.0, 700.0), whole, Edges::default(), Some(Zoom { k: 0.01, center: (0.0, 0.0) }));
        assert!((out.k - fit.k * MIN_OUT).abs() < 1e-6 && !out.zoomed() && !out.fitted() && fit.fitted());
        assert!(out.rect.x > out.room.x + out.room.w / 5.0, "{out:?}");
        assert_eq!(out.region, whole);
        let far = out.on_stage((-500.0, -500.0));
        assert!(far.0 < 0.0 && far.1 < 0.0, "past the picture, on the stage: {far:?}");
        let tall = View::show((1000.0, 700.0), RectF::new(0.0, 0.0, 300.0, 3000.0), Edges::default(), Some(Zoom { k: 1.0, center: (0.0, 1500.0) }));
        assert_eq!((tall.region.x, tall.region.w, tall.rect.w), (0.0, 300.0, 300.0));
        assert!(tall.rect.x > tall.room.x && tall.region.h < 3000.0);
    }

    #[test]
    fn the_window_fits_the_picture() {
        assert_eq!(window_size((3840, 2160)).0, 1320);
        assert_eq!(window_size((400, 300)), MIN_SIZE, "small pictures get the smallest window");
        assert!(opens_maximized((1920, 1080)) && opens_maximized((800, 900)) && !opens_maximized((640, 400)));
        let (w, h) = window_size((1200, 2400));
        assert!(h <= 900 && w >= MIN_SIZE.0);
    }
}
