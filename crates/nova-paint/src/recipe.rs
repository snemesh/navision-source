// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The kit's recipes NovaOS's apps share: CSS box-shadows as prims, the
//! raised chip, the glass panel and dense glass, from the palette's tokens.

use crate::{PlateStyle, Prim, ShadowStyle};
use nova_anim::RectF;
use nova_theme::{Color, Palette};

/// A CSS box-shadow outside a shape: its y offset, blur, spread, colour.
pub type Drop = (f32, f32, f32, Color);

/// `drops` cast by the shape `frame` (corner `radius`), listed as CSS
/// lists them (first on top), as prims back to front ([`Prim::shadow_id`]).
pub fn shadows(id: &str, frame: RectF, radius: f32, drops: &[Drop]) -> Vec<Prim> {
    drops
        .iter()
        .enumerate()
        .rev()
        .map(|(i, &(offset_y, blur, spread, color))| Prim::Shadow { id: Prim::shadow_id(id, i), frame, style: ShadowStyle { radius, offset_y, blur, spread, color } })
        .collect()
}

/// A plate over its shadows.
pub fn raised(id: &str, rect: RectF, style: PlateStyle, drops: &[Drop]) -> Vec<Prim> {
    let mut out = shadows(id, rect, style.radius, drops);
    out.push(Prim::Plate { id: id.to_owned(), rect, style });
    out
}

/// `0 1px 0 edge, 0 6px 14px -8px shadow`: chips and selected rows.
pub fn chip_drops(p: &Palette) -> [Drop; 2] {
    [(1.0, 0.0, 0.0, p.edge), (6.0, 14.0, -8.0, p.shadow)]
}

/// The glass of panels and pills (`.glass`): a hairline, a soft shadow and a deep one.
pub fn glass_drops(p: &Palette) -> [Drop; 3] {
    [(0.0, 0.0, 0.5, p.hair), (2.0, 6.0, 0.0, p.shadow_soft), (18.0, 44.0, -10.0, p.shadow)]
}

/// A raised chip (`--tile-strong`) rounded by `radius`.
pub fn strong(p: &Palette, radius: f32) -> PlateStyle {
    PlateStyle { radius, top: p.tile_strong_top, bottom: p.tile_strong_bottom, rim: p.rim, edge_in: p.edge_in, ring: p.hair_soft, ..PlateStyle::FLAT }
}

/// Dense glass over an app's body (sheets, menus, a message): no blur of
/// what lies under it, so nearly opaque, `alpha` at its top and bottom;
/// its plate and its shadows, a deep one and a near one.
pub fn dense_glass(p: &Palette, dark: bool, radius: f32, alpha: (f32, f32)) -> (PlateStyle, [Drop; 2]) {
    let rgb = |r: f32, g: f32, b: f32, a: f32| Color::rgba(r / 255.0, g / 255.0, b / 255.0, a);
    let base = if dark { rgb(26.0, 28.0, 48.0, 1.0) } else { Color::WHITE };
    let shade = if dark { rgb(0.0, 0.0, 0.0, 0.5) } else { rgb(25.0, 25.0, 70.0, 0.18) };
    let near = if dark { rgb(0.0, 0.0, 0.0, 0.3) } else { rgb(25.0, 25.0, 70.0, 0.08) };
    let rim = if dark { Color::WHITE.with_alpha(0.30) } else { p.rim };
    let edge = if dark { rgb(0.0, 0.0, 0.0, 0.45) } else { p.edge };
    let style = PlateStyle { rim, edge_in: p.rim_low, outline: edge, ..PlateStyle::fill(radius, base.with_alpha(alpha.0), base.with_alpha(alpha.1)) };
    (style, [(24.0, 60.0, 0.0, shade), (2.0, 8.0, 0.0, near)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_go_under_the_plate_the_first_on_top() {
        let r = RectF::new(0.0, 0.0, 40.0, 20.0);
        let drops = [(1.0, 0.0, 0.0, Color::WHITE), (6.0, 14.0, -8.0, Color::rgba(0.0, 0.0, 0.0, 1.0))];
        let out = raised("b", r, PlateStyle::FLAT, &drops);
        let ids: Vec<&str> = out
            .iter()
            .map(|p| match p {
                Prim::Shadow { id, .. } | Prim::Plate { id, .. } => id.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(ids, ["b-sh1", "b-sh0", "b"]);
        let Prim::Shadow { style, .. } = &out[1] else { panic!() };
        assert_eq!((style.offset_y, style.color), (1.0, Color::WHITE));
    }
}
