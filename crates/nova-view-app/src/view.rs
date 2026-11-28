// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the picture is in the window, and the way between the window's
//! logical pixels and the picture's: fitted into the room (never blown up
//! past its own pixels on the screen), or zoomed in about a centre kept on
//! the picture.

use nova_anim::RectF;

/// The closest zoom: screen px per picture pixel (1600 %, as Preview).
pub const MAX_ZOOM: f32 = 16.0;

/// A point of the picture, its pixels.
pub type Pt = (f32, f32);

/// Zoomed: `k` logical px per picture pixel, `center` (a picture point)
/// in the middle of the room when the picture overflows it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zoom {
    pub k: f32,
    pub center: Pt,
}

/// The part `region` of the picture (its pixels) shown in `rect`
/// (logical px), in the `room` the window keeps for it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub rect: RectF,
    pub region: RectF,
    /// Logical px per picture pixel.
    pub k: f32,
    /// The `k` at which the whole picture fits the room.
    pub fit: f32,
    pub room: RectF,
    /// The picture's size, px.
    pub size: (f32, f32),
    /// The `k` of 100 %: one picture pixel on one screen pixel (1 / the
    /// window's scale).
    pub actual: f32,
}

impl View {
    /// A picture of `size` px in `room` on a screen of `scale` screen px
    /// per logical px: fitted and centred, or at `zoom` (kept between
    /// fitted and [`MAX_ZOOM`]) showing the part around its centre, which
    /// stays where the picture still fills the room.
    pub fn show(room: RectF, size: (u32, u32), zoom: Option<Zoom>, scale: f32) -> View {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let actual = 1.0 / scale.max(0.25);
        let fit = (room.w / w).min(room.h / h).min(actual);
        let k = zoom.map_or(fit, |z| z.k.clamp(fit, (MAX_ZOOM * actual).max(fit)));
        let center = zoom.map_or((w / 2.0, h / 2.0), |z| z.center);
        // Each way: centred when it fits, else the part around the centre.
        let axis = |len: f32, at: f32, room_len: f32, c: f32| {
            if len * k <= room_len + 0.5 {
                ((at + (room_len - len * k) / 2.0).round(), len * k, 0.0, len)
            } else {
                let seen = room_len / k;
                let c = c.clamp(seen / 2.0, len - seen / 2.0);
                (at, room_len, c - seen / 2.0, seen)
            }
        };
        let (x, rw, rx, sw) = axis(w, room.x, room.w, center.0);
        let (y, rh, ry, sh) = axis(h, room.y, room.h, center.1);
        View { rect: RectF::new(x, y, rw, rh), region: RectF::new(rx, ry, sw, sh), k, fit, room, size: (w, h), actual }
    }

    /// The zoom in screen px per picture pixel: 1 is 100 %.
    pub fn percent(self) -> f32 {
        self.k / self.actual
    }

    /// Closer than fitted.
    pub fn zoomed(self) -> bool {
        self.k > self.fit * 1.001
    }

    /// The picture point in the middle of what is shown.
    pub fn center(self) -> Pt {
        (self.region.x + self.region.w / 2.0, self.region.y + self.region.h / 2.0)
    }

    pub fn to_picture(self, pos: (f32, f32)) -> Pt {
        (self.region.x + (pos.0 - self.rect.x) / self.k, self.region.y + (pos.1 - self.rect.y) / self.k)
    }

    /// Where the picture's part `r` (its pixels) is in the window.
    pub fn window_rect(self, r: RectF) -> RectF {
        RectF::new(self.rect.x + (r.x - self.region.x) * self.k, self.rect.y + (r.y - self.region.y) * self.k, r.w * self.k, r.h * self.k)
    }

    /// The zoom at `k` (logical px per picture pixel) that keeps the picture's point under `pos` (the
    /// room's middle without one) where it is; none when that is fitted.
    pub fn zoom_to(self, k: f32, pos: Option<(f32, f32)>) -> Option<Zoom> {
        let k = k.clamp(self.fit, (MAX_ZOOM * self.actual).max(self.fit));
        let middle = (self.room.x + self.room.w / 2.0, self.room.y + self.room.h / 2.0);
        let at = pos.unwrap_or(middle);
        let p = self.to_picture(at);
        ((k / self.fit - 1.0).abs() > 0.001).then(|| Zoom { k, center: (p.0 + (middle.0 - at.0) / k, p.1 + (middle.1 - at.1) / k) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: RectF = RectF { x: 0.0, y: 60.0, w: 1000.0, h: 600.0 };

    #[test]
    fn a_picture_fits_the_room_and_a_small_one_keeps_its_pixels() {
        let v = View::show(ROOM, (4000, 3000), None, 1.0);
        assert!((v.k - 0.2).abs() < 1e-6 && !v.zoomed());
        assert_eq!(v.rect, RectF::new(100.0, 60.0, 800.0, 600.0), "centred across");
        assert_eq!(v.region, RectF::new(0.0, 0.0, 4000.0, 3000.0));
        let small = View::show(ROOM, (200, 100), None, 1.0);
        assert_eq!((small.k, small.rect), (1.0, RectF::new(400.0, 310.0, 200.0, 100.0)));
    }

    #[test]
    fn on_a_scaled_screen_100_percent_is_the_screen_s_own_pixels() {
        // At 1.5 a 300×150 picture takes 200×100 logical px: no stretching.
        let small = View::show(ROOM, (300, 150), None, 1.5);
        assert!((small.k - 1.0 / 1.5).abs() < 1e-6 && (small.percent() - 1.0).abs() < 1e-6);
        assert!((small.rect.w - 200.0).abs() < 1e-3 && !small.zoomed());
        let big = View::show(ROOM, (4000, 3000), None, 2.0);
        let z = big.zoom_to(big.actual, None).unwrap();
        let v = View::show(ROOM, (4000, 3000), Some(z), 2.0);
        assert!((v.percent() - 1.0).abs() < 1e-6 && (v.region.w - 2000.0).abs() < 1e-2, "{v:?}");
        let most = View::show(ROOM, (4000, 3000), Some(Zoom { k: 99.0, center: (0.0, 0.0) }), 2.0);
        assert!((most.percent() - MAX_ZOOM).abs() < 1e-4);
    }

    #[test]
    fn zoomed_the_point_under_the_pointer_stays_and_the_centre_stays_on_the_picture() {
        let fit = View::show(ROOM, (4000, 3000), None, 1.0);
        let at = (300.0, 200.0);
        let p = fit.to_picture(at);
        let z = fit.zoom_to(1.0, Some(at)).unwrap();
        let v = View::show(ROOM, (4000, 3000), Some(z), 1.0);
        assert!(v.zoomed() && v.rect == ROOM, "fills the room: {v:?}");
        let q = v.to_picture(at);
        assert!((q.0 - p.0).abs() < 0.5 && (q.1 - p.1).abs() < 0.5, "{p:?} → {q:?}");
        let corner = View::show(ROOM, (4000, 3000), Some(Zoom { k: 1.0, center: (-9e9, -9e9) }), 1.0);
        assert_eq!((corner.region.x, corner.region.y), (0.0, 0.0));
        assert_eq!(fit.zoom_to(0.01, None), None, "not past fitted");
        assert_eq!(View::show(ROOM, (4000, 3000), Some(Zoom { k: 99.0, center: (0.0, 0.0) }), 1.0).k, MAX_ZOOM);
        let r = v.window_rect(v.region);
        assert!((r.x - v.rect.x).abs() < 1e-3 && (r.w - v.rect.w).abs() < 1e-2);
    }
}
