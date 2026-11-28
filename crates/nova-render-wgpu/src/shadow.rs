// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A [`ShadowStyle`] cast by a shape as one instance of `shadow.wgsl`.
//!
//! nova-render bakes a shape's shadows into a small texture of its corners
//! and stretches its middle row and column over the straight edges, where a
//! box shadow does not change. Here each shadow is evaluated where it lands,
//! measured from the same whole-pixel origin the baked texture would have,
//! so the corners get the same values; the cut-out middle costs a discard.
//! A GPU of a Mac redraws a window's shadow well within a frame, and only
//! where the frame's damage is.

use crate::geom::Px;
use bytemuck::{Pod, Zeroable};
use nova_anim::RectF;
use nova_paint::ShadowStyle;

/// One shadow as `shadow.wgsl` reads it (see the struct there).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(crate) struct ShadowData {
    pub dst: [f32; 4],
    pub origin: [f32; 4],
    pub bx: [f32; 4],
    pub cut: [f32; 4],
    pub color: [f32; 4],
    pub p0: [f32; 4],
}

/// The shadow `d` of the shape `frame` with corners `radius` (logical) at
/// `scale`, at `alpha`; and where it lands. `group` are all the shadows the
/// shape casts: the room around it is the widest of theirs, as in the bake.
pub(crate) fn shadow(frame: RectF, radius: f32, d: &ShadowStyle, group: &[ShadowStyle], scale: f64, alpha: f32) -> (ShadowData, Px) {
    let s = scale as f32;
    let (fw, fh) = (frame.w.round().max(1.0), frame.h.round().max(1.0));
    let (margin, (bw, bh)) = room(fw, fh, radius, group);
    // Whole physical pixels, as the slices of the baked texture start.
    let at = |v: f32| (f64::from(v) * scale).round() as i32;
    let origin = (at(frame.x - margin), at(frame.y - margin));
    let size = (((fw + 2.0 * margin) * s).ceil() as i32, ((fh + 2.0 * margin) * s).ceil() as i32);
    let dst = Px::new(origin.0, origin.1, size.0.max(1), size.1.max(1));
    let sp = d.spread.max(-(bw / 2.0 - 0.5)).max(-(bh / 2.0 - 0.5));
    let data = ShadowData {
        dst: dst.f32x4(),
        origin: [origin.0 as f32, origin.1 as f32, 0.0, 0.0],
        bx: [(margin - sp) * s, (margin - sp + d.offset_y) * s, (fw + 2.0 * sp) * s, (fh + 2.0 * sp) * s],
        cut: [margin * s, margin * s, fw * s, fh * s],
        color: d.color.premultiplied(),
        p0: [(radius + sp).max(0.0) * s, radius * s, d.blur / 2.0 * s, alpha],
    };
    (data, dst)
}

/// The room around a shape its shadows need (logical px, whole), and the
/// size the bake would hold of it (the corners and one middle row and
/// column when the shape is long enough to slice).
fn room(fw: f32, fh: f32, radius: f32, group: &[ShadowStyle]) -> (f32, (f32, f32)) {
    let (mut margin, mut need_w, mut need_h) = (0.0f32, 2.0 * radius + 2.0, 2.0 * radius + 2.0);
    for d in group {
        let sigma = d.blur / 2.0;
        let sp = d.spread.max(-(fw / 2.0 - 0.5)).max(-(fh / 2.0 - 0.5));
        let rc = (radius + sp).max(0.0);
        margin = margin.max(3.0 * sigma + d.offset_y.abs() + sp.max(0.0));
        need_w = need_w.max(2.0 * (rc + 3.0 * sigma - sp) + 2.0);
        need_h = need_h.max(2.0 * (rc + 3.0 * sigma - sp + d.offset_y.abs()) + 2.0);
    }
    let even = |v: f32| (v.ceil() / 2.0).ceil() * 2.0;
    let bw = if fw > even(need_w) + 2.0 { even(need_w) } else { fw };
    let bh = if fh > even(need_h) + 2.0 { even(need_h) } else { fh };
    (margin.ceil() + 1.0, (bw, bh))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    fn drop(offset_y: f32, blur: f32) -> ShadowStyle {
        ShadowStyle { radius: 12.0, offset_y, blur, spread: 0.0, color: Color::rgba(0.0, 0.0, 0.0, 1.0) }
    }

    #[test]
    fn the_room_holds_three_deviations_and_the_offset() {
        let group = [drop(8.0, 24.0), drop(1.0, 3.0)];
        let (margin, _) = room(400.0, 300.0, 12.0, &group);
        assert_eq!(margin, (3.0f32 * 12.0 + 8.0).ceil() + 1.0);
    }

    #[test]
    fn a_shadow_lands_around_its_shape_on_whole_pixels() {
        let d = drop(8.0, 24.0);
        let (data, px) = shadow(RectF::new(100.3, 50.0, 400.0, 300.0), 12.0, &d, &[d], 1.5, 1.0);
        let margin = 45.0f32;
        assert_eq!((px.x, px.y), (((100.3 - margin) * 1.5f32).round() as i32, ((50.0 - margin) * 1.5f32).round() as i32));
        assert_eq!(px.w, ((400.0 + 2.0 * margin) * 1.5f32).ceil() as i32);
        assert_eq!(data.cut, [margin * 1.5, margin * 1.5, 600.0, 450.0], "the shape, measured from the origin");
        assert_eq!(data.p0[2], 18.0, "sigma is half the blur, physical");
    }
}
