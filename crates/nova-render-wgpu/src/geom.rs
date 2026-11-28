// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Rectangles in whole physical pixels, and where a prim laid out in
//! logical px lands on them: rounded the way NovaOS rounds them, so the two
//! renderers colour the same pixels.

use nova_anim::RectF;

/// A rectangle of whole physical pixels on the canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Px {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Px {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// What both cover; `None` when they do not meet.
    pub fn intersect(&self, o: Px) -> Option<Px> {
        let (x0, y0) = (self.x.max(o.x), self.y.max(o.y));
        let (x1, y1) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        (x1 > x0 && y1 > y0).then(|| Px::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// The smallest rectangle covering both (an empty one covers nothing).
    pub fn union(&self, o: Px) -> Px {
        if self.is_empty() {
            return o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x0, y0) = (self.x.min(o.x), self.y.min(o.y));
        let (x1, y1) = (self.right().max(o.right()), self.bottom().max(o.bottom()));
        Px::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// Grown by `by` pixels on every side.
    pub fn grown(&self, by: i32) -> Px {
        Px::new(self.x - by, self.y - by, self.w + 2 * by, self.h + 2 * by)
    }

    pub fn overlaps(&self, o: Px) -> bool {
        self.intersect(o).is_some()
    }

    /// As four floats, for a shader.
    pub fn f32x4(&self) -> [f32; 4] {
        [self.x as f32, self.y as f32, self.w as f32, self.h as f32]
    }
}

/// A rectangle of whole logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    /// Where an element laid out in whole logical px is drawn: each of its
    /// corner and size scaled and rounded on its own, as Smithay does
    /// (`Rectangle::to_physical_precise_round`).
    pub fn to_px(self, scale: f64) -> Px {
        let r = |v: i32| (f64::from(v) * scale).round() as i32;
        Px::new(r(self.x), r(self.y), r(self.w), r(self.h))
    }
}

/// `r` in whole logical pixels: its edges rounded, at least one pixel a side.
pub fn to_area(r: RectF) -> Area {
    let (x0, y0) = (r.x.round() as i32, r.y.round() as i32);
    let (x1, y1) = ((r.x + r.w).round() as i32, (r.y + r.h).round() as i32);
    Area { x: x0, y: y0, w: (x1 - x0).max(1), h: (y1 - y0).max(1) }
}

/// `pos` (logical) at the whole physical pixel nearest to it.
pub fn snap_point(pos: (f32, f32), scale: f64) -> (i32, i32) {
    ((f64::from(pos.0) * scale).round() as i32, (f64::from(pos.1) * scale).round() as i32)
}

/// A texture of `px` pixels drawn 1:1 with its top left at `pos` (logical).
pub fn texel_rect(pos: (f32, f32), px: (i32, i32), scale: f64) -> Px {
    let (x, y) = snap_point(pos, scale);
    Px::new(x, y, px.0.max(1), px.1.max(1))
}

/// `rect` (logical) in whole physical pixels: its corner snapped, its size
/// the nearest whole pixels on its own (what a picture rasterized for it
/// measures, so it is drawn 1:1).
pub fn snap_rect(rect: RectF, scale: f64) -> Px {
    let px = |v: f32| (v * scale as f32).round().max(1.0) as i32;
    let (x, y) = snap_point((rect.x, rect.y), scale);
    Px::new(x, y, px(rect.w), px(rect.h))
}

/// A [`nova_paint::Prim::Clip`] rect on the canvas: each edge rounded on
/// its own, as NovaOS's apps cut to it.
pub fn clip_px(rect: RectF, scale: f64) -> Px {
    let px = |v: f32| (f64::from(v) * scale).round() as i32;
    let (x0, y0) = (px(rect.x), px(rect.y));
    Px::new(x0, y0, (px(rect.x + rect.w) - x0).max(0), (px(rect.y + rect.h) - y0).max(0))
}

/// The middle of `rect` (logical) deeper than `inset` from its edge, in
/// whole physical pixels: what a hollow plate leaves out and the veil of
/// the glass under it fills. `None` when nothing is that deep.
pub fn middle(rect: RectF, inset: f32, scale: f64) -> Option<Px> {
    let (w, h) = (rect.w - 2.0 * inset, rect.h - 2.0 * inset);
    (inset > 0.0 && w >= 1.0 && h >= 1.0).then(|| snap_rect(RectF::new(rect.x + inset, rect.y + inset, w, h), scale))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_meet_and_join() {
        let a = Px::new(0, 0, 10, 10);
        let b = Px::new(5, 5, 10, 10);
        assert_eq!(a.intersect(b), Some(Px::new(5, 5, 5, 5)));
        assert_eq!(a.union(b), Px::new(0, 0, 15, 15));
        assert_eq!(a.intersect(Px::new(10, 0, 5, 5)), None, "edges touching do not meet");
        assert_eq!(Px::default().union(b), b, "an empty one covers nothing");
        assert_eq!(a.grown(2), Px::new(-2, -2, 14, 14));
    }

    #[test]
    fn logical_rects_round_like_novaos() {
        assert_eq!(to_area(RectF::new(10.4, 20.6, 40.2, 0.1)), Area { x: 10, y: 21, w: 41, h: 1 });
        assert_eq!(Area { x: 3, y: 5, w: 7, h: 9 }.to_px(1.5), Px::new(5, 8, 11, 14), "each part on its own: 4.5→5, 7.5→8, 10.5→11, 13.5→14");
        assert_eq!(snap_rect(RectF::new(10.3, 7.0, 100.0, 50.4), 1.5), Px::new(15, 11, 150, 76));
        assert_eq!(clip_px(RectF::new(0.0, 10.0, 20.0, 30.0), 2.0), Px::new(0, 20, 40, 60));
        assert_eq!(middle(RectF::new(0.0, 0.0, 100.0, 50.0), 10.0, 1.0), Some(Px::new(10, 10, 80, 30)));
        assert_eq!(middle(RectF::new(0.0, 0.0, 100.0, 20.0), 10.0, 1.0), None, "nothing that deep");
    }
}
