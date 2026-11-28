// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Strings as textures of white glyphs coloured as they are drawn, as
//! nova-render keeps them (`text/textures.rs`): a colour easing in draws the
//! same texture every frame. A string with glyphs of their own colours (an
//! emoji) is rasterized in the colour it is drawn in.

use crate::scene::Raster;
use crate::textures::{upload, Tex, Textures};
use nova_paint::TextStyle;

/// What a string's texture depends on.
#[derive(Hash, PartialEq, Eq, Clone, Debug)]
pub(crate) struct TextKey {
    text: String,
    size: u32,
    weight: u16,
    mono: bool,
    tracking: u32,
    italic: bool,
    scale: u64,
    /// The colour it is rasterized in (RGBA8), `None` for white glyphs.
    paint: Option<[u8; 4]>,
}

impl TextKey {
    fn of(text: &str, style: &TextStyle, scale: f64, paint: Option<[u8; 4]>) -> Self {
        Self {
            text: text.to_owned(),
            size: style.size.to_bits(),
            weight: style.weight,
            mono: style.mono,
            tracking: style.tracking.to_bits(),
            italic: style.italic,
            scale: scale.to_bits(),
            paint,
        }
    }
}

#[derive(Clone)]
pub(crate) enum Made {
    /// White glyphs, drawn in any colour.
    Mask(Tex),
    /// In its key's colour.
    Painted(Tex),
    /// Some glyph has colours of its own: rasterized per colour.
    OwnColours,
    /// The GPU would not take it; not tried again while frames ask for it.
    Failed,
}

/// Text textures kept besides what the current frame draws. A 4K screen
/// tiled edge to edge with text takes about 32 MiB of them; twice that
/// keeps a page just left (another section of Settings, a list scrolled
/// away) to come back to without rasterizing it again (as nova-render).
pub(crate) const TEXT_BYTES: usize = 64 << 20;
/// What no frame drew for this many frames goes anyway (10 s at 60 Hz).
pub(crate) const TEXT_FRAMES: u64 = 600;
/// What an entry costs besides its texture and text: the slot itself.
const ENTRY_BYTES: usize = 64;

pub(crate) type Texts = Textures<TextKey, Made>;

/// The texture of `text` and the ink to draw it in (premultiplied; `None`:
/// in its own colours); `None` when it cannot be drawn.
pub(crate) fn texture(
    texts: &mut Texts,
    raster: &mut dyn Raster,
    gpu: (&wgpu::Device, &wgpu::Queue, &crate::gpu::Pipelines),
    text: &str,
    style: &TextStyle,
    scale: f64,
) -> Option<(Tex, Option<[f32; 4]>)> {
    let (device, queue, pipelines) = gpu;
    let max_px = device.limits().max_texture_dimension_2d;
    let color = style.color.to_rgba8();
    let mask = TextKey::of(text, style, scale, None);
    match texts.get(&mask) {
        Some(Made::Mask(tex)) => return Some((tex, Some(ink(color)))),
        Some(Made::Failed) => return None,
        Some(Made::OwnColours) => {}
        Some(Made::Painted(_)) | None => {
            let px = raster.text(text, style, scale, None, max_px);
            if !px.own_colours {
                let tex = upload(device, queue, pipelines, &px.pixels.rgba, px.pixels.size, "nova text");
                let bytes = tex.as_ref().map_or(0, |_| px.pixels.rgba.len()) + text.len() + ENTRY_BYTES;
                let made = tex.clone().map_or(Made::Failed, Made::Mask);
                texts.insert(mask, made, bytes);
                return tex.map(|t| (t, Some(ink(color))));
            }
            texts.insert(mask, Made::OwnColours, text.len() + ENTRY_BYTES);
        }
    }
    let painted = TextKey::of(text, style, scale, Some(color));
    match texts.get(&painted) {
        Some(Made::Painted(tex)) => return Some((tex, None)),
        Some(Made::Failed) => return None,
        _ => {}
    }
    let px = raster.text(text, style, scale, Some(color), max_px);
    let tex = upload(device, queue, pipelines, &px.pixels.rgba, px.pixels.size, "nova text");
    let bytes = tex.as_ref().map_or(0, |_| px.pixels.rgba.len()) + text.len() + ENTRY_BYTES;
    texts.insert(painted, tex.clone().map_or(Made::Failed, Made::Painted), bytes);
    tex.map(|t| (t, None))
}

/// The ink of white glyphs: the 8-bit colour a painted string would have, premultiplied.
fn ink([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    let a = f32::from(a) / 255.0;
    [f32::from(r) / 255.0 * a, f32::from(g) / 255.0 * a, f32::from(b) / 255.0 * a, a]
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_theme::Color;

    #[test]
    fn another_colour_is_the_same_white_glyphs() {
        let style = |c| TextStyle { size: 13.0, weight: 500, color: c, mono: false, read: 0, tracking: 0.0, italic: false };
        let a = TextKey::of("Файлы", &style(Color::WHITE), 2.0, None);
        let b = TextKey::of("Файлы", &style(Color::rgba(0.0, 0.0, 0.0, 1.0)), 2.0, None);
        assert_eq!(a, b, "the colour is the ink's, not the texture's");
        assert_ne!(a, TextKey::of("Файлы", &style(Color::WHITE), 1.0, None), "another scale is another texture");
        assert_eq!(ink([255, 0, 0, 128]), [128.0 / 255.0, 0.0, 0.0, 128.0 / 255.0]);
    }
}
