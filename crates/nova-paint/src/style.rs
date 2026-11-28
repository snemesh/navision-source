// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use nova_theme::Color;

/// Look of a glass plate.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlateStyle {
    pub radius: f32,
    /// The fill, a gradient from `top` to `bottom`, or from left to right
    /// when `across` (a slider's fill).
    pub top: Color,
    pub bottom: Color,
    pub across: bool,
    /// `inset 0 1px 0`: light along the top edge.
    pub rim: Color,
    /// `inset 0 -1px 0`: the bottom edge.
    pub edge_in: Color,
    /// `inset 0 0 0 .5px`: hairline all around.
    pub ring: Color,
    /// Width of the `ring` line in logical pixels: 0.5 for a hairline, more
    /// for an outline (the keyboard focus ring).
    pub ring_w: f32,
    /// Light band under the top edge, fading out by mid-height: thin glass
    /// catching the light where its dome bends.
    pub sheen: Color,
    /// Shade band over the bottom edge, fading out by mid-height.
    pub shade: Color,
    /// Width of the `rim` line in logical pixels (`inset 0 Npx 0`).
    pub rim_w: f32,
    /// Width of the `edge_in` line in logical pixels (`inset 0 -Npx 0`).
    pub edge_w: f32,
    /// Liquid Glass: a 1 px line inside the whole edge, as bright as the
    /// edge faces the light (top left, a counter light bottom right); this
    /// colour at the brightest point.
    pub lit: Color,
    /// The same light blurred inward, as if the glass glowed through its thickness.
    pub bloom: Color,
    /// `inset 0 0 glow_w -4%h`: soft light along the whole edge inside.
    pub glow: Color,
    /// Blur of `glow` in logical pixels.
    pub glow_w: f32,
    /// Light from within at [`Self::spot_at`] (a hovered or pressed
    /// button): this colour at its centre, [`Self::spot_mid`] at 0.45 of its
    /// reach, gone at 1.5 × the height.
    pub spot: Color,
    pub spot_mid: Color,
    /// Where the spot is, as shares of the width and height (0.5, 0.5 is the middle).
    pub spot_at: (f32, f32),
    /// Drawn grown about its centre by this much, as CSS `transform: scale()`
    /// would (a pressed button): smoothly, not in whole pixels.
    pub grow: f32,
    /// `0 0 0 .5px`: a hairline just outside the edge, which grows with it.
    pub outline: Color,
    /// Drawn only this far in from the edge of its rect, logical px (0:
    /// all of it): the rest of its fill is the [`BackdropStyle::veil`] of
    /// the glass under it, laid on as that glass is finished, so the
    /// middle of a window's frame costs one pass, not two.
    pub hollow: f32,
}

impl PlateStyle {
    /// No fill, no edges; 1 px edge lines. The base for struct literals.
    pub const FLAT: Self = Self {
        radius: 0.0,
        top: Color::TRANSPARENT,
        bottom: Color::TRANSPARENT,
        across: false,
        rim: Color::TRANSPARENT,
        edge_in: Color::TRANSPARENT,
        ring: Color::TRANSPARENT,
        sheen: Color::TRANSPARENT,
        shade: Color::TRANSPARENT,
        ring_w: 0.5,
        rim_w: 1.0,
        edge_w: 1.0,
        lit: Color::TRANSPARENT,
        bloom: Color::TRANSPARENT,
        glow: Color::TRANSPARENT,
        glow_w: 0.0,
        spot: Color::TRANSPARENT,
        spot_mid: Color::TRANSPARENT,
        spot_at: (0.5, 0.5),
        grow: 1.0,
        outline: Color::TRANSPARENT,
        hollow: 0.0,
    };

    /// A plain filled shape with no edges.
    pub fn fill(radius: f32, top: Color, bottom: Color) -> Self {
        Self { radius, top, bottom, ..Self::FLAT }
    }
}

/// One CSS outer `box-shadow` (`0 offset_y blur spread color`) of a shape
/// with the given corner radius.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShadowStyle {
    pub radius: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
}

/// How frosted glass shows what is under it ([`crate::Prim::Backdrop`]):
/// CSS `backdrop-filter: blur(blur) saturate(saturate)` on a shape with
/// corners of `radius`, over `ground` where nothing was drawn (the
/// window's own colour: the blur must cover what is under it, so it is
/// made opaque), its edge bent like a lens by `lens`.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BackdropStyle {
    pub radius: f32,
    /// Standard deviation of the blur, logical px.
    pub blur: f32,
    /// Colour strength: 1 as it is, more makes the colours under the glass richer.
    pub saturate: f32,
    pub ground: Color,
    /// Refraction at the edge, logical px: near it each point shows what
    /// lies up to this much further in, along the edge's normal, as under
    /// a convex lens (the kit's `lensURL`). 0: flat glass.
    pub lens: f32,
    /// How much of it shows, 0 to 1: glass fading in or out with what it
    /// belongs to (a window coming in, a bar going away).
    pub alpha: f32,
    /// The fill of the plate over it, laid on the glass deeper than
    /// `veil_in` logical px from its edge, where that plate is
    /// [`PlateStyle::hollow`]; transparent: none.
    pub veil: Color,
    pub veil_in: f32,
}

impl BackdropStyle {
    /// Flat frosted glass: no lens at its edge.
    pub fn frosted(radius: f32, blur: f32, saturate: f32, ground: Color) -> Self {
        Self { radius, blur, saturate, ground, lens: 0.0, alpha: 1.0, veil: Color::TRANSPARENT, veil_in: 0.0 }
    }

    /// `self` with the fill of `plate` over it laid on more than `inset`
    /// logical px in from its edge, and that plate drawn only nearer the
    /// edge ([`PlateStyle::hollow`]): the same look for one pass less. The
    /// plate is as big as the glass, filled with one colour and has no
    /// light of a button, so deep inside it is that colour and nothing else.
    pub fn veiled(self, plate: &mut PlateStyle, inset: f32) -> Self {
        plate.hollow = inset;
        Self { veil: plate.top, veil_in: inset, ..self }
    }
}
