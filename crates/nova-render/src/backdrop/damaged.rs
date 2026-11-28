// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A backdrop's texture as the damage tracker sees it: one element a pane,
//! whose commits are its makes in part ([`super::partial`]) and whose
//! damage is what each of them made anew, in the glass's own pixels. A
//! whole make is another element (a new id): all of it is new.

use super::TextureElement;
use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer},
        utils::{CommitCounter, DamageSet, DamageSnapshot, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform},
};

/// The texture of a pane and what its last makes in part drew anew.
#[derive(Debug)]
pub struct Damaged {
    inner: TextureElement,
    damage: DamageSnapshot<i32, Physical>,
    /// The glass, physical px: what a change too old to know redraws.
    size: Size<i32, Physical>,
}

impl Damaged {
    pub(crate) fn new(inner: TextureElement, damage: DamageSnapshot<i32, Physical>, size: Size<i32, Physical>) -> Self {
        Self { inner, damage, size }
    }
}

impl Element for Damaged {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.damage.current_commit()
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
    /// Relative to the glass ([`crate::Sharp::backdrop`] takes it as it is).
    fn damage_since(&self, _scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        since(&self.damage, commit, self.size)
    }
    fn opaque_regions(&self, scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        self.inner.opaque_regions(scale)
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl RenderElement<GlesRenderer> for Damaged {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        RenderElement::<GlesRenderer>::draw(&self.inner, frame, src, dst, damage, opaque_regions)
    }

    /// Glass is drawn through its finish: never scanned out.
    fn underlying_storage(&self, _renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        None
    }
}

/// What changed in a glass of `size` since `commit`: what `damage` tells,
/// or all of it when the commit is older than it remembers (or none).
fn since(damage: &DamageSnapshot<i32, Physical>, commit: Option<CommitCounter>, size: Size<i32, Physical>) -> DamageSet<i32, Physical> {
    damage.damage_since(commit).unwrap_or_else(|| DamageSet::from_slice(&[Rectangle::from_size(size)]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::utils::DamageBag;

    #[test]
    fn damage_is_what_the_makes_since_drew_or_all_of_it() {
        let size = Size::from((800, 600));
        let mut bag = DamageBag::<i32, Physical>::new(2);
        let first = bag.current_commit();
        let strip = Rectangle::new((0, 40).into(), (300, 20).into());
        bag.add([strip]);
        let rects = |d: DamageSet<i32, Physical>| d.iter().copied().collect::<Vec<_>>();
        assert_eq!(rects(since(&bag.snapshot(), Some(first), size)), vec![strip], "the strip, in the glass's pixels");
        let now = bag.current_commit();
        assert!(since(&bag.snapshot(), Some(now), size).is_empty(), "nothing since the last");
        assert_eq!(rects(since(&bag.snapshot(), None, size)), vec![Rectangle::from_size(size)], "never seen: all of it");
        bag.add([strip]);
        bag.add([strip]);
        assert_eq!(rects(since(&bag.snapshot(), Some(first), size)), vec![Rectangle::from_size(size)], "older than remembered: all of it");
    }
}
