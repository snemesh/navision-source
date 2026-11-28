// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The drawing steps every NovaOS app's context has, written once.
//!
//! An app lays its window out through a context of its own (`D`, `F`,
//! `B`, `Ui`): where the prims go (`out`), the names of its plates from
//! frame to frame (`ids`), the palette (`p`) and whether it is the dark
//! one (`dark`). What a context does with them was the same code in six
//! apps; [`draw_kit!`](crate::draw_kit) gives it to a context that has
//! those four fields:
//!
//! ```ignore
//! nova_paint::draw_kit!(D<'_>: core, text, fill);
//! ```
//!
//! - `core`: `id`, `plate`, `icon`, `ts`, `ground`;
//! - `text`: `text`, `line`;
//! - `fill`: `fill`;
//! - `buttons`: `button_at`, `round_at` — a Liquid Glass button drawn
//!   under the context's names, on its ground;
//! - `lit` (with `buttons`; the context says whether the pointer is over
//!   a rect, `hovered`): `button_lit`, `round_lit` — the button as every
//!   app has it: lit under the pointer, pressed on its spring, grey and
//!   still when dead.
//!
//! What differs between apps stays theirs: what a hit does, whether the
//! pointer is over a rect (a clip, an open menu), why a button is dead.

#[doc(hidden)]
pub use nova_anim::RectF;
#[doc(hidden)]
pub use nova_theme::Color;

/// See the [module](crate::kit).
#[macro_export]
macro_rules! draw_kit {
    ($ty:ty: $($part:ident),+ $(,)?) => {
        impl $ty {
            $($crate::draw_kit!(@ $part);)+
        }
    };
    (@ core) => {
        /// A name for `tag` that is the same from frame to frame.
        pub(crate) fn id(&mut self, tag: &str) -> String {
            self.ids.id(tag)
        }
        pub(crate) fn plate(&mut self, tag: &str, rect: $crate::kit::RectF, style: $crate::PlateStyle) {
            let id = self.id(tag);
            self.out.push($crate::Prim::Plate { id, rect, style });
        }
        pub(crate) fn icon(&mut self, rect: $crate::kit::RectF, icon: $crate::Icon, color: $crate::kit::Color) {
            self.out.push($crate::Prim::Icon { rect, icon, color });
        }
        pub(crate) fn ts(&self, size: f32, weight: u16, color: $crate::kit::Color) -> $crate::TextStyle {
            $crate::TextStyle { size, weight, color, mono: false, read: 0, tracking: 0.0, italic: false }
        }
        pub(crate) fn ground(&self) -> $crate::Ground {
            $crate::Ground::new(self.p, self.dark)
        }
    };
    (@ text) => {
        pub(crate) fn text(&mut self, pos: (f32, f32), text: impl Into<String>, style: $crate::TextStyle) {
            self.out.push($crate::Prim::Text { pos, text: text.into(), style });
        }
        /// Text vertically centred in a line box of height `line` starting at `y`.
        pub(crate) fn line(&mut self, x: f32, y: f32, line: f32, text: impl Into<String>, style: $crate::TextStyle) {
            self.text((x, y + (line - style.size * 1.3) / 2.0), text, style);
        }
    };
    (@ buttons) => {
        /// `button`, lit and pressed as its maker set it, with its top-left
        /// at (`x`, `y`); returns its rect.
        pub(crate) fn button_at(&mut self, tag: &str, x: f32, y: f32, button: $crate::Button, m: &mut dyn $crate::Measure) -> $crate::kit::RectF {
            let (id, ground) = (self.id(tag), self.ground());
            button.draw(self.out, &id, x, y, &ground, m)
        }
        /// A round glass button `rect`, as `look` lights, presses or greys
        /// it; its icon is the caller's.
        pub(crate) fn round_at(&mut self, tag: &str, rect: $crate::kit::RectF, tint: $crate::Tint, look: impl FnOnce($crate::Glass) -> $crate::Glass) {
            let (id, ground) = (self.id(tag), self.ground());
            let glass = look($crate::Glass::button(rect.h, tint, &ground));
            self.out.extend(glass.prims(&id, rect));
        }
    };
    (@ lit) => {
        /// `button` at (`x`, `y`) as every NovaOS app has it: lit under the
        /// pointer unless it is dead, pressed as `press` says; returns its rect.
        pub(crate) fn button_lit(
            &mut self, tag: &str, x: f32, y: f32, button: $crate::Button, press: $crate::Press, m: &mut dyn $crate::Measure,
        ) -> $crate::kit::RectF {
            let r = $crate::kit::RectF::new(x, y, button.width(m), button.size.height());
            let lit = !button.disabled && self.hovered(r);
            self.button_at(tag, x, y, button.hovered(lit).pressed(press), m)
        }
        /// A round glass button `rect` the same way; a `dead` one is grey
        /// and neither lights nor presses. Its icon is the caller's.
        pub(crate) fn round_lit(&mut self, tag: &str, rect: $crate::kit::RectF, tint: $crate::Tint, press: $crate::Press, dead: bool) {
            let lit = !dead && self.hovered(rect);
            self.round_at(tag, rect, tint, |g| match (dead, lit) {
                (true, _) => g.disabled(),
                (false, true) => g.hovered().pressed(press),
                (false, false) => g.pressed(press),
            });
        }
    };
    (@ fill) => {
        /// A plate of one colour.
        pub(crate) fn fill(&mut self, tag: &str, rect: $crate::kit::RectF, radius: f32, color: $crate::kit::Color) {
            self.plate(tag, rect, $crate::PlateStyle::fill(radius, color, color));
        }
    };
}

#[cfg(test)]
mod tests {
    use crate::{Ids, Prim};
    use nova_theme::{Mode, Palette, Theme};

    struct D<'a> {
        out: &'a mut Vec<Prim>,
        ids: Ids,
        p: &'a Palette,
        dark: bool,
        hover: Option<(f32, f32)>,
    }
    crate::draw_kit!(D<'_>: core, text, fill, buttons, lit);

    impl D<'_> {
        fn hovered(&self, r: super::RectF) -> bool {
            self.hover.is_some_and(|at| r.contains(at))
        }
    }

    /// Every letter 6 px wide.
    struct Mono;
    impl crate::Measure for Mono {
        fn text_width(&mut self, text: &str, _: &crate::TextStyle) -> f32 {
            text.chars().count() as f32 * 6.0
        }
    }

    /// A button under the pointer is lit, a dead one is not, and a round
    /// one goes the same way.
    #[test]
    fn a_button_lights_under_the_pointer_unless_it_is_dead() {
        use crate::button::Size;
        use crate::{Button, Press, Tint};
        let theme = Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        let drawn = |hover: Option<(f32, f32)>, dead: bool| {
            let mut out = Vec::new();
            let mut d = D { out: &mut out, ids: Ids::new("t"), p: theme.palette(Mode::Light), dark: false, hover };
            let r = d.button_lit("btn", 10.0, 10.0, Button::new("Готово", Size::M).disabled(dead), Press::REST, &mut Mono);
            d.round_lit("round", super::RectF::new(200.0, 10.0, 28.0, 28.0), Tint::Clear, Press::REST, dead);
            (r, out)
        };
        let (r, rest) = drawn(None, false);
        let over = Some((r.x + 4.0, r.y + 4.0));
        assert_ne!(drawn(over, false).1, rest, "lit under the pointer");
        assert_eq!(drawn(over, true).1, drawn(None, true).1, "a dead one stays as it is");
        assert_ne!(drawn(Some((210.0, 20.0)), false).1, rest, "the round one too");
        assert_ne!(drawn(None, true).1, rest, "and a dead one is grey");
    }

    #[test]
    fn a_context_with_the_four_fields_draws_plates_text_and_icons() {
        let theme = Theme::from_json(include_str!("../../../design/tokens.json")).unwrap();
        let mut out = Vec::new();
        let mut d = D { out: &mut out, ids: Ids::new("t"), p: theme.palette(Mode::Dark), dark: true, hover: None };
        let ink = d.p.text;
        d.fill("row", super::RectF::new(0.0, 0.0, 10.0, 4.0), 2.0, ink);
        d.fill("row", super::RectF::new(0.0, 4.0, 10.0, 4.0), 2.0, ink);
        let st = d.ts(10.0, 500, ink);
        d.line(1.0, 0.0, 20.0, "a", st);
        d.icon(super::RectF::new(0.0, 0.0, 8.0, 8.0), crate::Icon::Spark, ink);
        let names: Vec<&str> = d.out.iter().filter_map(|p| match p { Prim::Plate { id, .. } => Some(id.as_str()), _ => None }).collect();
        assert!(names.len() == 2 && names[0] != names[1], "each plate its own name: {names:?}");
        assert!(matches!(&d.out[2], Prim::Text { pos, .. } if *pos == (1.0, (20.0 - 13.0) / 2.0)), "centred in its line: {:?}", d.out[2]);
        assert!(matches!(d.out[3], Prim::Icon { .. }) && d.ground().dark && !st.mono);
    }
}
