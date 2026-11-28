// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A flat layer: the elements at the bottom of a frame that lie still,
//! drawn into a texture of the output's size by a damage tracker of its
//! own, and drawn by the frame as one opaque element. While something
//! moves over them (a window growing in, the control centre, a list that
//! scrolls), each frame draws that texture once where it changed instead
//! of every layer under it — Core Animation's layer cache, for the part of
//! the scene that does not animate. The texture is drawn again only where
//! what it holds changed, and the frame's damage tracker learns exactly
//! that ([`Damaged`]): its id stays as long as the output keeps its size
//! and scale ([`Flat::fits`]).

use crate::{backdrop::Damaged, Sharp, TextureElement};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::{Error, OutputDamageTracker},
            element::{texture::TextureRenderElement, Id, Kind, RenderElement, RenderElementStates},
            gles::{GlesError, GlesRenderer, GlesTexture},
            utils::DamageBag,
            Bind, Color32F, Offscreen, Renderer,
        },
    },
    utils::{Logical, Physical, Rectangle, Size, Transform},
};

/// How many draws of the flat layer the damage tracker of the frame may
/// ask about: as a backdrop keeps them (`DAMAGE_KEPT`), for buffers reused
/// after 2–4 frames.
const DAMAGE_KEPT: usize = 4;

/// The flat layer drawn: one opaque element over all of the output.
pub type FlatElement = Sharp<Damaged>;

/// The texture of one output's flat layer and what drew it.
pub struct Flat {
    texture: GlesTexture,
    tracker: OutputDamageTracker,
    size: Size<i32, Physical>,
    /// The scale its tracker places the elements at: the tracker is made
    /// with it and keeps it.
    scale: f64,
    id: Id,
    damage: DamageBag<i32, Physical>,
    /// The texture holds a frame of the tracker: the next one draws only
    /// what changed since.
    drawn: bool,
}

impl Flat {
    /// A flat layer for an output of `size` physical px at `scale`.
    pub fn new(renderer: &mut GlesRenderer, size: Size<i32, Physical>, scale: f64) -> Result<Self, GlesError> {
        let buffer = Size::from((size.w.max(1), size.h.max(1)));
        let texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer)?;
        Ok(Self { texture, tracker: OutputDamageTracker::new(size, scale, Transform::Normal), size, scale, id: Id::new(), damage: DamageBag::new(DAMAGE_KEPT), drawn: false })
    }

    /// Whether it draws for an output of `size` physical px at `scale`.
    /// A monitor's scale changes with its size kept (200 → 175 % of a 4K
    /// panel): a layer kept by its size alone drew what lay still where
    /// the old scale put it, under what moved drawn at the new one, and
    /// the screen flickered as elements went in and out of it (#1651).
    pub fn fits(&self, size: Size<i32, Physical>, scale: f64) -> bool {
        self.size == size && self.scale == scale
    }

    /// `elements` (first = topmost) drawn into the layer over `clear` where
    /// they changed since the last draw: the element that shows it, and
    /// how the elements were drawn (for their clients' frame callbacks and
    /// presentation feedback).
    pub fn draw<E: RenderElement<GlesRenderer>>(&mut self, renderer: &mut GlesRenderer, elements: &[E], clear: [f32; 4]) -> Result<(FlatElement, RenderElementStates), Error<GlesError>> {
        let age = usize::from(self.drawn);
        let (damage, states) = {
            // Binding a GLES texture checks its fences and creates an FBO.
            // A frame where only the windows above the layer changed reads it as is.
            let rendered = self.tracker.render_output_with_bind(renderer, age, elements, Color32F::from(clear), |r| r.bind(&mut self.texture))?;
            (rendered.damage.cloned(), rendered.states)
        };
        self.drawn = true;
        if let Some(damage) = damage.filter(|d| !d.is_empty()) {
            self.damage.add(damage);
        }
        let logical: Size<i32, Logical> = self.size.to_f64().to_logical(self.scale).to_i32_round();
        let src = Rectangle::<f64, Logical>::from_size((self.size.w as f64, self.size.h as f64).into());
        let elem: TextureElement = TextureRenderElement::from_static_texture(
            self.id.clone(),
            renderer.context_id(),
            (0.0, 0.0),
            self.texture.clone(),
            1,
            Transform::Normal,
            None,
            Some(src),
            Some(logical),
            None,
            Kind::Unspecified,
        );
        let whole = Rectangle::from_size(self.size);
        Ok((Sharp::backdrop(Damaged::new(elem, self.damage.snapshot(), self.size), whole), states))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::backend::renderer::{
        element::{solid::{SolidColorBuffer, SolidColorRenderElement}, Element},
        test::{DummyError, DummyFramebuffer, DummyRenderer},
    };

    #[test]
    fn an_unchanged_layer_needs_no_framebuffer_and_a_failed_bind_is_retried_in_full() {
        let mut tracker = OutputDamageTracker::new((80, 60), 1.0, Transform::Normal);
        let mut renderer = DummyRenderer;
        let mut binds = 0;
        let mut draw = |elements: &[SolidColorRenderElement], age, fail| {
            let result = tracker.render_output_with_bind(&mut renderer, age, elements, [0.0; 4], |_| {
                binds += 1;
                if fail { Err(DummyError::SyncInterrupted) } else { Ok(DummyFramebuffer) }
            })?;
            assert!(result.sync.is_reached());
            Ok::<_, Error<DummyError>>((result.damage.cloned(), result.states, binds))
        };
        let mut front = SolidColorBuffer::new((20, 20), [1.0; 4]);
        let back = SolidColorBuffer::new((20, 20), [0.0, 0.0, 0.0, 1.0]);
        let at = |b: &SolidColorBuffer, x| SolidColorRenderElement::from_buffer(b, (x, 0), 1.0, 1.0, Kind::Unspecified);
        let scene = [at(&front, 0), at(&back, 0)];
        let whole = vec![Rectangle::from_size((80, 60).into())];
        assert_eq!(draw(&scene, 0, false).unwrap().0, Some(whole.clone()));
        // The target could not be bound, but nothing needs to touch it.
        let (damage, states, binds) = draw(&scene, 1, true).unwrap();
        assert!(damage.is_none());
        assert_eq!(binds, 1);
        assert!(states.element_was_presented(scene[0].id().clone()));
        assert!(!states.element_was_presented(scene[1].id().clone()));

        front.set_color([1.0, 0.0, 0.0, 1.0]);
        let changed = [at(&front, 0), at(&back, 0)];
        assert!(draw(&changed, 1, true).is_err());
        assert_eq!(draw(&changed, 1, false).unwrap().0, Some(whole));
        let reordered = [at(&back, 0), at(&front, 0)];
        assert!(draw(&reordered, 1, false).unwrap().0.is_some());
        let moved = [at(&back, 20), at(&front, 0)];
        let (damage, states, binds) = draw(&moved, 1, false).unwrap();
        assert!(damage.is_some() && states.element_was_presented(moved[1].id().clone()));
        assert_eq!(binds, 5);
        assert_eq!(draw(&moved, 1, true).unwrap().2, 5);
    }
}
