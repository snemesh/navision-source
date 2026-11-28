// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The first frame's CPU work done before there is a GPU: while an app's
//! EGL is still coming up (the driver loads for ~20 ms), its first frame is
//! laid out with these rasterizers and its strings and icons rasterized,
//! so that once the GPU is there the frame only uploads them. The
//! rasterizers then become the [`crate::Canvas`]'s ([`crate::Canvas::from_ahead`]):
//! the widths measured and the pictures made are not made again.

use crate::{IconRasterizer, TextRasterizer};
use nova_paint::Prim;

/// Text and icon rasterizers with no GPU yet.
pub struct Ahead {
    /// What the app lays its frame out with ([`nova_paint::Measure`]).
    pub text: TextRasterizer,
    pub(crate) icons: IconRasterizer,
}

impl Ahead {
    /// Text in the theme's `ui` and `mono` font families.
    pub fn new(ui_family: &str, mono_family: &str) -> Self {
        Self { text: TextRasterizer::new(ui_family, mono_family), icons: IconRasterizer::default() }
    }

    /// Rasterize the strings and icons of `prims` (a frame laid out with
    /// [`Self::text`]) at `scale`, for the frame that draws them first.
    /// Pictures under a zero opacity are skipped, as that frame skips them.
    pub fn prepare(&mut self, prims: &[Prim], scale: f64) {
        let mut hidden = false;
        for prim in prims {
            match prim {
                Prim::Opacity(a) => hidden = *a <= 0.0,
                _ if hidden => {}
                Prim::Text { text, style, .. } => self.text.raster_ahead(text, style, scale),
                Prim::Icon { rect, icon, color } => {
                    let px = self.icons.px(rect.w, scale);
                    let _ = self.icons.image(*icon, px, *color);
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_anim::RectF;
    use nova_paint::{Icon, TextStyle};
    use nova_theme::Color;

    #[test]
    fn the_strings_and_icons_shown_are_made_ahead() {
        let mut ahead = Ahead::new("Inter", "JetBrains Mono");
        let style = TextStyle { size: 13.0, weight: 500, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        let prims = [
            Prim::Text { pos: (0.0, 0.0), text: "Файлы".into(), style },
            Prim::Icon { rect: RectF::new(0.0, 0.0, 16.0, 16.0), icon: Icon::Folder, color: Color::WHITE },
            Prim::Opacity(0.0),
            Prim::Text { pos: (0.0, 0.0), text: "hidden".into(), style },
        ];
        ahead.prepare(&prims, 2.0);
        assert_eq!(ahead.text.made().0, 1, "the string shown is rasterized, the hidden one is not");
        ahead.prepare(&prims, 2.0);
        assert_eq!(ahead.text.made().0, 1, "and only once");
        assert!(ahead.icons.cached(Icon::Folder, 32, Color::WHITE), "the icon at its physical size");
    }

    #[test]
    fn a_string_that_may_be_past_the_gpus_limit_is_left_to_the_frame() {
        let mut ahead = Ahead::new("Inter", "JetBrains Mono");
        let style = TextStyle { size: 13.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        ahead.prepare(&[Prim::Text { pos: (0.0, 0.0), text: "длинная строка ".repeat(200), style }], 2.0);
        assert_eq!(ahead.text.made().0, 0, "the frame rasterizes it, cut to the GPU's limit");
    }
}
