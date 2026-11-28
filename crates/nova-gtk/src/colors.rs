// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The colours a GTK theme needs, derived from NovaOS's palette and accent
//! for one mode, and how they are written in CSS. Glassy tokens become the
//! opaque colours they show over a window's sheet: GTK draws no blur.

use nova_theme::{Color, Mode, Theme};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Colors {
    pub dark: bool,
    /// Windows and dialogs (the kit's `--sheet`).
    pub bg: Color,
    pub fg: Color,
    pub fg2: Color,
    /// Lists, text views, entries' ground.
    pub view: Color,
    /// Popovers and menus, a step off the window.
    pub popover: Color,
    pub field: Color,
    pub line: Color,
    pub edge: Color,
    pub edge_in: Color,
    pub rim: Color,
    pub shadow: Color,
    pub shadow_soft: Color,
    pub hover: Color,
    pub track: Color,
    /// Buttons, top to bottom.
    pub button: [Color; 2],
    /// The user's accent, light top and deep base, and what is drawn on it.
    pub accent: [Color; 2],
    pub on_accent: Color,
    /// The accent as text and links: the base on light, the top on dark.
    pub accent_text: Color,
    pub danger: [Color; 2],
    pub success: Color,
    pub warning: Color,
    pub scrim: Color,
}

/// `top` laid over `base` (opaque) as it shows.
pub(crate) fn over(top: Color, base: Color) -> Color {
    base.mix(top.with_alpha(1.0), top.a).with_alpha(1.0)
}

impl Colors {
    pub fn new(theme: &Theme, mode: Mode) -> Self {
        let p = theme.palette(mode);
        let a = &theme.accent;
        let dark = mode == Mode::Dark;
        let bg = p.sheet;
        let view = if dark { over(p.tile_top, bg) } else { over(p.tile_strong_top, bg) };
        Self {
            dark,
            bg,
            fg: p.text,
            fg2: p.text_secondary,
            view,
            popover: if dark { over(p.tile_strong_bottom, bg) } else { over(p.tile_strong_top, bg) },
            field: over(p.track, view),
            line: p.line,
            edge: p.edge,
            edge_in: p.edge_in,
            rim: p.rim,
            shadow: p.shadow,
            shadow_soft: p.shadow_soft,
            hover: p.hover,
            track: p.track,
            button: [over(p.tile_strong_top, bg), over(p.tile_strong_bottom, bg)],
            accent: a.chosen,
            on_accent: a.on_accent,
            accent_text: if dark { a.chosen[0] } else { a.chosen[1] },
            danger: a.danger_soft,
            success: a.success,
            warning: a.warning,
            scrim: p.scrim,
        }
    }
}

/// A colour as CSS: `#rrggbb` when opaque, else `rgba(r, g, b, a)`.
pub(crate) fn css(c: Color) -> String {
    let [r, g, b, _] = c.to_rgba8();
    if c.a >= 0.999 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r}, {g}, {b}, {:.3})", c.a.clamp(0.0, 1.0))
    }
}

/// A top-to-bottom gradient as a CSS image.
pub(crate) fn gradient([top, bottom]: [Color; 2]) -> String {
    format!("linear-gradient(to bottom, {}, {})", css(top), css(bottom))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_written_as_css_reads_them() {
        assert_eq!(css(Color::hex(0x4B5DDF)), "#4b5ddf");
        assert_eq!(css(Color::rgba(0.0, 0.0, 0.0, 0.5)), "rgba(0, 0, 0, 0.500)");
        assert_eq!(gradient([Color::WHITE, Color::hex(0x000000)]), "linear-gradient(to bottom, #ffffff, #000000)");
    }

    #[test]
    fn glass_shows_as_the_colour_it_makes_over_the_sheet() {
        let white_half = Color::rgba(1.0, 1.0, 1.0, 0.5);
        assert_eq!(over(white_half, Color::hex(0x000000)).to_rgba8(), [128, 128, 128, 255]);
        assert_eq!(over(Color::hex(0x123456), Color::WHITE).to_rgba8(), [0x12, 0x34, 0x56, 255]);
    }
}
