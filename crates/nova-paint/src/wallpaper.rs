// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A wallpaper's look as its shader takes it: the style it is drawn in,
//! the base color, the colors of its fields and waves (or hills), and the
//! mode, which lights its rims.

use nova_theme::{Color, Mode, WallStyle, Wallpaper};

/// What a wallpaper is drawn from, the desktop's and its previews alike.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct WallpaperLook {
    pub style: WallStyle,
    pub base: Color,
    /// The fields top left, bottom right and top right, then the waves'
    /// colors down the screen ([`nova_theme::Wallpaper::light`]).
    pub colors: [Color; WAVES],
    pub dark: bool,
}

/// Waves of the wallpaper, one color each.
pub const WAVES: usize = 5;

impl WallpaperLook {
    /// `colors` over `base`; a wallpaper with fewer colors fills the
    /// missing waves with its base.
    pub fn new(style: WallStyle, base: Color, colors: &[Color], dark: bool) -> Self {
        Self { style, base, colors: std::array::from_fn(|i| colors.get(i).copied().unwrap_or(base)), dark }
    }

    /// `wallpaper` in `mode`, over `base`.
    pub fn of(wallpaper: &Wallpaper, base: Color, mode: Mode) -> Self {
        Self::new(wallpaper.style, base, wallpaper.colors(mode), mode == Mode::Dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_colors_take_the_base() {
        let (base, a, b) = (Color::hex(0x0D0F1E), Color::hex(0x33429A), Color::hex(0x4E33A0));
        let look = WallpaperLook::new(WallStyle::Satin, base, &[a, b], true);
        assert_eq!(look.colors, [a, b, base, base, base]);
        let six = [a; 6];
        assert_eq!(WallpaperLook::new(WallStyle::Satin, base, &six, false).colors, [a; WAVES], "extra colors are left out");
    }
}
