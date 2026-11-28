// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Frosted Liquid Glass of what floats over a window's content — context
//! menus and their submenus, Quick Look, sheets of details, questions and
//! toasts: what is under it blurred and made more vivid
//! (as much as «Размытие» says), a thin veil over that (as dense as
//! «Прозрачность» says), light along the edge and one soft shadow. Rows
//! light up under the pointer with a softer glass of their own, groups are
//! parted by an etched hairline instead of tiles. The apps and the shell
//! take their menus from here.

use crate::{BackdropStyle, PlateStyle, Prim, ShadowStyle};
use nova_anim::RectF;
use nova_theme::{Color, Glass, Palette};

/// The veil over the blurred backdrop, top and bottom, as dense as
/// designed: white on a light ground, the window's colour on a dark one.
/// The backdrop is blurred over the window's own frosted glass, the colour
/// the compositor draws under the app.
const VEIL_LIGHT: (f32, f32) = (0.44, 0.32);
const VEIL_DARK: (f32, f32) = (0.46, 0.56);
/// Without a blur under it (the shell's menus over other programs'
/// windows) the veil is the window frame's own frosted colour, dense
/// enough to hide what is under it on its own.
const VEIL_SOLID: (f32, f32) = (0.97, 0.94);

/// A floating panel's glass: its backdrop (when the renderer can blur what is
/// under it), shadows and plate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frost {
    pub backdrop: Option<BackdropStyle>,
    pub shadows: [ShadowStyle; 2],
    pub plate: PlateStyle,
    dark: bool,
}

impl Frost {
    /// A floating panel with corners of `radius` on palette `p`, glass as
    /// the user set it in `glass`; `blurred`: the renderer blurs what is
    /// under it (inside an app's window).
    pub fn panel(radius: f32, p: &Palette, glass: &Glass, dark: bool, blurred: bool) -> Self {
        let white = Color::WHITE;
        let k = glass.density();
        let veil = |(top, bottom): (f32, f32), base: Color| (base.with_alpha((top * k).min(1.0)), base.with_alpha((bottom * k).min(1.0)));
        let (top, bottom) = match (blurred, dark) {
            (true, false) => veil(VEIL_LIGHT, white),
            (true, true) => veil(VEIL_DARK, p.solid_window),
            (false, _) => veil(VEIL_SOLID, p.frosted(p.window)),
        };
        let backdrop = blurred.then(|| BackdropStyle::frosted(radius, glass.frost(), glass.saturate, p.frosted(p.window)));
        let (lit, bloom, glow, sheen, outline) = if dark { (0.30, 0.16, 0.06, 0.035, 0.5) } else { (0.95, 0.5, 0.38, 0.22, 0.10) };
        let plate = PlateStyle {
            lit: white.with_alpha(lit),
            bloom: white.with_alpha(bloom),
            glow: white.with_alpha(glow),
            glow_w: 14.0,
            sheen: white.with_alpha(sheen),
            outline: p.edge.with_alpha(outline),
            ..PlateStyle::fill(radius, top, bottom)
        };
        let shade = p.shadow;
        let (near, far) = if dark { (0.45, 0.8) } else { (0.25, 0.55) };
        let shadows = [
            ShadowStyle { radius, offset_y: 1.0, blur: 3.0, spread: 0.0, color: shade.with_alpha(shade.a * near) },
            ShadowStyle { radius, offset_y: 16.0, blur: 40.0, spread: -8.0, color: shade.with_alpha(shade.a * far) },
        ];
        Self { backdrop, shadows, plate, dark }
    }

    /// The panel at `rect`: backdrop, shadows (first on top, CSS order)
    /// and plate; ids from `id`.
    pub fn prims(&self, id: &str, rect: RectF) -> Vec<Prim> {
        let mut out = Vec::with_capacity(4);
        if let Some(style) = self.backdrop {
            out.push(Prim::Backdrop { id: format!("{id}-backdrop"), rect, style });
        }
        for (i, s) in self.shadows.iter().enumerate().rev() {
            out.push(Prim::Shadow { id: Prim::shadow_id(id, i), frame: rect, style: *s });
        }
        out.push(Prim::Plate { id: id.to_owned(), rect, style: self.plate });
        out
    }

    /// The row under the pointer (or of the open submenu): softer glass
    /// with corners of `radius`, lit along its edge, no shadow of its own.
    pub fn row(&self, radius: f32) -> PlateStyle {
        let white = Color::WHITE;
        let (top, bottom, lit, bloom) = if self.dark { (0.11, 0.07, 0.22, 0.10) } else { (0.62, 0.42, 0.95, 0.35) };
        PlateStyle { lit: white.with_alpha(lit), bloom: white.with_alpha(bloom), outline: self.plate.outline.with_alpha(self.plate.outline.a * 0.6), ..PlateStyle::fill(radius, white.with_alpha(top), white.with_alpha(bottom)) }
    }

    /// The hairline between groups, `w` wide at `(x, y)`: a dark line with
    /// a light one under it, as if etched into the glass.
    pub fn rule(&self, id: &str, x: f32, y: f32, w: f32) -> [Prim; 2] {
        let (line, light) = if self.dark { (Color::rgba(0.0, 0.0, 0.0, 0.32), Color::WHITE.with_alpha(0.07)) } else { (Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 0.10), Color::WHITE.with_alpha(0.75)) };
        [
            Prim::Plate { id: format!("{id}-line"), rect: RectF::new(x, y, w, 1.0), style: PlateStyle::fill(0.5, line, line) },
            Prim::Plate { id: format!("{id}-light"), rect: RectF::new(x, y + 1.0, w, 1.0), style: PlateStyle::fill(0.5, light, light) },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::{Mode, Theme};

    fn theme() -> Theme {
        Theme::from_json(include_str!("../../../design/tokens.json")).unwrap()
    }

    #[test]
    fn inside_an_app_the_glass_is_thin_over_a_blur() {
        let t = theme();
        for mode in [Mode::Light, Mode::Dark] {
            let p = t.palette(mode);
            let dark = mode == Mode::Dark;
            let thin = Frost::panel(18.0, p, &t.glass, dark, true);
            let solid = Frost::panel(18.0, p, &t.glass, dark, false);
            let b = thin.backdrop.expect("blurred");
            assert!(b.blur == t.glass.frost() && b.saturate > 1.0 && b.ground.a == 1.0);
            assert!(solid.backdrop.is_none(), "the shell has no blur to show");
            assert!(thin.plate.top.a < solid.plate.top.a && thin.plate.bottom.a < solid.plate.bottom.a, "{mode:?}: thinner over a blur");
            assert!(solid.plate.top.a >= 0.9, "{mode:?}: dense enough alone");
            let prims = thin.prims("m", RectF::new(0.0, 0.0, 300.0, 200.0));
            assert!(matches!(prims[0], Prim::Backdrop { .. }), "the blur goes under its shadows and plate");
            assert!(matches!(prims.last(), Some(Prim::Plate { .. })));
        }
    }

    #[test]
    fn the_veil_follows_transparency_and_the_blur_follows_blur() {
        let t = theme();
        let p = t.palette(Mode::Light);
        let matte = Glass { transparency: 10.0, blur: 60.0, ..t.glass };
        let a = Frost::panel(18.0, p, &t.glass, false, true);
        let b = Frost::panel(18.0, p, &matte, false, true);
        assert!(b.plate.top.a > a.plate.top.a, "less transparent, denser veil");
        assert!(b.backdrop.unwrap().blur > a.backdrop.unwrap().blur);
    }

    #[test]
    fn the_blur_is_as_much_as_the_slider_says_from_a_floor() {
        let t = theme();
        let p = t.palette(Mode::Light);
        let blur = |px: f32| Frost::panel(18.0, p, &Glass { blur: px, ..t.glass }, false, true).backdrop.unwrap().blur;
        assert_eq!([blur(0.0), blur(8.0), blur(36.0), blur(60.0)], [8.0, 8.0, 36.0, 60.0]);
    }

    #[test]
    fn a_lit_row_is_glass_without_a_shadow() {
        let t = theme();
        let f = Frost::panel(18.0, t.palette(Mode::Light), &t.glass, false, true);
        let row = f.row(10.0);
        assert!(row.lit.a > 0.5 && row.top.a < 1.0 && row.top.a > row.bottom.a);
        assert_eq!(row.radius, 10.0);
    }
}
