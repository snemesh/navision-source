// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An element whose damage stops at what is opaque over it.
//!
//! Smithay's damage tracker takes an element's damage whole: where windows
//! and panels cover it, the change cannot be seen, yet everything over it
//! in that area is redrawn (the opaque regions only spare drawing what is
//! under them). For the wallpaper that meant the whole screen on every
//! drift step — every window and pane of glass — where only the wallpaper
//! between them changed on screen. Damage under what covers it now is
//! never seen: a buffer drawn before something moved away is brought up to
//! date by the damage of that move.

use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Transform},
};

/// `inner`, its damage without what `hidden` (relative to it) covers.
#[derive(Debug)]
pub struct Occluded<E> {
    inner: E,
    hidden: Vec<Rectangle<i32, Physical>>,
}

impl<E: Element> Occluded<E> {
    /// `inner` under `over`: opaque regions on the output, physical px.
    pub fn new(inner: E, over: &[Rectangle<i32, Physical>], scale: Scale<f64>) -> Self {
        let at = inner.geometry(scale);
        let hidden = over.iter().filter_map(|r| r.intersection(at)).map(|r| Rectangle::new(r.loc - at.loc, r.size)).collect();
        Self { inner, hidden }
    }

    /// The element itself again.
    pub fn into_inner(self) -> E {
        self.inner
    }

    /// The element itself.
    pub fn inner(&self) -> &E {
        &self.inner
    }
}

impl<E: Element> Element for Occluded<E> {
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
        let damage = self.inner.damage_since(scale, commit);
        if self.hidden.is_empty() || damage.is_empty() {
            return damage;
        }
        Rectangle::subtract_rects_many(damage.iter().copied(), self.hidden.iter().copied()).into_iter().collect()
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

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Occluded<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        self.inner.draw(frame, src, dst, damage, opaque_regions)
    }

    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        self.inner.underlying_storage(renderer)
    }
}

/// The opaque regions of `elements` (any order) on the output, physical px.
pub fn opaque_over<E: Element>(elements: &[E], scale: Scale<f64>) -> Vec<Rectangle<i32, Physical>> {
    elements
        .iter()
        .flat_map(|e| {
            let loc = e.geometry(scale).loc;
            e.opaque_regions(scale).into_iter().map(move |mut r| {
                r.loc += loc;
                r
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn damage_under_what_covers_it_is_left_out() {
        let s = Scale::from(1.0);
        let mut commit = CommitCounter::default();
        let first = commit;
        commit.increment();
        // A wallpaper 1000 × 500 that changed all over, under a window at
        // (100, 100) 400 × 300 that covers it.
        let wall = SolidColorRenderElement::new(Id::new(), rect(0, 0, 1000, 500), commit, [0.1, 0.2, 0.3, 1.0], Kind::Unspecified);
        let window = SolidColorRenderElement::new(Id::new(), rect(100, 100, 400, 300), CommitCounter::default(), [1.0; 4], Kind::Unspecified);
        let over = opaque_over(&[window], s);
        assert_eq!(over, vec![rect(100, 100, 400, 300)]);
        let wall = Occluded::new(wall, &over, s);
        let damage: Vec<_> = wall.damage_since(s, Some(first)).iter().copied().collect();
        let area: i32 = damage.iter().map(|d| d.size.w * d.size.h).sum();
        assert_eq!(area, 1000 * 500 - 400 * 300, "{damage:?}");
        assert!(damage.iter().all(|d| !d.overlaps(rect(100, 100, 400, 300))));
        assert!(wall.damage_since(s, Some(commit)).is_empty(), "nothing since");
    }
}
