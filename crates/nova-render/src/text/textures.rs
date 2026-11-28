// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Strings as GPU textures of white glyphs, coloured as they are drawn by
//! a texture shader ([`INK`]): a colour easing in (a new accent, light to
//! dark) draws the same texture every frame instead of rasterizing the
//! string anew. A string with glyphs of their own colours (an emoji) is
//! rasterized in the colour it is drawn in, as before.
//!
//! Kept within [`TEXT_BYTES`] and cut to the GPU's largest texture; what
//! the GPU would not take is remembered, not tried again every frame.

use super::{Shape, TextRasterizer};
use crate::{cache::Lru, full_src, texel_rect, Sharp, TextureElement};
use hashbrown::Equivalent;
use nova_paint::TextStyle;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{Id, Kind},
            gles::{ffi, GlesRenderer, GlesTexProgram, GlesTexture, UniformName, UniformType},
            ContextId, ImportMem, Renderer,
        },
    },
    utils::{Logical, Physical, Point, Size, Transform},
};

/// Text textures kept besides what the current frame draws, which is
/// always kept. A 4K screen tiled edge to edge with text takes about
/// 32 MiB of them; twice that keeps a page just left (another section of
/// Settings, a list scrolled away) to come back to without rasterizing
/// it again, and bounds the strings of a long session.
const TEXT_BYTES: usize = 64 << 20;
/// What no frame drew for this many frames (10 s at 60 Hz) goes anyway.
const EVICT_AFTER_FRAMES: u64 = 600;
/// What an entry costs besides its texture and its text: the slot itself.
const ENTRY_BYTES: usize = 64;
/// Colours of one string kept with an element id each. Every colour has
/// its own id, so the damage tracker redraws a string whose colour
/// changed; a string seldom shows in more than a couple at once.
const INKS: usize = 4;
/// The largest texture when the driver does not say: what GLES 3 promises.
const FALLBACK_MAX_PX: i32 = 2048;

/// Premultiplied `ink` times the texture's coverage: white glyphs in any
/// colour, at the element's alpha.
const INK: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
#if defined(DEBUG_FLAGS)
uniform float tint;
#endif
uniform vec4 ink;

void main() {
    float coverage = texture2D(tex, v_coords).a;
#if defined(NO_ALPHA)
    coverage = 1.0;
#endif
    gl_FragColor = ink * (coverage * alpha);
#if defined(DEBUG_FLAGS)
    if (tint == 1.0) gl_FragColor = vec4(0.0, 0.2, 0.0, 0.2) + gl_FragColor * 0.8;
#endif
}
"#;

/// What a string's texture depends on besides its text.
#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Look {
    shape: Shape,
    scale: u32,
    /// The colour it is rasterized in (RGBA8), `None` for white glyphs.
    paint: Option<[u8; 4]>,
}

#[derive(Hash, PartialEq, Eq)]
struct Key {
    text: String,
    look: Look,
}

/// A [`Key`] by `&str`: hashes as the key does, so a hit allocates nothing.
#[derive(Hash)]
struct Find<'a> {
    text: &'a str,
    look: Look,
}

impl Equivalent<Key> for Find<'_> {
    fn equivalent(&self, key: &Key) -> bool {
        self.look == key.look && self.text == key.text
    }
}

enum Made {
    /// White glyphs, drawn in any colour.
    Mask(Image),
    /// In its key's colour.
    Painted(Image),
    /// Some glyph has colours of its own: rasterized per colour.
    OwnColours,
    /// The GPU would not take it; not tried again while frames ask for it.
    Failed,
}

struct Image {
    texture: GlesTexture,
    context: ContextId<GlesTexture>,
    px: (i32, i32),
    inks: Inks,
}

/// The colours a texture was drawn in lately (RGBA8) and their element ids.
#[derive(Default)]
struct Inks(Vec<([u8; 4], Id)>);

impl Inks {
    /// The element id for drawing in `color`.
    fn id(&mut self, color: [u8; 4]) -> Id {
        if let Some((_, id)) = self.0.iter().find(|(c, _)| *c == color) {
            return id.clone();
        }
        if self.0.len() >= INKS {
            self.0.remove(0);
        }
        let id = Id::new();
        self.0.push((color, id.clone()));
        id
    }
}

/// What the renderer gives text: the ink shader and how big a texture may be.
struct Gpu {
    context: ContextId<GlesTexture>,
    /// `None` when it did not compile: every string is then rasterized in its colour.
    ink: Option<GlesTexProgram>,
    max_px: i32,
}

pub(super) struct Textures {
    cache: Lru<Key, Made>,
    gpu: Option<Gpu>,
    /// White-glyph rasters made before there was a GPU ([`TextRasterizer::raster_ahead`]):
    /// the first frame uploads them instead of rasterizing. Only that frame's
    /// strings, and gone with it.
    ahead: hashbrown::HashMap<Key, super::Raster>,
}

impl Default for Textures {
    fn default() -> Self {
        Self { cache: Lru::new(TEXT_BYTES, EVICT_AFTER_FRAMES), gpu: None, ahead: hashbrown::HashMap::new() }
    }
}

impl Textures {
    /// Strings made so far are of fonts no longer used: gone (the shader stays).
    pub(super) fn clear(&mut self) {
        self.cache = Lru::new(TEXT_BYTES, EVICT_AFTER_FRAMES);
        self.ahead = hashbrown::HashMap::new();
    }

    pub(super) fn end_frame(&mut self) {
        self.cache.end_frame();
        // What the frame did not draw is not drawn later either.
        self.ahead = hashbrown::HashMap::new();
    }

    pub(super) fn bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// The ink shader and the largest texture of `renderer`, found out once.
    fn gpu(&mut self, renderer: &mut GlesRenderer) -> (Option<GlesTexProgram>, i32) {
        let context = renderer.context_id();
        if self.gpu.as_ref().is_none_or(|g| g.context != context) {
            let ink = renderer
                .compile_custom_texture_shader(INK, &[UniformName::new("ink", UniformType::_4f)])
                .inspect_err(|err| tracing::warn!(?err, "text ink shader: strings are rasterized in their colours"))
                .ok();
            let max_px = renderer
                .with_context(|gl| {
                    let mut v = 0;
                    // SAFETY: a plain query into a local, on the renderer's current context.
                    unsafe { gl.GetIntegerv(ffi::MAX_TEXTURE_SIZE, &mut v) };
                    v
                })
                .ok()
                .filter(|v| *v > 0)
                .unwrap_or(FALLBACK_MAX_PX);
            self.gpu = Some(Gpu { context, ink, max_px });
        }
        let gpu = self.gpu.as_ref().expect("set above");
        (gpu.ink.clone(), gpu.max_px)
    }
}

impl TextRasterizer {
    /// Rasterize `text` now, on the CPU, for the frame that will draw it
    /// once there is a GPU ([`crate::Ahead`]): white glyphs, as most strings
    /// are drawn. A string with glyphs of their own colours is left to that frame.
    pub fn raster_ahead(&mut self, text: &str, style: &TextStyle, scale: f64) {
        let look = Look { shape: Shape::of(style), scale: (scale * 100.0) as u32, paint: None };
        if self.textures.ahead.contains_key(&Find { text, look }) {
            return;
        }
        // The GPU's limit is not known yet: a string that might be past it
        // is left to the frame, which cuts it to the limit.
        if (self.measure(text, style) as f64 * scale).ceil() as i32 + 2 > FALLBACK_MAX_PX {
            return;
        }
        let raster = self.rasterize(text, style, scale, None, FALLBACK_MAX_PX);
        if !raster.own_colours {
            self.textures.ahead.insert(Key { text: text.to_owned(), look }, raster);
        }
    }

    /// `text` drawn at `pos` (logical, top left) at `alpha`, rasterized for
    /// `renderer` once and kept as long as frames draw it, in whatever
    /// colour. Its texture is drawn 1:1, at the whole physical pixel
    /// nearest to `pos`. `None` when the GPU would not take it (said once).
    /// `blur` is a post-raster Gaussian effect over the same cached run:
    /// zero draws the run as it is; it is not part of a shape key.
    #[allow(clippy::too_many_arguments)] // text placement plus independent effect state
    pub fn element_effect(&mut self, renderer: &mut GlesRenderer, pos: (f32, f32), text: &str,
        style: &TextStyle, scale: f64, alpha: f32, blur: f32) -> Option<Sharp<TextureElement>>
    {
        self.element_span(renderer, pos, text, style, scale, alpha, blur, 0, None)
    }

    #[allow(clippy::too_many_arguments)] // run placement and the independent draw's state
    pub(crate) fn element_span(&mut self, renderer: &mut GlesRenderer, pos: (f32, f32), text: &str,
        style: &TextStyle, scale: f64, alpha: f32, blur: f32, slot: usize, clip: Option<nova_anim::RectF>)
        -> Option<Sharp<TextureElement>>
    {
        let (ink, max_px) = self.textures.gpu(renderer);
        let context = renderer.context_id();
        let color = style.color.to_rgba8();
        let mut look = Look { shape: Shape::of(style), scale: (scale * 100.0) as u32, paint: None };
        let (sigma, pad) = nova_paint::text_effect::support(blur, scale);
        let fog = &mut self.fog;
        let instances = &mut self.instances;
        let mut place = |renderer: &mut GlesRenderer, img: &mut Image, ink: Option<GlesTexProgram>| {
            let mut id = img.inks.id(color);
            let mut texture = img.texture.clone();
            let mut px = img.px;
            let mut dst = texel_rect(pos, px, scale);
            if sigma > 0.0 && px.0 <= max_px.saturating_sub(2 * pad) && px.1 <= max_px.saturating_sub(2 * pad) {
                // Only the clipped span's columns (padded origin), whole pixels out.
                let cols = clip.map(|c| {
                    let left = dst.loc.x - pad;
                    (((c.x as f64 * scale).floor() as i32) - left, (((c.x + c.w) as f64 * scale).ceil() as i32) - left)
                });
                if let Some((blurred, size, effect_id, first)) = fog.texture(renderer, &texture, px, sigma, pad, color, cols) {
                    texture = blurred;
                    px = size;
                    // Colour still gets its own id on a blurred mask.
                    id = effect_id;
                    dst.loc.x -= pad - first;
                    dst.loc.y -= pad;
                    dst.size = px.into();
                }
            }
            if sigma > 0.0 || clip.is_some() {
                id = instances.id(id, slot, clip, alpha);
            }
            let at = Point::<f64, Physical>::from((dst.loc.x as f64, dst.loc.y as f64));
            let size: Size<i32, Logical> = ((px.0 as f32 / scale as f32).round() as i32, (px.1 as f32 / scale as f32).round() as i32).into();
            let inner = TextureElement::from_static_texture(id, img.context.clone(), at, texture, 1, Transform::Normal,
                (alpha < 1.0).then_some(alpha), Some(full_src(px)), Some(size), None, Kind::Unspecified);
            match ink {
                // The colour as the 8-bit one a painted string would have.
                Some(program) => Sharp::inked(inner, dst, program, premultiplied(color)),
                None => Sharp::new(inner, dst),
            }
        };
        if let Some(ink) = ink {
            match self.textures.cache.get(&Find { text, look }) {
                Some(Made::Mask(img)) if img.context == context => return Some(place(renderer, img, Some(ink))),
                Some(Made::Failed) => return None,
                Some(Made::OwnColours) => {}
                _ => {
                    let early = self.textures.ahead.remove(&Find { text, look }).filter(|r| r.size.0 <= max_px && r.size.1 <= max_px);
                    let raster = early.unwrap_or_else(|| self.shaper.rasterize(text, style, scale, None, max_px));
                    let key = Key { text: text.to_owned(), look };
                    if !raster.own_colours {
                        let made = upload(renderer, &raster, text).map_or(Made::Failed, Made::Mask);
                        let bytes = cost(text, &raster, &made);
                        return match self.textures.cache.insert(key, made, bytes) {
                            Made::Mask(img) => Some(place(renderer, img, Some(ink))),
                            _ => None,
                        };
                    }
                    self.textures.cache.insert(key, Made::OwnColours, text.len() + ENTRY_BYTES);
                }
            }
        }
        look.paint = Some(color);
        match self.textures.cache.get(&Find { text, look }) {
            Some(Made::Painted(img)) if img.context == context => return Some(place(renderer, img, None)),
            Some(Made::Failed) => return None,
            _ => {}
        }
        let raster = self.shaper.rasterize(text, style, scale, Some(color), max_px);
        let made = upload(renderer, &raster, text).map_or(Made::Failed, Made::Painted);
        let bytes = cost(text, &raster, &made);
        match self.textures.cache.insert(Key { text: text.to_owned(), look }, made, bytes) {
            Made::Painted(img) => Some(place(renderer, img, None)),
            _ => None,
        }
    }
}

/// `raster` as a texture of `renderer`; a failure is said here, once per string.
fn upload(renderer: &mut GlesRenderer, raster: &super::Raster, text: &str) -> Option<Image> {
    let (w, h) = raster.size;
    match renderer.import_memory(&raster.px, Fourcc::Abgr8888, (w, h).into(), false) {
        Ok(texture) => Some(Image { texture, context: renderer.context_id(), px: (w, h), inks: Inks::default() }),
        Err(err) => {
            tracing::warn!(?err, chars = text.chars().count(), w, h, "text upload failed: not drawn while it is asked for");
            None
        }
    }
}

/// Bytes of an entry: its texture (none for a failure), its text and the slot.
fn cost(text: &str, raster: &super::Raster, made: &Made) -> usize {
    let texture = if matches!(made, Made::Failed) { 0 } else { raster.px.len() };
    texture + text.len() + ENTRY_BYTES
}

fn premultiplied([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    let a = a as f32 / 255.0;
    [r as f32 / 255.0 * a, g as f32 / 255.0 * a, b as f32 / 255.0 * a, a]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::Shape;
    use nova_theme::Color;

    fn look(paint: Option<[u8; 4]>) -> Look {
        let style = TextStyle { size: 13.0, weight: 500, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false };
        Look { shape: Shape::of(&style), scale: 200, paint }
    }

    #[test]
    fn a_string_is_found_by_str_and_its_look() {
        let mut cache: Lru<Key, u8> = Lru::new(1 << 20, 10);
        cache.insert(Key { text: "Wi‑Fi".into(), look: look(None) }, 1, 10);
        cache.insert(Key { text: "Wi‑Fi".into(), look: look(Some([1, 2, 3, 255])) }, 2, 10);
        assert_eq!(cache.get(&Find { text: "Wi‑Fi", look: look(None) }), Some(&mut 1));
        assert_eq!(cache.get(&Find { text: "Wi‑Fi", look: look(Some([1, 2, 3, 255])) }), Some(&mut 2));
        assert_eq!(cache.get(&Find { text: "Wi‑Fi ", look: look(None) }), None);
    }

    #[test]
    fn each_colour_of_a_string_has_its_own_id() {
        let mut inks = Inks::default();
        let (black, red) = (inks.id([0, 0, 0, 255]), inks.id([255, 0, 0, 255]));
        assert_ne!(black, red, "a new colour is damage");
        assert_eq!(inks.id([0, 0, 0, 255]), black, "the same colour, the same element");
        for g in 1..=INKS as u8 {
            inks.id([0, g, 0, 255]);
        }
        assert_eq!(inks.0.len(), INKS, "a few colours at a time");
        assert_ne!(inks.id([255, 0, 0, 255]), red, "a colour long gone comes back as new");
    }

    #[test]
    fn ink_is_the_premultiplied_8_bit_colour() {
        assert_eq!(premultiplied([255, 0, 51, 255]), [1.0, 0.0, 0.2, 1.0]);
        let [r, _, _, a] = premultiplied([255, 255, 255, 51]);
        assert!((r - 0.2).abs() < 1e-6 && (a - 0.2).abs() < 1e-6);
    }
}
