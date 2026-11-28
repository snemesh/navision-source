// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A [`PlateStyle`] at a rect as one instance of `plate.wgsl`: the uniforms
//! nova-render's `Painter::plate` sets, packed for a storage buffer.

use crate::geom::{middle, to_area, Area, Px};
use bytemuck::{Pod, Zeroable};
use nova_anim::RectF;
use nova_paint::PlateStyle;

/// One plate as `plate.wgsl` reads it (see the struct there).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub(crate) struct PlateData {
    pub dst: [f32; 4],
    pub span: [f32; 4],
    pub bx: [f32; 4],
    pub hole: [f32; 4],
    pub colors: [[f32; 4]; 13],
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub p2: [f32; 4],
}

/// The plate `style` at `rect` (logical) at `scale`, the whole of it at
/// `alpha`, and where it lands on the canvas. `hollow`: its middle is the
/// veil of the glass under it, left out.
pub(crate) fn plate(rect: RectF, style: &PlateStyle, scale: f64, alpha: f32, hollow: bool) -> (PlateData, Px) {
    let (area, shape) = plate_area(to_area(rect), style);
    let dst = area.to_px(scale);
    let s = scale as f32;
    let colors = [
        style.top,
        style.bottom,
        style.rim,
        style.edge_in,
        style.ring,
        style.sheen,
        style.shade,
        style.lit,
        style.bloom,
        style.glow,
        style.spot,
        style.spot_mid,
        style.outline,
    ]
    .map(|c| c.premultiplied());
    let hole = middle(rect, style.hollow, scale)
        .filter(|_| hollow && alpha >= 1.0)
        .map_or([0.0; 4], |h| [h.x as f32, h.y as f32, h.right() as f32, h.bottom() as f32]);
    let data = PlateData {
        dst: dst.f32x4(),
        span: [area.w as f32 * s, area.h as f32 * s, 0.0, 0.0],
        bx: [shape.x * s, shape.y * s, shape.w * s, shape.h * s],
        hole,
        colors,
        p0: [style.radius * style.grow * s, if style.across { 1.0 } else { 0.0 }, style.rim_w, style.edge_w],
        p1: [style.ring_w, style.glow_w * style.grow, style.spot_at.0, style.spot_at.1],
        p2: [s, alpha, 0.0, 0.0],
    };
    (data, dst)
}

/// Where a plate laid out at `base` (whole pixels) is drawn: the element,
/// and the shape inside it relative to its top left, in logical px. The
/// shape grows about the centre of `base` by [`PlateStyle::grow`], to any
/// fraction of a pixel; the element takes it in whole pixels, with room
/// for the outline. Without either, both are `base`.
fn plate_area(base: Area, style: &PlateStyle) -> (Area, RectF) {
    let (w, h) = (base.w as f32, base.h as f32);
    let reach = if style.outline.a > 0.0 { 1.0 } else { 0.0 };
    if style.grow == 1.0 && reach == 0.0 {
        return (base, RectF::new(0.0, 0.0, w, h));
    }
    let (gw, gh) = (w * style.grow, h * style.grow);
    let (x, y) = (base.x as f32 + (w - gw) / 2.0, base.y as f32 + (h - gh) / 2.0);
    let (x0, y0) = ((x - reach).floor() as i32, (y - reach).floor() as i32);
    let (x1, y1) = ((x + gw + reach).ceil() as i32, (y + gh + reach).ceil() as i32);
    let area = Area { x: x0, y: y0, w: (x1 - x0).max(1), h: (y1 - y0).max(1) };
    (area, RectF::new(x - x0 as f32, y - y0 as f32, gw, gh))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    #[test]
    fn a_plate_grows_smoothly_inside_whole_pixels() {
        let base = Area { x: 10, y: 20, w: 40, h: 28 };
        assert_eq!(plate_area(base, &PlateStyle::FLAT), (base, RectF::new(0.0, 0.0, 40.0, 28.0)));
        let ringed = PlateStyle { outline: Color::WHITE, ..PlateStyle::FLAT };
        assert_eq!(plate_area(base, &ringed), (Area { x: 9, y: 19, w: 42, h: 30 }, RectF::new(1.0, 1.0, 40.0, 28.0)));
        let (area, shape) = plate_area(base, &PlateStyle { grow: 1.035, ..ringed });
        assert_eq!(area, Area { x: 8, y: 18, w: 44, h: 32 });
        let centre = (area.x as f32 + shape.x + shape.w / 2.0, area.y as f32 + shape.y + shape.h / 2.0);
        assert!((centre.0 - 30.0).abs() < 1e-4 && (centre.1 - 34.0).abs() < 1e-4, "{centre:?}");
    }

    #[test]
    fn a_hollow_plate_leaves_its_middle_only_when_whole() {
        let style = PlateStyle { hollow: 8.0, ..PlateStyle::fill(10.0, Color::WHITE, Color::WHITE) };
        let rect = RectF::new(0.0, 0.0, 100.0, 60.0);
        assert_eq!(plate(rect, &style, 1.0, 1.0, true).0.hole, [8.0, 8.0, 92.0, 52.0]);
        assert_eq!(plate(rect, &style, 1.0, 0.5, true).0.hole, [0.0; 4], "faded: the glass under it has no veil");
        assert_eq!(plate(rect, &style, 1.0, 1.0, false).0.hole, [0.0; 4], "no glass under it: drawn whole");
    }

    #[test]
    fn at_scale_two_everything_doubles() {
        let style = PlateStyle::fill(6.0, Color::WHITE, Color::rgba(0.0, 0.0, 0.0, 1.0));
        let (d, px) = plate(RectF::new(5.0, 7.0, 30.0, 20.0), &style, 2.0, 1.0, false);
        assert_eq!(px, Px::new(10, 14, 60, 40));
        assert_eq!((d.span[0], d.span[1], d.p0[0], d.p2[0]), (60.0, 40.0, 12.0, 2.0));
    }
}
