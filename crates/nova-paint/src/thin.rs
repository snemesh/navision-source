// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Thin glass on matte glass: keycaps, the grooves toggles and segments run
//! in, and the toggle's bead. A glass plate about 2 mm thick, read as 1 mm,
//! lying on a matte tile; across its height the plate is a low dome, so one
//! thickness sets the light band under the top edge, the shade over the
//! bottom one, both edge lines and the short shadows. A groove is the same
//! dome pressed into the tile. How dense and bright it is on a light or a
//! dark ground, and how thick, is the ground's (the tokens' `glass.thinPlate`).

use crate::{accent::on_tile, Ground, PlateStyle, Prim, ShadowStyle};
use nova_anim::RectF;
use nova_theme::Color;

/// Light at the top edge and shade at the bottom edge of a glass dome whose
/// section across the height `h` is an arc rising `d`, lit from above and in
/// front (diffuse plus a Phong highlight, power 80).
fn dome(d: f32, h: f32) -> (f32, f32) {
    let r = (h * h / 4.0 + d * d) / (2.0 * d);
    let slope = (h / 2.0) / (r * r - h * h / 4.0).sqrt();
    let unit = |y: f32, z: f32| {
        let l = (y * y + z * z).sqrt();
        (y / l, z / l)
    };
    let (ly, lz) = unit(-0.55, 1.0);
    let (hy, hz) = unit(-0.55, 2.0);
    // At the top edge the surface leans up, toward the light; at the bottom, away.
    let (ny, nz) = unit(-slope, 1.0);
    let diffuse = |ny: f32| ny * ly + nz * lz - lz;
    let spec = (ny * hy + nz * hz).max(0.0).powi(80) - hz.powi(80);
    let light = (1.2 * diffuse(ny)).max(0.0) + 0.55 * spec.max(0.0);
    let shade = (-1.2 * diffuse(-ny)).max(0.0);
    (light, shade)
}

/// A thin plate and its shadows, top first as CSS lists them. Its 0.5 px
/// outline is the plate's own [`PlateStyle::outline`]: a crisp shadow of its
/// own slips a pixel off the plate at a fractional scale.
#[derive(Debug, Clone, PartialEq)]
pub struct Thin {
    pub plate: PlateStyle,
    pub shadows: Vec<ShadowStyle>,
}

impl Thin {
    fn made(plate: PlateStyle, outline: Color, drops: &[(f32, f32, f32, Color)]) -> Self {
        let plate = PlateStyle { outline, ..plate };
        let shadows = drops.iter().map(|&(offset_y, blur, spread, color)| ShadowStyle { radius: plate.radius, offset_y, blur, spread, color }).collect();
        Self { plate, shadows }
    }

    /// A plate `h` high and `d` thick (a keycap): a 0.5 px outline, a
    /// contact shadow and a soft one, all shorter than the glass is thick.
    fn plate(h: f32, d: f32, ground: &Ground) -> Self {
        let look = &ground.thin;
        let (light, shade) = dome(d, h);
        let rim_w = (0.35 * d + 0.25).clamp(0.5, 1.5);
        let white = Color::WHITE;
        let plate = PlateStyle {
            rim: white.with_alpha(look.rim),
            edge_in: white.with_alpha(look.edge),
            ring: white.with_alpha(look.ring),
            sheen: white.with_alpha((light * look.light).min(1.0)),
            shade: ground.shadow.with_alpha((shade * look.shade).min(1.0)),
            rim_w,
            edge_w: rim_w * 0.6,
            ..PlateStyle::fill(h / 2.0, white.with_alpha(look.body), white.with_alpha(look.body))
        };
        Self::made(plate, ground.edge.with_alpha(look.hair), &[(0.3 * d, 0.8 * d, 0.0, ground.shadow.with_alpha(look.contact)), (1.2 * d, 3.5 * d, -d, ground.shadow.with_alpha(look.soft))])
    }

    /// A groove `h` high pressed into the tile: the dome turned inside out,
    /// so the shade sits under the top edge and the light over the bottom
    /// one, with the tile's light lip below it. `accent` (light, deep) fills
    /// it: a toggle that is on.
    pub fn groove(h: f32, accent: Option<[Color; 2]>, ground: &Ground) -> Self {
        let (look, g) = (&ground.thin, &ground.thin.groove);
        let depth = look.groove_depth;
        let (light, shade) = dome(depth, h);
        let (top, bottom, top_line) = match accent {
            None => {
                let fill = ground.shadow.with_alpha(g.fill);
                (fill, fill, g.top)
            }
            Some([hi, lo]) => {
                let lo = if ground.dark { lo } else { on_tile(lo) };
                (lo.mix(hi, 0.35), lo, g.top * 1.4)
            }
        };
        let plate = PlateStyle {
            rim: ground.shadow.with_alpha((top_line * 0.7).min(1.0)),
            edge_in: Color::WHITE.with_alpha(g.lip),
            ring: ground.edge.with_alpha(look.hair * 0.8),
            sheen: ground.shadow.with_alpha((shade * 0.9 * look.shade).min(1.0)),
            shade: Color::WHITE.with_alpha((light * 0.7 * look.light).min(1.0)),
            rim_w: 0.7 * depth,
            edge_w: 0.5,
            ..PlateStyle::fill(h / 2.0, top, bottom)
        };
        Self::made(plate, Color::TRANSPARENT, &[(0.5, 0.0, 0.0, Color::WHITE.with_alpha(g.out))])
    }

    /// A keycap `h` high: thin glass, as thin as a hint should be.
    pub fn keycap(h: f32, ground: &Ground) -> Self {
        Self::plate(h, ground.thin.key_depth(), ground)
    }

    /// The toggle's bead, `size` across, `knob` white in the light theme
    /// (the dark one has a bead of its own: white would glare): dense glass
    /// with a little more shadow than a keycap, since it moves.
    pub fn bead(size: f32, knob: Color, ground: &Ground) -> Self {
        let look = &ground.thin;
        let d = look.bead_depth;
        let (light, shade) = dome(d, size);
        let rim_w = (0.35 * d + 0.25).clamp(0.5, 1.5);
        let fill = look.bead.unwrap_or(knob);
        let plate = PlateStyle {
            rim: Color::WHITE.with_alpha(0.95),
            edge_in: Color::WHITE.with_alpha(0.5),
            sheen: Color::WHITE.with_alpha((light * look.light).min(1.0)),
            shade: ground.shadow.with_alpha((shade * look.shade).min(1.0)),
            rim_w,
            edge_w: rim_w * 0.6,
            ..PlateStyle::fill(size / 2.0, fill, fill)
        };
        Self::made(
            plate,
            ground.edge.with_alpha(look.hair * 1.3),
            &[
                (0.3 * d, 0.8 * d, 0.0, ground.shadow.with_alpha(look.contact * 1.5)),
                (1.2 * d, 3.5 * d, -d, ground.shadow.with_alpha(look.soft * 1.3)),
            ],
        )
    }

    /// Dead: every colour at `k` of its alpha and drained of its hue, as
    /// [`crate::Glass::disabled`] does to a button.
    pub fn disabled(self, k: f32) -> Self {
        let f = |c: Color| {
            let v = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
            Color::rgba(v, v, v, c.a * k)
        };
        let p = self.plate;
        let plate = PlateStyle {
            top: f(p.top),
            bottom: f(p.bottom),
            rim: f(p.rim),
            edge_in: f(p.edge_in),
            ring: f(p.ring),
            sheen: f(p.sheen),
            shade: f(p.shade),
            lit: f(p.lit),
            bloom: f(p.bloom),
            glow: f(p.glow),
            spot: f(p.spot),
            spot_mid: f(p.spot_mid),
            outline: f(p.outline),
            ..p
        };
        let shadows = self.shadows.into_iter().map(|s| ShadowStyle { color: f(s.color), ..s }).collect();
        Self { plate, shadows }
    }

    /// Its prims at `rect`, bottom first: the shadows, then the plate.
    pub fn prims(&self, id: &str, rect: RectF) -> Vec<Prim> {
        let mut out: Vec<Prim> = self.shadows.iter().enumerate().rev().map(|(i, s)| Prim::Shadow { id: Prim::shadow_id(id, i), frame: rect, style: *s }).collect();
        out.push(Prim::Plate { id: id.to_owned(), rect, style: self.plate });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ground(dark: bool) -> Ground {
        Ground::designed(dark, Color::rgba(0.12, 0.12, 0.31, 0.3), Color::rgba(0.16, 0.16, 0.43, 0.12), Color::WHITE)
    }

    #[test]
    fn dome_lights_the_top_and_shades_the_bottom() {
        let (light, shade) = dome(1.5, 40.0);
        assert!(light > 0.3 && light < 0.4, "light {light}");
        assert!(shade > 0.08 && shade < 0.12, "shade {shade}");
    }

    #[test]
    fn thicker_glass_catches_more_light() {
        assert!(dome(3.0, 40.0).0 > dome(1.5, 40.0).0);
        assert!(dome(1.5, 28.0).0 > dome(1.5, 40.0).0, "the same glass bends harder on a lower button");
    }

    #[test]
    fn light_accents_darken_in_the_groove() {
        let orange = Color::hex(0xF27F3D);
        let track = on_tile(orange);
        let on = Thin::groove(26.0, Some([Color::hex(0xF9AE78), orange]), &ground(false));
        assert_eq!(on.plate.bottom, track);
        assert_eq!(Thin::groove(26.0, Some([Color::hex(0xF9AE78), orange]), &ground(true)).plate.bottom, orange, "a dark ground keeps it");
    }

    #[test]
    fn a_groove_is_the_dome_inside_out() {
        let g = Thin::groove(32.0, None, &ground(false));
        // Shade under the top edge (the sheen slot), light over the bottom one.
        assert_eq!((g.plate.sheen.r, g.plate.shade.r), (0.12, 1.0));
        assert_eq!(g.shadows.len(), 1);
    }

    #[test]
    fn prims_put_the_shadows_under_the_plate() {
        let k = Thin::plate(28.0, 1.0, &ground(false));
        let p = k.prims("key", RectF::new(0.0, 0.0, 40.0, 28.0));
        assert_eq!(p.len(), 3);
        assert!(matches!(&p[0], Prim::Shadow { id, .. } if id == "key-sh1"));
        assert!(matches!(&p[2], Prim::Plate { style, .. } if style.radius == 14.0 && style.outline.a > 0.0));
    }
}
