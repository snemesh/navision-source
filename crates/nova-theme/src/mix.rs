// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Colour arithmetic the design rules need: WCAG luminance and contrast,
//! and mixing two colours in sRGB (CSS `color-mix(in srgb …)`) or in OKLab.

use crate::Color;

impl Color {
    /// WCAG relative luminance, 0 for black, 1 for white.
    pub fn luminance(self) -> f32 {
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// WCAG contrast ratio of two opaque colours, 1 to 21.
    pub fn contrast(self, other: Color) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// The share `t` of the way to `other` in sRGB, alpha included.
    pub fn mix(self, other: Color, t: f32) -> Color {
        let m = |a: f32, b: f32| a + (b - a) * t;
        Color::rgba(m(self.r, other.r), m(self.g, other.g), m(self.b, other.b), m(self.a, other.a))
    }

    /// The share `t` of the way to `other` in OKLab (CSS `color-mix(in
    /// oklab …)`): lightness and hue move evenly, so a colour pulled toward
    /// the text stays the same colour, only darker or lighter.
    pub fn mix_oklab(self, other: Color, t: f32) -> Color {
        let (a, b) = (oklab(self), oklab(other));
        let m = |i: usize| a[i] + (b[i] - a[i]) * t;
        let [r, g, bl] = from_oklab([m(0), m(1), m(2)]);
        Color::rgba(r, g, bl, self.a + (other.a - self.a) * t)
    }
}

fn linear(v: f32) -> f32 {
    if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

fn gamma(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// Björn Ottosson's OKLab of an sRGB colour.
fn oklab(c: Color) -> [f32; 3] {
    let (r, g, b) = (linear(c.r), linear(c.g), linear(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn from_oklab([l, a, b]: [f32; 3]) -> [f32; 3] {
    let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        gamma(4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_),
        gamma(-1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_38 * s_),
        gamma(-0.004_196_086_3 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_runs_from_one_to_twenty_one() {
        let black = Color::rgba(0.0, 0.0, 0.0, 1.0);
        assert!((Color::WHITE.contrast(black) - 21.0).abs() < 1e-3);
        assert_eq!(Color::WHITE.contrast(Color::WHITE), 1.0);
    }

    #[test]
    fn oklab_round_trips() {
        let c = Color::hex(0x4B5DDF);
        let back = c.mix_oklab(c, 0.5);
        for (x, y) in [(c.r, back.r), (c.g, back.g), (c.b, back.b)] {
            assert!((x - y).abs() < 1e-3, "{c:?} → {back:?}");
        }
    }

    #[test]
    fn mixes_reach_both_ends() {
        let (a, b) = (Color::hex(0xF27F3D), Color::hex(0x1B1D2E));
        assert_eq!(a.mix(b, 0.0), a);
        let to_b = a.mix_oklab(b, 1.0);
        assert!((to_b.r - b.r).abs() < 1e-3 && (to_b.b - b.b).abs() < 1e-3);
        // Pulled toward dark ink, orange keeps its hue: red stays the largest channel.
        let ring = a.mix_oklab(b, 0.2);
        assert!(ring.luminance() < a.luminance() && ring.r > ring.g && ring.g > ring.b);
    }
}
