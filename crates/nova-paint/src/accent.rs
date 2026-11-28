// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Accents that stay legible whichever the user picks: the tint under a
//! label and the label on it, the accent in a light groove and as a mark,
//! the ring around a chosen swatch. The kit's `onGlass`, `accTile` and the
//! swatch ring, so six accents and both themes keep their contrast.

use crate::Ground;
use nova_theme::Color;

/// Dark label for accents where white falls under 4.5 : 1.
pub const INK: Color = Color::rgba(27.0 / 255.0, 29.0 / 255.0, 46.0 / 255.0, 1.0);
/// What accent glass lies on in the dark theme: a dark sheet.
const DARK_UNDER: Color = Color::hex(0x262946);
/// A light-theme tile, the ground an accent in a groove must stand off.
pub(crate) const TILE: Color = Color::rgba(0.955, 0.96, 0.99, 1.0);
/// Labels: WCAG AA for body text.
pub const LABEL: f32 = 4.5;
/// Marks and fills that say "on": WCAG for UI parts.
pub const MARK: f32 = 3.0;

/// `c` darkened in 2 % steps (at most halved) until `good` holds.
fn darkened(c: Color, good: impl Fn(Color) -> bool) -> Color {
    let mut k = 1.0;
    let mut out = c;
    while !good(out) && k > 0.5 {
        k -= 0.02;
        out = Color::rgba(c.r * k, c.g * k, c.b * k, c.a);
    }
    out
}

/// Accent glass as it reads: the tint at its 88 % (the ground's
/// [`nova_theme::LiquidGlass::accent_body`]) over the ground.
fn glass(accent: Color, ground: &Ground) -> Color {
    let under = if ground.dark { DARK_UNDER } else { Color::WHITE };
    under.mix(accent.with_alpha(1.0), ground.liquid.accent_body)
}

/// White where it keeps 4.5 : 1 on `fill`, otherwise dark ink, unless
/// white still reads better; and its contrast.
fn best(fill: Color) -> (Color, f32) {
    let (white, ink) = (Color::WHITE.contrast(fill), INK.contrast(fill));
    if white >= LABEL || white >= ink { (Color::WHITE, white) } else { (INK, ink) }
}

/// The accent as it tints glass under a label: darkened just enough that
/// white or ink on it keeps 4.5 : 1 (Индиго and Фиалка on light, Роза
/// and Изумруд on dark need a step or a few).
pub fn legible(accent: Color, ground: &Ground) -> Color {
    darkened(accent, |c| best(glass(c, ground)).1 >= LABEL)
}

/// Accent glass as a flat fill, for a label to lie on (a selected name):
/// the [`legible`] tint at the glass's 88 %.
pub fn tinted(accent: Color, ground: &Ground) -> Color {
    legible(accent, ground).with_alpha(ground.liquid.accent_body)
}

/// The label on accent glass ([`legible`] under it).
pub fn label_on(accent: Color, ground: &Ground) -> Color {
    best(glass(legible(accent, ground), ground)).0
}

/// The accent inside a light-theme groove or track, darkened until it
/// stands 3 : 1 off the tile, so a light accent still reads as on.
pub fn on_tile(c: Color) -> Color {
    darkened(c, |c| c.contrast(TILE) >= MARK)
}

/// Ticks and other marks in the accent (light end, deep end): the light end
/// on a dark ground, the deep end held 3 : 1 off a light one.
pub fn mark([light, deep]: [Color; 2], dark: bool) -> Color {
    if dark { light } else { on_tile(deep) }
}

/// The ring around the chosen swatch: the swatch's own colour 20 % toward
/// the text in OKLab, a touch darker on light, lighter on dark.
pub fn ring(swatch: Color, text: Color) -> Color {
    swatch.mix_oklab(text, 0.2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Theme;

    const TOKENS: &str = include_str!("../../../design/tokens.json");

    fn accents() -> Vec<(String, [Color; 2])> {
        Theme::from_json(TOKENS).unwrap().accents.into_iter().map(|a| (a.name, a.gradient)).collect()
    }

    fn ground(dark: bool) -> Ground {
        let t = Theme::from_json(TOKENS).unwrap();
        Ground::new(t.palette(if dark { nova_theme::Mode::Dark } else { nova_theme::Mode::Light }), dark)
    }

    #[test]
    fn every_accent_keeps_its_labels_legible_in_both_themes() {
        for (name, [_, base]) in accents() {
            for g in [ground(false), ground(true)] {
                let dark = g.dark;
                let tint = legible(base, &g);
                let label = label_on(base, &g);
                let c = label.contrast(glass(tint, &g));
                assert!(c >= LABEL, "{name}, dark {dark}: {c:.2}");
                assert!(tint.r <= base.r && tint.luminance() >= base.luminance() * 0.75, "{name}: a step darker at most a little");
            }
        }
    }

    #[test]
    fn labels_follow_the_accent() {
        let hex = Color::hex;
        // Indigo and violet keep white in both themes; orange and the soft red need ink.
        for g in [ground(false), ground(true)] {
            assert_eq!(label_on(hex(0x4B5DDF), &g), Color::WHITE);
            assert_eq!(label_on(hex(0x7A4AE6), &g), Color::WHITE);
        }
        let light = ground(false);
        assert_eq!(label_on(hex(0xF27F3D), &light), INK);
        assert_eq!(label_on(hex(0xE5566B), &light), INK);
        assert_eq!(legible(hex(0xF27F3D), &light), hex(0xF27F3D), "ink reads on orange as it is");
    }

    #[test]
    fn every_accent_marks_3_to_1() {
        let dark_tile = Color::hex(0x262946);
        for (name, gradient) in accents() {
            let light = mark(gradient, false);
            assert!(light.contrast(TILE) >= MARK, "{name} on a light tile: {:.2}", light.contrast(TILE));
            let dark = mark(gradient, true);
            assert!(dark.contrast(dark_tile) >= MARK, "{name} on a dark sheet: {:.2}", dark.contrast(dark_tile));
        }
        let indigo = Color::hex(0x4B5DDF);
        assert_eq!(on_tile(indigo), indigo, "dark enough already");
        let orange = Color::hex(0xF27F3D);
        assert!(on_tile(orange).r < orange.r);
    }

    #[test]
    fn the_swatch_ring_stands_off_the_page() {
        let (ink, ink_dark) = (Color::hex(0x1B1D2E), Color::hex(0xECEEFA));
        for (name, [_, base]) in accents() {
            let (on_light, on_dark) = (ring(base, ink), ring(base, ink_dark));
            assert!(on_light.contrast(TILE) >= MARK, "{name} light: {:.2}", on_light.contrast(TILE));
            assert!(on_dark.contrast(DARK_UNDER) >= MARK, "{name} dark: {:.2}", on_dark.contrast(DARK_UNDER));
            assert!(on_light.luminance() < base.luminance() && on_dark.luminance() > base.luminance());
        }
    }
}
