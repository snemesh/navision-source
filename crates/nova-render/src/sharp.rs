// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Elements drawn at a destination given in whole physical pixels, so a
//! texture rasterized for the output lands on it 1:1 at any scale.
//!
//! Smithay sizes a texture element in whole logical px and rounds them to
//! physical ones: at scale 1.5 a 100 px string becomes 67 logical, then
//! 101 px on screen — stretched, blurred. [`Sharp`] takes the destination
//! as it is meant to be. A string's white glyphs get their colour as it
//! is drawn ([`Sharp::inked`]).

use nova_anim::RectF;
use smithay::{
    backend::renderer::{
        element::{Element, Id, Kind, RenderElement, UnderlyingStorage},
        gles::{GlesError, GlesFrame, GlesRenderer, GlesTexProgram, Uniform},
        utils::{CommitCounter, DamageSet, OpaqueRegions},
    },
    utils::{Buffer, Physical, Point, Rectangle, Scale, Transform},
};

/// `pos` (logical) on the output, at the whole physical pixel nearest to it.
pub fn snap_point(pos: (f32, f32), scale: f64) -> Point<i32, Physical> {
    ((pos.0 as f64 * scale).round() as i32, (pos.1 as f64 * scale).round() as i32).into()
}

/// A texture of `px` pixels drawn 1:1 with its top left at `pos` (logical).
pub fn texel_rect(pos: (f32, f32), px: (i32, i32), scale: f64) -> Rectangle<i32, Physical> {
    Rectangle::new(snap_point(pos, scale), (px.0.max(1), px.1.max(1)).into())
}

/// `rect` (logical) in whole physical pixels: its corner snapped, its size
/// the nearest whole pixels on its own — what a picture rasterized for
/// `rect` at `scale` measures, so it is drawn 1:1.
pub fn snap_rect(rect: RectF, scale: f64) -> Rectangle<i32, Physical> {
    // In f32, like the rasterizers size their pictures.
    let px = |v: f32| (v * scale as f32).round().max(1.0) as i32;
    Rectangle::new(snap_point((rect.x, rect.y), scale), (px(rect.w), px(rect.h)).into())
}

/// The wrapped element drawn at `geometry` (physical px) instead of where
/// its own logical size would put it.
#[derive(Debug)]
pub struct Sharp<E> {
    inner: E,
    geometry: Rectangle<i32, Physical>,
    /// It covers all of `geometry`: what is under it need not be drawn.
    opaque: bool,
    /// Its inner element tells its damage in this one's own pixels.
    exact: bool,
    ink: Option<Ink>,
    /// A look of a shape that may dissolve into another (a shadow slice):
    /// glass over it holds while only looks change ([`crate::Underlay`]).
    look: bool,
}

/// A texture shader that colours the texture's coverage, and the colour
/// (premultiplied). The colour is part of the element's id, not of its
/// commit: one of another colour is another element.
#[derive(Debug)]
struct Ink {
    program: GlesTexProgram,
    color: [f32; 4],
}

impl<E> Sharp<E> {
    pub fn new(inner: E, geometry: Rectangle<i32, Physical>) -> Self {
        Self { inner, geometry, opaque: false, exact: false, ink: None, look: false }
    }

    /// A slice of a shadow: a look of its shape ([`crate::Underlay::is_look`]).
    pub(crate) fn shadow(inner: E, geometry: Rectangle<i32, Physical>) -> Self {
        Self { look: true, ..Self::new(inner, geometry) }
    }

    /// Whether it is a look of a shape (a shadow slice), not what the shape is.
    pub fn is_look(&self) -> bool {
        self.look
    }

    /// Drawn through `program`, which colours it `color` (premultiplied).
    pub(crate) fn inked(inner: E, geometry: Rectangle<i32, Physical>, program: GlesTexProgram, color: [f32; 4]) -> Self {
        Self { inner, geometry, opaque: false, exact: false, ink: Some(Ink { program, color }), look: false }
    }

    /// A backdrop on its opaque ground: it covers all of `geometry`, and
    /// its inner element tells what changed in it in its pixels
    /// ([`crate::backdrop`]: a part of the glass made again).
    pub fn backdrop(inner: E, geometry: Rectangle<i32, Physical>) -> Self {
        Self { inner, geometry, opaque: true, exact: true, ink: None, look: false }
    }
}

impl<E: Element> Element for Sharp<E> {
    fn id(&self) -> &Id {
        self.inner.id()
    }
    fn current_commit(&self) -> CommitCounter {
        self.inner.current_commit()
    }
    fn location(&self, _scale: Scale<f64>) -> Point<i32, Physical> {
        self.geometry.loc
    }
    fn src(&self) -> Rectangle<f64, Buffer> {
        self.inner.src()
    }
    fn transform(&self) -> Transform {
        self.inner.transform()
    }
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.geometry
    }
    /// The inner element's damage is relative to its own size; any of it
    /// redraws the whole (these are small, static textures), but for a
    /// backdrop's, which is in this one's pixels already.
    fn damage_since(&self, scale: Scale<f64>, commit: Option<CommitCounter>) -> DamageSet<i32, Physical> {
        let damage = self.inner.damage_since(scale, commit);
        let all = Rectangle::from_size(self.geometry.size);
        if self.exact {
            return damage.iter().filter_map(|d| d.intersection(all)).collect();
        }
        if damage.is_empty() {
            return DamageSet::default();
        }
        DamageSet::from_slice(&[all])
    }
    /// Text, icons and shadow slices are see-through; a backdrop is not.
    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.opaque && self.inner.alpha() >= 1.0 {
            return OpaqueRegions::from_slice(&[Rectangle::from_size(self.geometry.size)]);
        }
        OpaqueRegions::default()
    }
    fn alpha(&self) -> f32 {
        self.inner.alpha()
    }
    fn kind(&self) -> Kind {
        self.inner.kind()
    }
}

impl<E: RenderElement<GlesRenderer>> RenderElement<GlesRenderer> for Sharp<E> {
    fn draw(
        &self,
        frame: &mut GlesFrame<'_, '_>,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        let Some(ink) = &self.ink else {
            return self.inner.draw(frame, src, dst, damage, opaque_regions);
        };
        let [r, g, b, a] = ink.color;
        frame.override_default_tex_program(ink.program.clone(), vec![Uniform::new("ink", (r, g, b, a))]);
        let result = self.inner.draw(frame, src, dst, damage, opaque_regions);
        frame.clear_tex_program_override();
        result
    }

    /// Scanout would bypass the ink shader.
    fn underlying_storage(&self, renderer: &mut GlesRenderer) -> Option<UnderlyingStorage<'_>> {
        if self.ink.is_some() {
            return None;
        }
        self.inner.underlying_storage(renderer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRACTIONAL: [f64; 3] = [1.25, 1.5, 1.75];

    #[test]
    fn a_texture_maps_to_exactly_its_pixels_on_a_whole_pixel() {
        for scale in FRACTIONAL {
            for n in [1, 7, 67, 100, 101, 333] {
                for pos in [(0.0, 0.0), (10.3, 4.7), (33.5, 17.25), (101.0, 0.6)] {
                    let r = texel_rect(pos, (n, n + 3), scale);
                    assert_eq!((r.size.w, r.size.h), (n, n + 3), "scale {scale}, {n} px at {pos:?}");
                    let want = snap_point(pos, scale);
                    assert_eq!(r.loc, want);
                    assert!((r.loc.x as f64 - pos.0 as f64 * scale).abs() <= 0.5 && (r.loc.y as f64 - pos.1 as f64 * scale).abs() <= 0.5);
                }
            }
        }
    }

    #[test]
    fn a_picture_rasterized_for_a_rect_is_drawn_one_to_one() {
        for scale in FRACTIONAL {
            for w in [16.0f32, 22.4, 26.67, 40.0, 57.0] {
                // What the icon rasterizer and an app making a picture for `rect` produce.
                let px = (w * scale as f32).round().max(1.0) as i32;
                let r = snap_rect(RectF::new(12.3, 7.9, w, w), scale);
                assert_eq!((r.size.w, r.size.h), (px, px), "scale {scale}, w {w}");
            }
        }
    }

    #[test]
    fn whole_scales_place_as_before() {
        for scale in [1.0, 2.0] {
            let r = snap_rect(RectF::new(10.0, 20.0, 33.0, 15.0), scale);
            assert_eq!(r, Rectangle::new(((10.0 * scale) as i32, (20.0 * scale) as i32).into(), ((33.0 * scale) as i32, (15.0 * scale) as i32).into()));
        }
    }
}
