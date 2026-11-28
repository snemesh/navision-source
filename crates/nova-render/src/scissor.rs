// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Elements drawn only inside a rectangle ([`nova_paint::Prim::Clip`]): a
//! scrolled list's rows cut off where its view ends, a row halfway out of
//! it drawn as far as it is in. Any element works: it is given only the
//! damage inside the rectangle to draw, and the damage tracker learns that
//! it covers nothing outside it.

use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Transform},
};

/// The wrapped element, drawn only inside `clip` (physical px on the output).
#[derive(Debug)]
pub struct Scissor<E> {
    inner: Box<E>,
    clip: Rectangle<i32, Physical>,
}

impl<E: Element> Scissor<E> {
    /// `inner` cut to `clip`; none when nothing of it is inside.
    pub fn new(inner: E, clip: Rectangle<i32, Physical>, scale: Scale<f64>) -> Option<Self> {
        inner.geometry(scale).overlaps(clip).then(|| Self { inner: Box::new(inner), clip })
    }

    /// The clip relative to the element at `loc`, as its damage is.
    fn local(&self, loc: Point<i32, Physical>) -> Rectangle<i32, Physical> {
        Rectangle::new(self.clip.loc - loc, self.clip.size)
    }
}

/// `rects` cut to `clip`; those wholly outside it dropped.
fn within(rects: impl IntoIterator<Item = Rectangle<i32, Physical>>, clip: Rectangle<i32, Physical>) -> Vec<Rectangle<i32, Physical>> {
    rects.into_iter().filter_map(|r| r.intersection(clip)).collect()
}

impl<E: Element> Element for Scissor<E> {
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
        let local = self.local(self.inner.geometry(scale).loc);
        within(self.inner.damage_since(scale, commit), local).into_iter().collect()
    }
    /// Only what is inside the clip hides what is under it.
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        let local = self.local(self.inner.geometry(scale).loc);
        within(self.inner.opaque_regions(scale), local).into_iter().collect()
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Scissor<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let local = self.local(dst.loc);
        let damage = within(damage.iter().copied(), local);
        if damage.is_empty() {
            return Ok(());
        }
        self.inner.draw(frame, src, dst, &damage, &within(opaque_regions.iter().copied(), local))
    }

    /// Scanout would show all of it.
    fn underlying_storage(&self, _: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_outside_the_clip_is_dropped_and_what_crosses_it_is_cut() {
        let clip = Rectangle::new((0, 10).into(), (100, 50).into());
        let rects = [
            Rectangle::new((0, 0).into(), (100, 20).into()),
            Rectangle::new((10, 70).into(), (5, 5).into()),
            Rectangle::new((20, 20).into(), (10, 10).into()),
        ];
        assert_eq!(within(rects, clip), [Rectangle::new((0, 10).into(), (100, 10).into()), rects[2]]);
    }
}
