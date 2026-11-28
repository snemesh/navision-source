// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Prims to GPU elements: one implementation for the compositor's chrome
//! and for the windows of NovaOS's apps.

use crate::{cache::Lru, snap_rect, Ahead, Hollow, IconRasterizer, OrbRasterizer, Painter, Sharp, TextRasterizer, TextureElement};
use nova_anim::RectF;
use nova_paint::{BackdropStyle, Prim, ShadowStyle};
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{
                memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
                Kind,
            },
            gles::{element::PixelShaderElement, ffi, GlesError, GlesRenderer},
        },
    },
    utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform},
};

/// Fills a slot for other programs' surfaces (see [`Canvas::draw`]).
pub type SlotFn<'a, E> = dyn FnMut(&mut GlesRenderer, &mut Painter, &Prim, &mut Vec<E>) + 'a;

/// Renderer-bound resources that draw prims: shapes, text, icons and the
/// voice orb, each with its caches.
pub struct Canvas {
    pub painter: Painter,
    pub text: TextRasterizer,
    pub icons: IconRasterizer,
    pub orb: OrbRasterizer,
    /// Textures of the apps' bitmaps by [`nova_paint::Bitmap::id`]; `None`: the GPU
    /// would not take it, not tried again while it is drawn.
    bitmaps: Lru<u64, Option<MemoryRenderBuffer>>,
    /// The GPU's largest texture, a side in pixels.
    max_px: u32,
    /// The shadows of one shape, gathered anew for each (kept to spare an
    /// allocation per shape and frame).
    drops: Vec<ShadowStyle>,
}

/// A bitmap nobody drew for this many frames lets go of its texture.
const BITMAP_FRAMES: u64 = 120;
/// Bitmaps kept besides what the current frame draws, their pixels
/// counted twice (in memory and on the GPU). The apps' pictures are
/// thumbnails, file icons and screenshots: a 4K screenshot is 32 MiB a
/// copy, so this keeps one put away besides the small ones.
const BITMAP_BYTES: usize = 96 << 20;
/// The largest texture when the driver does not say: what GLES 3 promises.
const FALLBACK_MAX_PX: u32 = 2048;

impl Canvas {
    /// Compiles the shaders on `renderer`; text is set in the theme's
    /// `ui` and `mono` font families.
    pub fn new(renderer: &mut GlesRenderer, ui_family: &str, mono_family: &str) -> Result<Self, GlesError> {
        Self::from_ahead(renderer, Ahead::new(ui_family, mono_family))
    }

    /// Compiles the shaders on `renderer`; text and icons are those
    /// `ahead` laid out and rasterized before there was a GPU.
    pub fn from_ahead(renderer: &mut GlesRenderer, ahead: Ahead) -> Result<Self, GlesError> {
        let max_px = max_texture_px(renderer);
        let Ahead { text, mut icons } = ahead;
        icons.set_max_px(max_px);
        Ok(Self {
            painter: Painter::new(renderer)?,
            text,
            icons,
            orb: OrbRasterizer::default(),
            bitmaps: Lru::new(BITMAP_BYTES, BITMAP_FRAMES),
            max_px,
            drops: Vec::new(),
        })
    }

    /// Call once per rendered frame: caches drop what nobody drew lately.
    pub fn end_frame(&mut self) {
        self.painter.end_frame();
        self.text.end_frame();
        self.icons.end_frame();
        self.bitmaps.end_frame();
    }

    /// Append the elements of `prims` to `out`, back to front like the
    /// prims. The slots for other programs' surfaces, [`Prim::Content`]
    /// (a window) and [`Prim::Layers`], are the compositor's to fill, and
    /// [`Prim::Backdrop`] is for whoever can draw what is under it again
    /// (an app's window, with [`crate::Backdrop`]): `slot` gets them, with
    /// the elements so far. Returns where in `out` each [`Prim::Clip`]
    /// began and its rect: the caller cuts those elements to it
    /// ([`crate::Scissor`]).
    pub fn draw<E>(
        &mut self,
        renderer: &mut GlesRenderer,
        prims: &[Prim],
        scale: f64,
        out: &mut Vec<E>,
        slot: &mut SlotFn<'_, E>,
    ) -> Vec<(usize, Option<RectF>)>
    where
        E: From<PixelShaderElement>
            + From<Hollow<PixelShaderElement>>
            + From<TextureElement>
            + From<MemoryRenderBufferRenderElement<GlesRenderer>>
            + From<Sharp<TextureElement>>
            + From<Sharp<MemoryRenderBufferRenderElement<GlesRenderer>>>,
    {
        let mut i = 0;
        let mut clips = Vec::new();
        // What [`Prim::Opacity`] set; nothing is drawn of what it hides.
        let mut alpha = 1.0f32;
        let mut blur = 0.0;
        let mut text_clip = None;
        // Which string of the scene this is: what a clipped or blurred string's
        // element is named by. Not the prim's index: a highlight drawn before
        // a row would give every row after it a new element, which is damage.
        let mut nth_text = 0;
        let faded = |a: f32| (a < 1.0).then_some(a);
        while i < prims.len() {
            let prim = &prims[i];
            i += 1;
            if let Prim::TextEffect { blur: value } = prim {
                blur = nova_paint::text_effect::blur(*value);
                continue;
            }
            if let Prim::Opacity(a) = prim {
                alpha = a.clamp(0.0, 1.0);
                continue;
            }
            if let Prim::Clip(clip) = prim {
                text_clip = *clip;
                clips.push((out.len(), *clip));
                continue;
            }
            if alpha <= 0.0 && !matches!(prim, Prim::Content { .. } | Prim::Layers(_)) {
                continue;
            }
            match prim {
                Prim::Shadow { id, frame, style } => {
                    // Consecutive shadows of one shape are baked together.
                    let group = Prim::shadow_group(id);
                    self.drops.clear();
                    self.drops.push(*style);
                    while let Some(Prim::Shadow { id: next, frame: f2, style: s2 }) = prims.get(i) {
                        if Prim::shadow_group(next) != group || f2 != frame || s2.radius != style.radius {
                            break;
                        }
                        self.drops.push(*s2);
                        i += 1;
                    }
                    // Prims run bottom to top; the painter wants CSS order (top first).
                    self.drops.reverse();
                    let elems = self.painter.shadows(renderer, id, *frame, style.radius, &self.drops, scale, alpha);
                    out.extend(elems.into_iter().map(Into::into));
                }
                Prim::Orb { rect, view } => {
                    let px = OrbRasterizer::pixel_size((rect.w * scale as f32).round().max(1.0) as u32);
                    let Some(buffer) = self.orb.image(*view, px) else { continue };
                    let at = Point::<f64, Logical>::from((rect.x as f64, rect.y as f64)).to_physical(scale);
                    let size = (rect.w.round() as i32, rect.h.round() as i32).into();
                    match MemoryRenderBufferRenderElement::from_buffer(renderer, at, &buffer, Some(view.opacity * alpha), Some(full_src((px as i32, px as i32))), Some(size), Kind::Unspecified) {
                        Ok(e) => out.push(e.into()),
                        Err(err) => tracing::warn!(?err, "orb upload failed"),
                    }
                }
                Prim::Bitmap { rect, bitmap, src } => {
                    let buf = match self.bitmaps.get(&bitmap.id()) {
                        Some(Some(buf)) => buf,
                        Some(None) => continue,
                        None if bitmap.width.max(bitmap.height) > self.max_px => {
                            tracing::warn!(w = bitmap.width, h = bitmap.height, max_px = self.max_px, "a bitmap bigger than the GPU's largest texture: not drawn");
                            self.bitmaps.insert(bitmap.id(), None, 0);
                            continue;
                        }
                        None => {
                            let size = (bitmap.width as i32, bitmap.height as i32);
                            let buf = MemoryRenderBuffer::from_slice(&bitmap.rgba, Fourcc::Abgr8888, size, 1, Transform::Normal, None);
                            self.bitmaps.insert(bitmap.id(), Some(buf), bitmap.rgba.len() * 2).as_mut().expect("just made")
                        }
                    };
                    // Whole physical pixels: a picture made for `rect` at this
                    // scale is drawn 1:1.
                    let dst = snap_rect(*rect, scale);
                    let size: Size<i32, Logical> = (rect.w.round() as i32, rect.h.round() as i32).into();
                    let src = src.map_or_else(|| full_src((bitmap.width as i32, bitmap.height as i32)), |s| Rectangle::new((s.x as f64, s.y as f64).into(), (s.w as f64, s.h as f64).into()));
                    match MemoryRenderBufferRenderElement::from_buffer(renderer, at(dst), buf, faded(alpha), Some(src), Some(size), Kind::Unspecified) {
                        Ok(e) => out.push(Sharp::new(e, dst).into()),
                        Err(err) => {
                            tracing::warn!(?err, "bitmap upload failed: not drawn while it is asked for");
                            self.bitmaps.insert(bitmap.id(), None, 0);
                        }
                    }
                }
                Prim::Plate { id, rect, style } => {
                    let plate = self.painter.plate(id, *rect, style, scale, alpha);
                    // Its middle is the glass's veil; a faded plate is
                    // drawn whole, as the glass under it has no veil then.
                    match crate::hollow::middle(*rect, style.hollow, scale).filter(|_| alpha >= 1.0) {
                        Some(hole) => out.push(Hollow::new(plate, hole, Scale::from(scale)).into()),
                        None => out.push(plate.into()),
                    }
                }
                Prim::Wallpaper { id, rect, radius, look } => out.extend(self.painter.wallpaper_preview(renderer, id, *rect, *radius, look, scale, alpha).map(Into::into)),
                // Glass fades with what it belongs to.
                Prim::Backdrop { id, rect, style } if alpha < 1.0 => {
                    let faded = Prim::Backdrop { id: id.clone(), rect: *rect, style: BackdropStyle { alpha: style.alpha * alpha, ..*style } };
                    slot(renderer, &mut self.painter, &faded, out)
                }
                Prim::Content { .. } | Prim::Layers(_) | Prim::Backdrop { .. } => slot(renderer, &mut self.painter, prim, out),
                Prim::Opacity(_) | Prim::TextEffect { .. } | Prim::Clip(_) => {}
                Prim::Text { pos, text, style } => {
                    out.extend(self.text.element_span(renderer, *pos, text, style, scale, alpha, blur, nth_text, text_clip).map(Into::into));
                    nth_text += 1;
                }
                Prim::Icon { rect, icon, color } => {
                    let px = self.icons.px(rect.w, scale);
                    let Some(buf) = self.icons.image(*icon, px, *color) else { continue };
                    let size: Size<i32, Logical> = (rect.w.round() as i32, rect.h.round() as i32).into();
                    // The icon's own pixels at a whole pixel.
                    let dst = snap_rect(*rect, scale);
                    let full = full_src((px as i32, px as i32));
                    match MemoryRenderBufferRenderElement::from_buffer(renderer, at(dst), &buf, faded(alpha), Some(full), Some(size), Kind::Unspecified) {
                        Ok(e) => out.push(Sharp::new(e, dst).into()),
                        Err(err) => {
                            tracing::warn!(?err, ?icon, px, "icon upload failed: not drawn while it is asked for");
                            self.icons.failed(*icon, px, *color);
                        }
                    }
                }
            }
        }
        clips
    }
}

/// The side of the largest texture `renderer` takes.
fn max_texture_px(renderer: &mut GlesRenderer) -> u32 {
    renderer
        .with_context(|gl| {
            let mut v = 0;
            // SAFETY: a plain query into a local, on the renderer's current context.
            unsafe { gl.GetIntegerv(ffi::MAX_TEXTURE_SIZE, &mut v) };
            v
        })
        .ok()
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| *v > 0)
        .unwrap_or(FALLBACK_MAX_PX)
}

/// Where an element placed at `dst` starts, for its constructor.
fn at(dst: Rectangle<i32, Physical>) -> Point<f64, Physical> {
    (dst.loc.x as f64, dst.loc.y as f64).into()
}

/// Source rectangle covering a whole texture rasterized at physical resolution
/// (buffer scale 1). Without it Smithay samples only `size` pixels, which at
/// output scale 2 is the top-left quarter of the texture.
pub fn full_src((w, h): (i32, i32)) -> Rectangle<f64, Logical> {
    Rectangle::from_size((w as f64, h as f64).into())
}
