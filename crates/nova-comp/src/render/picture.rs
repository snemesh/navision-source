// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A window drawn once into a texture of its own, alone with its frame and
//! shadow ([`fn@super::framed`]), or a whole output's scene, and that texture
//! drawn anywhere at any size: the window flying to the dock, the window
//! fading out as it closes, the screen in the theme it is leaving.

use super::{framed_elements, scene_elements, Chrome, Framed, NovaElement};
use crate::state::NovaState;
use nova_core::{OutputId, Rect};
use nova_render::{full_src, TextureElement};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            damage::OutputDamageTracker,
            element::{Id, Kind},
            gles::{GlesRenderer, GlesTexture},
            utils::DamageSnapshot,
            Bind, Offscreen, Renderer,
        },
    },
    utils::{Buffer as BufferCoords, Logical, Physical, Point, Size, Transform},
};

/// A window's picture at the scale it was drawn at.
pub struct Picture {
    id: Id,
    texture: GlesTexture,
    px: (i32, i32),
    pub scale: f64,
}

impl Picture {
    /// The picture at `rect` (logical, of the output drawn), `alpha`
    /// opaque, on an output of `scale`.
    pub fn element(&self, renderer: &GlesRenderer, rect: Rect, alpha: f32, scale: f64) -> NovaElement {
        self.texture(renderer, rect, alpha, scale).into()
    }

    /// The picture's own element, for a shader to wrap ([`Self::element`]).
    pub fn texture(&self, renderer: &GlesRenderer, rect: Rect, alpha: f32, scale: f64) -> TextureElement {
        let at = Point::<f64, Logical>::from((rect.x as f64, rect.y as f64)).to_physical(scale);
        let size: Size<i32, Logical> = (rect.w.round().max(1.0) as i32, rect.h.round().max(1.0) as i32).into();
        let alpha = (alpha < 1.0).then_some(alpha.max(0.0));
        TextureElement::from_static_texture(
            self.id.clone(),
            renderer.context_id(),
            at,
            self.texture.clone(),
            1,
            Transform::Normal,
            alpha,
            Some(full_src(self.px)),
            Some(size),
            None,
            Kind::Unspecified,
        )
    }

    /// The picture's own element, opaque, for a shader that changes what of
    /// it shows: `damage` tells the tracker what each change drew anew.
    pub fn texture_with(&self, renderer: &GlesRenderer, rect: Rect, scale: f64, damage: DamageSnapshot<i32, BufferCoords>) -> TextureElement {
        let at = Point::<f64, Logical>::from((rect.x as f64, rect.y as f64)).to_physical(scale);
        let size: Size<i32, Logical> = (rect.w.round().max(1.0) as i32, rect.h.round().max(1.0) as i32).into();
        TextureElement::from_texture_with_damage(
            self.id.clone(),
            renderer.context_id(),
            at,
            self.texture.clone(),
            1,
            Transform::Normal,
            None,
            Some(full_src(self.px)),
            Some(size),
            None,
            damage,
            Kind::Unspecified,
        )
    }
}

/// `f` drawn alone at `scale` into a texture of its size, on transparency.
pub fn picture(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, f: &Framed, scale: f64) -> anyhow::Result<Picture> {
    let size: Size<i32, Physical> = f.physical(scale);
    anyhow::ensure!(size.w > 0 && size.h > 0, "an empty window");
    let elements = framed_elements(renderer, chrome, state, f, scale);
    draw(renderer, &elements, size, scale, [0.0; 4])
}

/// The scene of `output` as it is now, at `scale`: the screen without the
/// pointer and the overlay, on the background colour.
pub fn screen_picture(renderer: &mut GlesRenderer, chrome: &mut Chrome, state: &NovaState, output: OutputId, scale: f64) -> anyhow::Result<Picture> {
    let screen = state.wm.screen(output);
    let size: Size<i32, Physical> = ((f64::from(screen.w) * scale).round() as i32, (f64::from(screen.h) * scale).round() as i32).into();
    anyhow::ensure!(size.w > 0 && size.h > 0, "an empty output");
    let elements = scene_elements(renderer, chrome, state, output, scale).elements;
    draw(renderer, &elements, size, scale, super::clear_color(state))
}

/// `elements` drawn into a texture of `size` on `clear`.
fn draw(renderer: &mut GlesRenderer, elements: &[NovaElement], size: Size<i32, Physical>, scale: f64, clear: [f32; 4]) -> anyhow::Result<Picture> {
    let buffer: Size<i32, BufferCoords> = (size.w, size.h).into();
    let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, buffer).map_err(|e| anyhow::anyhow!("offscreen buffer: {e:?}"))?;
    {
        let mut fb = renderer.bind(&mut texture).map_err(|e| anyhow::anyhow!("binding the offscreen buffer: {e:?}"))?;
        let mut tracker = OutputDamageTracker::new(size, scale, Transform::Normal);
        tracker.render_output(renderer, &mut fb, 0, elements, clear).map_err(|e| anyhow::anyhow!("drawing: {e:?}"))?;
    }
    Ok(Picture { id: Id::new(), texture, px: (size.w, size.h), scale })
}
