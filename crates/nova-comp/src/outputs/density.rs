// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The scale of a monitor the settings leave alone, from how dense its
//! pixels are: its size in pixels over its size in the EDID, brought to
//! a density people read comfortably at that distance, rounded to a step
//! Settings offers. A 32″ 4K panel gets 150 %, a 27″ 4K 175 %, a 24″ 4K
//! 200 %, a 27″ 1440p 100 %, a 14″ 3K laptop panel 200 %.
//!
//! The rule is KWin's (`OutputConfigurationStore::chooseScale`): desktop
//! monitors aim at 96 logical dots per inch, laptop-sized panels — closer
//! to the eyes — at 125; a scale under 1.2 is not worth the softness of a
//! fractional one. Between steps it goes to a quarter, then to the
//! smaller of two Settings steps. mutter (`calculate_scale`) aims at 110
//! for screens of 20″ and up, which puts a 32″ 4K at 125 % — smaller than
//! what people choose on macOS for such a panel ("looks like 2560 × 1440",
//! 150 %); Apple's own 218 dpi displays at 2× are ~109, but they sit
//! closer. The density comes from the diagonals, as in mutter, so a
//! centimetre rounded in either side of the EDID moves it little. Without
//! a size (projectors, EDIDs that give an aspect ratio instead: one of
//! the two bytes is 0, or the "size" is the aspect itself: 160 × 90 cm,
//! mutter's `meta_monitor_has_aspect_as_size`) the width decides, as
//! before: 2 on 4K-class panels, 1 on others. A screen taller than half a
//! metre is a TV watched from a sofa (KWin: 30.5 dots per inch there).
//!
//! A scale is chosen for a size: when Settings change the size, the scale
//! goes along ([`carried`]) so that things stay as large as they were —
//! 200 % at 3840 × 2160 is 100 % at 1920 × 1080, not a desktop 960 across.

use super::modes::SCALES;

/// Logical dots per inch a desktop monitor aims at (KWin: 96).
const DESKTOP_DPI: f64 = 96.0;
/// Logical dots per inch a panel under [`NEAR_INCHES`] aims at: it is read
/// from closer (KWin: 125 for laptop panels).
const NEAR_DPI: f64 = 125.0;
/// Logical dots per inch a screen over [`FAR_CM`] tall aims at (KWin: 30.5).
const FAR_DPI: f64 = 30.5;
/// Taller than this is a TV, watched from across the room (KWin: 500 mm).
const FAR_CM: f64 = 50.0;
/// Sizes that are an aspect ratio written where the centimetres go
/// (mutter's list, in cm): no size at all.
const ASPECTS: [(u8, u8); 4] = [(160, 90), (160, 100), (16, 9), (16, 10)];
/// Below this diagonal a panel is laptop-sized (mutter: 20″).
const NEAR_INCHES: f64 = 20.0;
/// Under this a fractional scale costs sharpness for little size (KWin: 1.2).
const LEAST_FRACTION: f64 = 1.2;
/// The narrowest logical width a scale may leave (Settings offers none narrower).
pub const MIN_WIDTH: f64 = 1024.0;

/// The scale for a mode of `px` pixels on a panel of `cm` centimetres
/// (0 when the EDID does not say).
pub fn auto_scale(px: (u16, u16), cm: (u8, u8)) -> f64 {
    let (w, h) = (px.0 as f64, px.1 as f64);
    let (wc, hc) = (cm.0 as f64, cm.1 as f64);
    if wc == 0.0 || hc == 0.0 || ASPECTS.contains(&cm) {
        return if w >= 3000.0 { 2.0 } else { 1.0 };
    }
    let inches = (wc * wc + hc * hc).sqrt() / 2.54;
    let dpi = (w * w + h * h).sqrt() / inches;
    let aim = if hc > FAR_CM {
        FAR_DPI
    } else if inches < NEAR_INCHES {
        NEAR_DPI
    } else {
        DESKTOP_DPI
    };
    let perfect = dpi / aim;
    if perfect < LEAST_FRACTION {
        return 1.0;
    }
    // To a quarter, as GNOME steps; then the nearest step Settings has.
    step_near((perfect * 4.0).round() / 4.0, px.0)
}

/// The step Settings offer nearest to `want` that leaves [`MIN_WIDTH`]
/// across `width` pixels; the smaller one on a tie (2.25 → 2, not 2.5).
fn step_near(want: f64, width: u16) -> f64 {
    SCALES
        .iter()
        .map(|p| *p as f64 / 100.0)
        .filter(|s| *s == 1.0 || width as f64 / s >= MIN_WIDTH)
        .min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs()))
        .unwrap_or(1.0)
}

/// The scale at `to` pixels across that keeps things as large on the panel
/// as `scale` made them at `from` across.
pub fn carried(scale: f64, from: u16, to: u16) -> f64 {
    step_near(scale * to as f64 / from.max(1) as f64, to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dense_panels_get_larger_scales() {
        // An Odyssey G8: 70 × 40 cm, 139 dpi.
        assert_eq!(auto_scale((3840, 2160), (70, 40)), 1.5);
        assert_eq!(auto_scale((3840, 2160), (60, 34)), 1.75, "27″ 4K");
        assert_eq!(auto_scale((3840, 2160), (53, 30)), 2.0, "24″ 4K");
        assert_eq!(auto_scale((5120, 2880), (60, 34)), 2.0, "27″ 5K, as macOS");
        assert_eq!(auto_scale((2560, 1440), (60, 34)), 1.0, "27″ 1440p");
        assert_eq!(auto_scale((2560, 1440), (70, 39)), 1.0, "32″ 1440p");
        assert_eq!(auto_scale((1920, 1080), (53, 30)), 1.0, "24″ 1080p");
    }

    #[test]
    fn the_scale_goes_along_with_the_size() {
        assert_eq!(carried(2.0, 3840, 1920), 1.0, "the bug: 200 % stayed, and the desktop was 960 across");
        assert_eq!(carried(1.5, 3840, 1920), 1.0, "75 % is no step: the nearest");
        assert_eq!(carried(3.0, 3840, 1920), 1.5);
        assert_eq!(carried(1.0, 1920, 3840), 2.0, "and back");
        assert_eq!(carried(1.75, 3840, 3840), 1.75);
        assert_eq!(carried(2.0, 3840, 1280), 1.0, "never under 100 %");
    }

    #[test]
    fn a_tv_is_read_from_afar_and_an_aspect_is_no_size() {
        assert_eq!(auto_scale((3840, 2160), (121, 68)), 2.5, "55″ 4K TV");
        assert_eq!(auto_scale((1920, 1080), (89, 50)), 1.0, "40″ 1080p: a large monitor still");
        assert_eq!(auto_scale((1920, 1080), (160, 90)), 1.0, "16:9 written as 160 × 90 cm");
        assert_eq!(auto_scale((3840, 2160), (16, 9)), 2.0);
    }

    #[test]
    fn laptop_panels_aim_closer() {
        assert_eq!(auto_scale((3024, 1964), (30, 20)), 2.0, "14″ 3K");
        assert_eq!(auto_scale((1920, 1080), (29, 17)), 1.25, "13″ 1080p");
        assert_eq!(auto_scale((1366, 768), (34, 19)), 1.0, "15″ 768p");
    }

    #[test]
    fn without_a_size_the_width_decides_and_the_scale_leaves_room() {
        assert_eq!(auto_scale((3840, 2160), (0, 0)), 2.0);
        assert_eq!(auto_scale((3840, 2160), (0, 79)), 2.0, "an aspect ratio, not a size");
        assert_eq!(auto_scale((2560, 1440), (0, 0)), 1.0);
        // A tiny 1280-wide panel would want 2.5, but 1280 / 1.25 is the most that leaves 1024 across.
        assert_eq!(auto_scale((1280, 800), (10, 6)), 1.25);
    }
}
