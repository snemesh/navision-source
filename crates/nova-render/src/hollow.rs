// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A plate drawn only near its edge ([`nova_paint::PlateStyle::hollow`]):
//! the middle of a window's frame is filled by the glass under it
//! ([`nova_paint::BackdropStyle::veil`]), so the plate gives up the damage
//! there. Both find the middle with [`middle`], from the same rect, in
//! whole physical pixels: the one leaves out exactly what the other fills.
//! Drawn elsewhere (into what glass over it sees, smaller), the hole goes
//! with the element, as the veil goes with its glass.

use crate::snap_rect;
use nova_anim::RectF;
use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform},
};

/// The middle of `rect` (logical) deeper than `inset` from its edge, in
/// whole physical pixels on the output; `None` when nothing is that deep.
pub fn middle(rect: RectF, inset: f32, scale: f64) -> Option<Rectangle<i32, Physical>> {
    let (w, h) = (rect.w - 2.0 * inset, rect.h - 2.0 * inset);
    (inset > 0.0 && w >= 1.0 && h >= 1.0).then(|| snap_rect(RectF::new(rect.x + inset, rect.y + inset, w, h), scale))
}

/// The wrapped element, drawn everywhere but in its `hole`.
#[derive(Debug)]
pub struct Hollow<E> {
    inner: E,
    /// Relative to the element, physical px, when it is drawn at `size`.
    hole: Rectangle<i32, Physical>,
    size: Size<i32, Physical>,
}

impl<E: Element> Hollow<E> {
    /// `inner`, as it is on the output at `scale`, without `hole` (physical px on the output).
    pub fn new(inner: E, hole: Rectangle<i32, Physical>, scale: Scale<f64>) -> Self {
        let g = inner.geometry(scale);
        Self { hole: Rectangle::new(hole.loc - g.loc, hole.size), size: g.size, inner }
    }

    /// The hole when the element is drawn at `dst`, relative to it: where
    /// it is on the output, or as much smaller as `dst` is.
    fn hole_in(&self, dst: Size<i32, Physical>) -> Rectangle<i32, Physical> {
        if dst == self.size || self.size.w <= 0 || self.size.h <= 0 {
            return self.hole;
        }
        let (kx, ky) = (f64::from(dst.w) / f64::from(self.size.w), f64::from(dst.h) / f64::from(self.size.h));
        let at = |v: i32, k: f64| (f64::from(v) * k).round() as i32;
        let (x0, y0) = (at(self.hole.loc.x, kx), at(self.hole.loc.y, ky));
        let (x1, y1) = (at(self.hole.loc.x + self.hole.size.w, kx), at(self.hole.loc.y + self.hole.size.h, ky));
        Rectangle::new((x0, y0).into(), (x1 - x0, y1 - y0).into())
    }
}

/// `rects` without `hole`, both relative to the element.
fn around(rects: impl IntoIterator<Item = Rectangle<i32, Physical>>, hole: Rectangle<i32, Physical>) -> Vec<Rectangle<i32, Physical>> {
    Rectangle::subtract_rects_many(rects, [hole])
}

impl<E: Element> Element for Hollow<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn location(&self, scale: Scale<f64>) -> Point<i32, Physical> {
        self.inner.location(scale)
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn geometry(&self, scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.inner.geometry(scale)
    }
    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        self.inner.damage_since(scale, commit)
    }
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let hole = self.hole_in(self.inner.geometry(scale).size);
        around(self.inner.opaque_regions(scale).iter().copied(), hole).into_iter().collect()
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Hollow<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let damage = around(damage.iter().copied(), self.hole_in(dst.size));
        if damage.is_empty() {
            return Ok(());
        }
        self.inner.draw(frame, src, dst, &damage, opaque_regions)
    }

    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A plate 600 × 450 px at (150, 75) on the output.
    struct Plate(Id);

    impl Element for Plate {
        fn id(&self) -> &Id {
            &self.0
        }
        fn current_commit(&self) -> CommitCounter {
            CommitCounter::default()
        }
        fn src(&self) -> Rectangle<f64, Buffer> {
            Rectangle::from_size((600.0, 450.0).into())
        }
        fn geometry(&self, _: Scale<f64>) -> Rectangle<i32, Physical> {
            Rectangle::new((150, 75).into(), (600, 450).into())
        }
    }

    #[test]
    fn the_middle_is_left_out_of_the_damage_in_whole_pixels() {
        // A frame at 1.5: its middle 16 px in.
        let hole = middle(RectF::new(100.0, 50.0, 400.0, 300.0), 16.0, 1.5).expect("deep enough");
        assert_eq!(hole, Rectangle::new((174, 99).into(), (552, 402).into()));
        let plate = Hollow::new(Plate(Id::new()), hole, Scale::from(1.5));
        // All of it damaged where it is on the output: what is left is the ring.
        let all = Rectangle::from_size((600, 450).into());
        let inside = plate.hole_in(all.size);
        assert_eq!(inside, Rectangle::new((24, 24).into(), (552, 402).into()));
        let left = around([all], inside);
        let px: i32 = left.iter().map(|r| r.size.w * r.size.h).sum();
        assert_eq!(px, 600 * 450 - 552 * 402);
        assert!(left.iter().all(|r| !r.overlaps(inside)));
    }

    #[test]
    fn drawn_smaller_its_hole_shrinks_with_it() {
        let hole = Rectangle::new((174, 99).into(), (552, 402).into());
        let plate = Hollow::new(Plate(Id::new()), hole, Scale::from(1.5));
        assert_eq!(plate.hole_in((150, 112).into()), Rectangle::new((6, 6).into(), (138, 100).into()), "a quarter as big, into what glass over it sees");
    }

    #[test]
    fn nothing_is_left_out_of_a_small_plate() {
        assert_eq!(middle(RectF::new(0.0, 0.0, 30.0, 300.0), 16.0, 2.0), None);
        assert_eq!(middle(RectF::new(0.0, 0.0, 300.0, 300.0), 0.0, 2.0), None, "not hollow");
    }
}
