// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Liquid Glass, the material of buttons (the kit's «Кнопка из жидкого
//! стекла», preset «Обычное»): an almost clear body whose form comes from
//! light on its edge, not from fill and shade, over one short soft shadow;
//! pressed, it lights up from within where it was touched and swells.
//! Over text and pictures its edge is a lens on what is under it.
//! The shell and the apps take their buttons and chosen segments from here;
//! the tokens' `glass.liquid` says how dense and bright it is.

use crate::{
    accent::legible,
    hint::{self, Hint},
    BackdropStyle, PlateStyle, Prim, ShadowStyle,
};
use nova_anim::RectF;
use nova_theme::{Color, LiquidGlass, Palette, ThinGlass};

/// What fills the glass.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Tint {
    /// Clear glass: every other action.
    Clear,
    /// Glass tinted with an accent: the one main action of a group, a choice with consequences.
    Accent(Color),
}

/// What the glass lies on: a light or a dark ground, its shadow and edge
/// colours (only their RGB counts), the ink of labels on clear glass, and
/// how liquid and thin glass read on it (its palette's [`Palette::liquid`]
/// and [`Palette::thin`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    pub dark: bool,
    pub shadow: Color,
    pub edge: Color,
    pub ink: Color,
    pub liquid: LiquidGlass,
    pub thin: ThinGlass,
}

impl Ground {
    pub fn new(p: &Palette, dark: bool) -> Self {
        Self { dark, shadow: p.shadow, edge: p.edge, ink: p.text, liquid: p.liquid, thin: p.thin }
    }

    /// A ground of these colours with the glass as the kit designs it.
    #[cfg(test)]
    pub(crate) fn designed(dark: bool, shadow: Color, edge: Color, ink: Color) -> Self {
        let mode = if dark { nova_theme::Mode::Dark } else { nova_theme::Mode::Light };
        Self { dark, shadow, edge, ink, liquid: LiquidGlass::designed(mode), thin: ThinGlass::designed(mode) }
    }
}

/// Between a segment groove and the plate lying in it ([`Glass::in_groove`]).
pub const GROOVE_INSET: f32 = 4.0;

/// A button held down or springing back, and where its light comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    /// How far it has swelled (`--prs`): 0 at rest, 1 held; its spring
    /// overshoots a little either way.
    pub depth: f32,
    /// How bright the light from within is (`--glow`), 0 to 1.
    pub light: f32,
    /// Where the light comes from: where it was touched, or where the
    /// pointer is on it, as shares of its width and height.
    pub at: (f32, f32),
}

impl Press {
    /// Not pressed; a hover light, if any, in the middle.
    pub const REST: Press = Press { depth: 0.0, light: 0.0, at: (0.5, 0.5) };
}

impl Default for Press {
    fn default() -> Self {
        Self::REST
    }
}

/// A glass plate and its shadow.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Glass {
    /// The plate, with its 0.5 px outline ([`PlateStyle::outline`]), which
    /// grows with it when pressed.
    pub plate: PlateStyle,
    /// The drop shadow.
    pub shadow: ShadowStyle,
    pub tint: Tint,
    /// What is under it, bent and blurred ([`Glass::over_content`]).
    pub backdrop: Option<BackdropStyle>,
    /// The rim's brightness before hover and press lift it, and whether
    /// the pointer is on it (0 or 1): their lifts add up, as in the kit.
    rim: f32,
    hover: f32,
    /// How hover, press, content under it and death change it.
    look: LiquidGlass,
    /// A button that can be pressed ([`Glass::pressed`]): drawn while the
    /// hints are recorded, it puts a [`Hint::Press`]. Not on the wire.
    #[cfg_attr(feature = "serde", serde(skip))]
    pressable: Pressable,
}

/// Whether a glass can be pressed: a mark of where it came from, not of how
/// it looks, so every two are equal and two glasses compare by their look.
#[derive(Debug, Clone, Copy, Default)]
struct Pressable(bool);

impl PartialEq for Pressable {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Glass {
    /// A capsule or a circle `h` high: a button.
    pub fn button(h: f32, tint: Tint, ground: &Ground) -> Self {
        let l = &ground.liquid;
        let white = Color::WHITE;
        let (body, rim, glow, glow_w, ring, drop) = match tint {
            Tint::Clear => (
                white.with_alpha(l.body),
                l.rim,
                l.glow,
                0.22 * h,
                ground.edge.with_alpha(l.ring),
                (0.08 * h, 0.4 * h, -0.1 * h, ground.shadow.with_alpha(l.shadow)),
            ),
            Tint::Accent(c) => (
                legible(c, ground).with_alpha(l.accent_body),
                l.accent_rim,
                l.glow_accent,
                0.16 * h,
                c.with_alpha(0.4),
                (0.10 * h, 0.45 * h, -0.12 * h, c.with_alpha(0.15)),
            ),
        };
        Self::made(h / 2.0, tint, l, body, rim, glow, glow_w, ring, drop)
    }

    /// The plate `h` high lying in a segment groove under the chosen label:
    /// the same glass, denser, its shadow short since it lies in the groove.
    pub fn in_groove(h: f32, tint: Tint, ground: &Ground) -> Self {
        let l = &ground.liquid;
        let white = Color::WHITE;
        let (body, rim, glow, glow_w, ring, drop) = match tint {
            Tint::Clear => (white.with_alpha(l.in_groove), l.rim, l.glow, 0.22 * h, ground.edge.with_alpha(l.ring * 0.7), (1.0, 6.0, -1.0, ground.shadow.with_alpha(l.shadow * 1.6))),
            Tint::Accent(c) => (legible(c, ground).with_alpha(l.accent_body), l.accent_rim, l.glow_accent, 0.18 * h, c.with_alpha(0.4), (1.0, 6.0, -1.0, c.with_alpha(0.25))),
        };
        Self::made(h / 2.0, tint, l, body, rim, glow, glow_w, ring, drop)
    }

    #[allow(clippy::too_many_arguments)] // the kit's Liquid Glass recipe: each token of the look is one argument
    fn made(radius: f32, tint: Tint, look: &LiquidGlass, body: Color, rim: f32, glow: f32, glow_w: f32, ring: Color, (y, blur, spread, color): (f32, f32, f32, Color)) -> Self {
        let white = Color::WHITE;
        let plate = PlateStyle {
            radius,
            lit: white.with_alpha(rim),
            bloom: white.with_alpha(look.bloom),
            glow: white.with_alpha(glow),
            glow_w,
            outline: ring,
            ..PlateStyle::fill(radius, body, body)
        };
        let shadow = ShadowStyle { radius, offset_y: y, blur, spread, color };
        Self { plate, shadow, tint, backdrop: None, rim, hover: 0.0, look: *look, pressable: Pressable(false) }
    }

    /// The pointer is on it.
    pub fn hovered(mut self) -> Self {
        self.hover = 1.0;
        let hover = self.look.hover;
        let p = &mut self.plate;
        if self.tint == Tint::Clear {
            p.top = p.top.with_alpha(p.top.a + hover.body);
            p.bottom = p.top;
        }
        p.lit = p.lit.with_alpha((self.rim * (1.0 + hover.rim)).min(1.0));
        p.spot = Color::WHITE.with_alpha(hover.spot.0);
        p.spot_mid = Color::WHITE.with_alpha(hover.spot.1);
        self
    }

    /// Held down or springing back, lit from `press.at`: the light from
    /// within, a brighter edge, the glass grown about its centre and its
    /// shadow longer. At rest it only moves the hover light to `press.at`.
    /// A button that can be pressed from now on ([`Hint::Press`]).
    pub fn pressed(mut self, press: Press) -> Self {
        self.pressable = Pressable(true);
        let white = Color::WHITE;
        // Capsules and circles: the radius is half the height.
        let h = 2.0 * self.plate.radius;
        let (depth, light) = (press.depth, press.light.max(0.0));
        let (hover, k) = (self.look.hover, self.look.press);
        let p = &mut self.plate;
        p.spot_at = press.at;
        p.spot = white.with_alpha(hover.spot.0 * self.hover + k.spot.0 * light);
        p.spot_mid = white.with_alpha(hover.spot.1 * self.hover + k.spot.1 * light);
        p.lit = p.lit.with_alpha((self.rim * (1.0 + hover.rim * self.hover + k.rim * light)).min(1.0));
        p.bloom = p.bloom.with_alpha((p.bloom.a * (1.0 + k.bloom * light)).min(1.0));
        p.glow = p.glow.with_alpha((p.glow.a * (1.0 + k.glow * light)).min(1.0));
        // The whole button scales, its shadow too (CSS transforms it as one).
        let grow = 1.0 + k.grow * depth;
        p.grow = grow;
        let d = &mut self.shadow;
        d.offset_y = (d.offset_y + k.drop * h * depth) * grow;
        d.blur = ((d.blur + k.blur * h * depth) * grow).max(0.0);
        d.spread *= grow;
        d.radius *= grow;
        d.color = d.color.with_alpha((d.color.a * (1.0 + k.shadow * depth)).clamp(0.0, 1.0));
        self
    }

    /// Floating over text and pictures (windows' floating buttons, the
    /// bars over the desktop): a denser shadow, and the edge a lens over
    /// what is under it, drawn on `ground` where nothing is. Only where
    /// the renderer can draw what is under it again ([`Prim::Backdrop`]).
    pub fn over_content(mut self, ground: Color) -> Self {
        let (k, lens) = (self.look.over_content, self.look.lens);
        let d = &mut self.shadow;
        d.color = d.color.with_alpha((d.color.a * k).min(1.0));
        self.backdrop = Some(BackdropStyle { lens: lens.bend, ..BackdropStyle::frosted(self.plate.radius, lens.blur, lens.saturate, ground) });
        self
    }

    /// Dead: the glass at 45 % (the look's `disabled`), an accent drained of its colour.
    pub fn disabled(self) -> Self {
        let grey = |c: Color| {
            let v = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
            Color::rgba(v, v, v, c.a)
        };
        let mut g = self.faded(self.look.disabled);
        g.plate.top = grey(g.plate.top);
        g.plate.bottom = grey(g.plate.bottom);
        g.plate.outline = grey(g.plate.outline);
        g.shadow.color = grey(g.shadow.color);
        // A dead button is not pressed.
        g.pressable = Pressable(false);
        g
    }

    /// Every colour at `k` of its alpha: a ghost of it.
    pub fn faded(self, k: f32) -> Self {
        let f = |c: Color| c.with_alpha(c.a * k);
        let p = self.plate;
        let plate = PlateStyle {
            top: f(p.top),
            bottom: f(p.bottom),
            lit: f(p.lit),
            bloom: f(p.bloom),
            glow: f(p.glow),
            spot: f(p.spot),
            spot_mid: f(p.spot_mid),
            outline: f(p.outline),
            ..p
        };
        let backdrop = self.backdrop.map(|b| BackdropStyle { alpha: b.alpha * k, ..b });
        Self { plate, shadow: ShadowStyle { color: f(self.shadow.color), ..self.shadow }, backdrop, rim: self.rim * k, ..self }
    }

    /// Its prims at `rect`, bottom first: what is under it bent (over
    /// content), the drop shadow, the plate. A pressed plate grows by
    /// itself ([`PlateStyle::grow`]); the shadow is cast by the grown
    /// shape and the lens is as big. While the hints are recorded, a glass
    /// that can be pressed puts its [`Hint::Press`] at `rect`.
    pub fn prims(&self, id: &str, rect: RectF) -> Vec<Prim> {
        if self.pressable.0 && hint::recording() {
            hint::put(Hint::Press { id: id.to_owned(), rect, glass: *self });
        }
        if hint::recording() {
            hint::segment_at(id, rect, *self);
        }
        let g = self.plate.grow;
        let frame = RectF::new(rect.x - rect.w * (g - 1.0) / 2.0, rect.y - rect.h * (g - 1.0) / 2.0, rect.w * g, rect.h * g);
        let mut out = Vec::with_capacity(3);
        if let Some(style) = self.backdrop {
            out.push(Prim::Backdrop { id: format!("{id}-lens"), rect: frame, style: BackdropStyle { radius: style.radius * g, ..style } });
        }
        out.push(Prim::Shadow { id: Prim::shadow_id(id, 0), frame, style: self.shadow });
        out.push(Prim::Plate { id: id.to_owned(), rect, style: self.plate });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCENT_BODY: f32 = LiquidGlass::LIGHT.accent_body;
    const DISABLED: f32 = LiquidGlass::LIGHT.disabled;

    fn ground(dark: bool) -> Ground {
        Ground::designed(dark, Color::rgba(30.0 / 255.0, 30.0 / 255.0, 80.0 / 255.0, 0.3), Color::rgba(40.0 / 255.0, 40.0 / 255.0, 110.0 / 255.0, 0.12), Color::WHITE)
    }

    #[test]
    fn clear_glass_is_a_veil_with_a_lit_edge() {
        let g = Glass::button(40.0, Tint::Clear, &ground(false));
        assert_eq!((g.plate.radius, g.plate.top.a, g.plate.lit.a), (20.0, 0.14, 0.9));
        assert_eq!((g.plate.sheen.a, g.plate.shade.a), (0.0, 0.0), "no light or shade bands on the body");
        // The kit's `0 3.2px 16px -4px` for a 40 px button, at 8 %.
        let d = g.shadow;
        assert!((d.offset_y - 3.2).abs() < 1e-5);
        assert_eq!((d.blur, d.spread, d.color.a), (16.0, -4.0, 0.08));
        assert_eq!(g.plate.outline.a, 0.09, "the 0.5 px outline is the plate's");
    }

    #[test]
    fn dark_glass_is_smoky() {
        let (light, dark) = (Glass::button(32.0, Tint::Clear, &ground(false)), Glass::button(32.0, Tint::Clear, &ground(true)));
        assert!(dark.plate.top.a < light.plate.top.a && dark.plate.lit.a < light.plate.lit.a);
        assert!(dark.shadow.color.a > light.shadow.color.a, "a dark ground needs a denser shadow");
    }

    #[test]
    fn accent_glass_takes_its_colour() {
        let violet = Color::hex(0x7255D8);
        let g = Glass::button(40.0, Tint::Accent(violet), &ground(false));
        assert_eq!(g.plate.top, legible(violet, &ground(false)).with_alpha(ACCENT_BODY), "a step darker, for its white label");
        assert_eq!(g.plate.glow_w, 0.16 * 40.0);
        assert_eq!(g.shadow.color, violet.with_alpha(0.15));
        let orange = Color::hex(0xF27F3D);
        assert_eq!(Glass::button(40.0, Tint::Accent(orange), &ground(false)).plate.top, orange.with_alpha(ACCENT_BODY), "ink reads on it as it is");
    }

    #[test]
    fn hover_brightens_clear_glass() {
        let g = Glass::button(40.0, Tint::Clear, &ground(false));
        let h = g.hovered();
        assert!((h.plate.top.a - 0.18).abs() < 1e-6);
        assert!(h.plate.lit.a > g.plate.lit.a);
        assert_eq!((h.plate.spot.a, h.plate.spot_mid.a), (0.10, 0.03));
        let a = Glass::button(40.0, Tint::Accent(Color::hex(0x4B5DDF)), &ground(false));
        assert_eq!(a.hovered().plate.top, a.plate.top, "the tint stays");
    }

    #[test]
    fn a_dead_button_fades_and_greys() {
        let g = Glass::button(40.0, Tint::Accent(Color::hex(0xE5566B)), &ground(false)).disabled();
        let t = g.plate.top;
        assert!((t.a - ACCENT_BODY * DISABLED).abs() < 1e-6);
        assert!((t.r - t.g).abs() < 1e-6 && (t.g - t.b).abs() < 1e-6);
    }

    #[test]
    fn prims_put_the_shadow_under_the_plate() {
        let g = Glass::in_groove(24.0, Tint::Clear, &ground(false));
        let p = g.prims("seg", RectF::new(0.0, 0.0, 60.0, 24.0));
        assert!(matches!(&p[0], Prim::Shadow { id, style, .. } if id == "seg-sh0" && style.blur == 6.0));
        assert!(matches!(&p[1], Prim::Plate { style, .. } if style.top.a == 0.72));
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn a_pressed_button_lights_up_where_it_was_touched() {
        let g = Glass::button(40.0, Tint::Clear, &ground(false));
        let p = g.pressed(Press { depth: 1.0, light: 1.0, at: (0.35, 0.6) }).plate;
        assert_eq!((p.spot.a, p.spot_mid.a, p.spot_at), (0.42, 0.12, (0.35, 0.6)));
        assert_eq!(p.lit.a, 1.0, "0.9 × 1.3, at most 1");
        assert!(close(p.bloom.a, 0.7) && close(p.glow.a, 0.6));
        assert!(close(p.grow, 1.035));
        assert_eq!(p.top, g.plate.top, "the veil stays");
    }

    #[test]
    fn a_pressed_button_casts_a_longer_shadow() {
        // `0 calc(h × (.08 + .04 prs)) calc(h × (.4 + .15 prs)) -.1h`, 30 % denser,
        // the whole of it scaled with the button.
        let g = Glass::button(40.0, Tint::Clear, &ground(false)).pressed(Press { depth: 1.0, light: 1.0, at: (0.5, 0.5) });
        let d = g.shadow;
        assert!(close(d.offset_y, 4.8 * 1.035) && close(d.blur, 22.0 * 1.035) && close(d.spread, -4.0 * 1.035));
        assert!(close(d.color.a, 0.104));
        let [Prim::Shadow { frame, .. }, _] = g.prims("b", RectF::new(10.0, 10.0, 100.0, 40.0))[..] else { panic!() };
        assert!(close(frame.w, 103.5) && close(frame.x, 8.25) && close(frame.y, 9.3), "about its centre: {frame:?}");
    }

    #[test]
    fn hover_and_press_light_add_up() {
        let g = Glass::button(32.0, Tint::Clear, &ground(true)).hovered().pressed(Press { depth: 0.5, light: 1.0, at: (0.5, 0.5) });
        assert!(close(g.plate.spot.a, 0.52) && close(g.plate.spot_mid.a, 0.15));
        assert!(close(g.plate.lit.a, 0.56 * 1.45), "the rim lifts by 0.15 + 0.3, not 1.15 × 1.3");
    }

    #[test]
    fn at_rest_a_press_only_moves_the_hover_light() {
        let g = Glass::button(40.0, Tint::Accent(Color::hex(0x4B5DDF)), &ground(false)).hovered();
        let at = g.pressed(Press { at: (0.2, 0.4), ..Press::REST });
        assert_eq!(at.plate.spot_at, (0.2, 0.4));
        assert_eq!(Glass { plate: PlateStyle { spot_at: (0.5, 0.5), ..at.plate }, ..at }, g);
    }

    #[test]
    fn over_content_the_edge_is_a_lens_under_a_denser_shadow() {
        let wall = Color::hex(0xE9ECFA);
        let flat = Glass::button(40.0, Tint::Clear, &ground(false));
        assert_eq!(flat.prims("b", RectF::new(0.0, 0.0, 120.0, 40.0)).len(), 2, "on a tile there is nothing to bend");
        let g = flat.over_content(wall);
        assert!(close(g.shadow.color.a, 0.08 * 1.8));
        let p = g.prims("b", RectF::new(0.0, 0.0, 120.0, 40.0));
        let Prim::Backdrop { id, rect, style } = &p[0] else { panic!("the lens goes under the shadow: {p:?}") };
        assert_eq!((id.as_str(), *rect), ("b-lens", RectF::new(0.0, 0.0, 120.0, 40.0)));
        assert_eq!((style.radius, style.blur, style.saturate, style.lens, style.ground), (20.0, 2.5, 1.8, 5.0, wall));
        assert!(matches!(p[1], Prim::Shadow { .. }) && matches!(p[2], Prim::Plate { .. }));
        assert_eq!(g.disabled().backdrop.map(|b| b.alpha), Some(DISABLED), "a dead button's lens fades with it");
    }

    #[test]
    fn a_pressed_lens_swells_with_its_glass() {
        let g = Glass::button(40.0, Tint::Clear, &ground(true)).over_content(Color::hex(0x0D0F1E)).pressed(Press { depth: 1.0, light: 1.0, at: (0.5, 0.5) });
        let p = g.prims("b", RectF::new(10.0, 10.0, 100.0, 40.0));
        let (Prim::Backdrop { rect, style, .. }, Prim::Shadow { frame, .. }) = (&p[0], &p[1]) else { panic!() };
        assert_eq!(rect, frame, "the lens is the grown glass");
        assert!(close(style.radius, 20.0 * 1.035));
    }
}
