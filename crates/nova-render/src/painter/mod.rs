// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shapes of the shell drawn by shaders: plates, shadows baked into
//! slices, clipped window content, and the wallpaper ([`wallpaper`]); each
//! kept by a stable id, so an unchanged one is only copied. Client surfaces
//! drawn rounded or darkened: [`surface`]; a frame with a circle cut out of
//! it as a new theme opens: [`reveal`].

mod circle;
pub use circle::CircleSide;
mod reveal;
mod slices;
mod surface;
mod wallpaper;

use crate::{cache::Lru, shaders, Clipped, Sharp};
use nova_anim::RectF;
use nova_paint::{PlateStyle, ShadowStyle, WallpaperLook};
use wallpaper::{Star, Wallpaper, WALLPAPER_HILLS};
use nova_theme::Color;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            element::{texture::TextureRenderElement, Element, Id, Kind},
            gles::{element::PixelShaderElement, GlesError, GlesFrame, GlesPixelProgram, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType},
            Bind, Color32F, Frame, Offscreen, Renderer, Texture,
        },
    },
    utils::{Buffer, Logical, Physical, Point, Rectangle, Scale, Size, Transform},
};
use std::rc::Rc;

struct Programs {
    star: GlesPixelProgram,
    plate: GlesPixelProgram,
    shadow: GlesPixelProgram,
    /// The wallpaper's, made when a wallpaper is first drawn: an app's
    /// window never draws one, and its start does not wait for them.
    wall: Option<WallPrograms>,
    clip: GlesTexProgram,
    round: GlesTexProgram,
    shade: GlesTexProgram,
    reveal: GlesTexProgram,
    circle: GlesTexProgram,
}

/// The wallpaper's programs ([`Painter::wall_programs`]).
#[derive(Clone)]
struct WallPrograms {
    still: GlesPixelProgram,
    satin: GlesPixelProgram,
    finish: GlesTexProgram,
    /// The satin's miniature.
    preview: GlesPixelProgram,
    /// The hills, the wallpaper and its miniature alike.
    hills: GlesPixelProgram,
}

impl WallPrograms {
    fn compile(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        use UniformType::*;
        let n = UniformName::new;
        let still = renderer.compile_custom_pixel_shader(
            shaders::pixel(shaders::WALLPAPER_STILL),
            &[n("px_scale", _1f), n("base", _4f), n("c0", _4f), n("c1", _4f), n("c2", _4f)],
        )?;
        let satin = renderer.compile_custom_pixel_shader(
            shaders::pixel(shaders::WALLPAPER_SATIN),
            &[n("px_scale", _1f), n("px_size", _2f), n("c0", _4f), n("c1", _4f), n("c2", _4f), n("c3", _4f), n("c4", _4f), n("time", _1f), n("dark", _1f)],
        )?;
        let finish = renderer.compile_custom_texture_shader(shaders::WALLPAPER_FINISH, &[n("satin", _1i), n("px_size", _2f)])?;
        let preview = renderer.compile_custom_pixel_shader(
            shaders::pixel(shaders::WALLPAPER_PREVIEW),
            &[
                n("px_scale", _1f),
                n("px_size", _2f),
                n("c0", _4f),
                n("c1", _4f),
                n("c2", _4f),
                n("c3", _4f),
                n("c4", _4f),
                n("dark", _1f),
                n("radius", _1f),
            ],
        )?;
        let hills = renderer.compile_custom_pixel_shader(
            shaders::pixel(WALLPAPER_HILLS),
            &[n("px_scale", _1f), n("px_size", _2f), n("c0", _4f), n("c1", _4f), n("c2", _4f), n("c3", _4f), n("c4", _4f), n("dark", _1f), n("radius", _1f)],
        )?;
        Ok(Self { still, satin, finish, preview, hills })
    }
}

struct Cached {
    elem: PixelShaderElement,
    area: Rectangle<i32, Logical>,
    sig: Vec<f32>,
    /// The element's own opacity, fixed when it is made.
    alpha: f32,
}

/// A shader result kept in a texture: drawn once, then only copied.
struct Baked {
    texture: GlesTexture,
    sig: Box<[f32]>,
    /// One id per slice, renewed on every bake so the damage tracker sees it.
    ids: Rc<[Id]>,
    /// Made of its `sig` alone, so another key with the same `sig` may
    /// share it ([`Painter::baked`]).
    shared: bool,
}

pub type TextureElement = TextureRenderElement<GlesTexture>;

/// Stars laid out for one screen size, and that size.
type StarField = ((f32, f32), Rc<[Star]>);

/// Owns compiled programs and a cache of shader elements keyed by a stable id
/// ("win-12-frame", "dock"…).
pub struct Painter {
    programs: Programs,
    cache: Lru<String, Cached>,
    baked: Lru<String, Baked>,
    wall: Wallpaper,
    /// Star dust of the current screen size; it depends on nothing else.
    field: Option<StarField>,
    /// A shadow group's signature is built here ([`Self::shadows`]).
    sig: Vec<f32>,
}

/// What an element costs besides its own struct, id and signature: its
/// uniforms and the GPU side of it.
const ELEMENT_OVERHEAD: usize = 512;

/// What no frame drew for this many frames (4 s at 60 Hz) goes.
const EVICT_AFTER_FRAMES: u64 = 240;
/// Shader elements kept besides what the current frame draws: each is a
/// handful of uniforms (about 1 KiB with its id), and a desktop draws a
/// few hundred, so this bounds thousands of ids that come and go (rows,
/// toasts) without ever touching a frame's own.
const ELEMENT_BYTES: usize = 4 << 20;
/// Baked shadows and wallpaper previews kept besides what the current
/// frame draws. A window's shadow corners at 4K are a few hundred KiB; a
/// preview of the wallpaper in Settings about 1 MiB: this keeps the
/// shadows of a few dozen windows and panels just closed.
const BAKED_BYTES: usize = 48 << 20;

/// `values` as a signature of exactly `N` of them, on the stack: built on
/// every frame for every shape, it allocates nothing.
fn sig<const N: usize>(values: impl IntoIterator<Item = f32>) -> [f32; N] {
    let mut values = values.into_iter();
    let out = std::array::from_fn(|_| values.next().expect("fewer values than the signature has"));
    debug_assert!(values.next().is_none(), "more values than the signature has");
    out
}

fn u4(name: &'static str, c: [f32; 4]) -> Uniform<'static> {
    Uniform::new(name, (c[0], c[1], c[2], c[3]))
}

impl Painter {
    pub fn new(renderer: &mut GlesRenderer) -> Result<Self, GlesError> {
        use UniformType::*;
        let n = UniformName::new;
        let plate = renderer.compile_custom_pixel_shader(
            shaders::pixel(shaders::PLATE),
            &[
                n("px_scale", _1f),
                n("radius", _1f),
                n("fill_top", _4f),
                n("fill_bottom", _4f),
                n("across", _1f),
                n("rim", _4f),
                n("edge_in", _4f),
                n("ring", _4f),
                n("sheen", _4f),
                n("shade", _4f),
                n("rim_w", _1f),
                n("edge_w", _1f),
                n("ring_w", _1f),
                n("lit", _4f),
                n("bloom", _4f),
                n("glow", _4f),
                n("glow_w", _1f),
                n("spot", _4f),
                n("spot_mid", _4f),
                n("spot_at", _2f),
                n("outline", _4f),
                n("box", _4f),
            ],
        )?;
        let shadow = renderer.compile_custom_pixel_shader(
            shaders::pixel(shaders::SHADOW),
            &[n("px_scale", _1f), n("box", _4f), n("cut", _4f), n("radius", _1f), n("cut_radius", _1f), n("sigma", _1f), n("color", _4f)],
        )?;
        let star = renderer.compile_custom_pixel_shader(shaders::pixel(shaders::STAR), &[n("px_scale", _1f), n("r0", _1f), n("color", _4f)])?;
        let clip = renderer.compile_custom_texture_shader(shaders::CLIP_TEXTURE, &[n("clip_size", _2f), n("clip_radius", _1f)])?;
        let round = renderer.compile_custom_texture_shader(surface::ROUND_INSIDE, &[n("clip_size", _2f), n("clip_rect", UniformType::_4f), n("clip_radius", _1f)])?;
        let shade = renderer.compile_custom_texture_shader(surface::SHADE, &[n("shade", UniformType::_4f)])?;
        let reveal = renderer.compile_custom_texture_shader(reveal::REVEAL, &[n("clip_size", _2f), n("centre", _2f), n("radius", _1f)])?;
        let circle = renderer.compile_custom_texture_shader(
            circle::CIRCLE,
            &[n("clip_size", _2f), n("centre", _2f), n("radius", _1f), n("inside", _1f), n("clip_radius", _1f)],
        )?;
        Ok(Self {
            programs: Programs { star, plate, shadow, wall: None, clip, round, shade, reveal, circle },
            cache: Lru::new(ELEMENT_BYTES, EVICT_AFTER_FRAMES),
            baked: Lru::new(BAKED_BYTES, EVICT_AFTER_FRAMES),
            wall: Wallpaper::default(),
            field: None,
            sig: Vec::new(),
        })
    }

    /// Call once per rendered frame; drops elements nobody asked for recently.
    pub fn end_frame(&mut self) {
        self.cache.end_frame();
        self.baked.end_frame();
    }

    /// The wallpaper's programs, compiled the first time they are asked for.
    fn wall_programs(&mut self, renderer: &mut GlesRenderer) -> Result<WallPrograms, GlesError> {
        if let Some(wall) = &self.programs.wall {
            return Ok(wall.clone());
        }
        let wall = WallPrograms::compile(renderer)?;
        self.programs.wall = Some(wall.clone());
        Ok(wall)
    }

    /// Run `draw` into a fresh transparent texture of `px` pixels.
    fn bake(&self, renderer: &mut GlesRenderer, px: (i32, i32), draw: impl FnOnce(&Programs, &mut GlesFrame<'_, '_>) -> Result<(), GlesError>) -> Result<GlesTexture, GlesError> {
        let size: Size<i32, Buffer> = (px.0.max(1), px.1.max(1)).into();
        let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, size)?;
        {
            let mut target = renderer.bind(&mut texture)?;
            let out: Size<i32, Physical> = (size.w, size.h).into();
            let mut frame = renderer.render(&mut target, out, Transform::Normal)?;
            frame.clear(Color32F::TRANSPARENT, &[Rectangle::from_size(out)])?;
            draw(&self.programs, &mut frame)?;
            let _ = frame.finish()?;
        }
        Ok(texture)
    }

    /// Cached texture for `key`, re-baked when `sig` changes. A texture
    /// its `sig` alone makes (`shared`) is taken from another key that
    /// baked the same one: every window's lit shadow is the same 9-slice,
    /// baked once (0.9 Mpx of a deep shadow is 2.7 ms of the iGPU, on the
    /// first frame of each window coming in). Each key keeps ids of its
    /// own, so the damage tracker tells their elements apart.
    #[allow(clippy::too_many_arguments)] // a GPU bake: the renderer, its key, signature and size, its slices, whether shared, and how it is drawn
    fn baked(
        &mut self,
        renderer: &mut GlesRenderer,
        key: &str,
        sig: &[f32],
        px: (i32, i32),
        slices: usize,
        shared: bool,
        draw: impl FnOnce(&Programs, &mut GlesFrame<'_, '_>) -> Result<(), GlesError>,
    ) -> Option<(GlesTexture, Rc<[Id]>)> {
        if let Some(b) = self.baked.get(key).filter(|b| *b.sig == *sig) {
            return Some((b.texture.clone(), b.ids.clone()));
        }
        let made = match self.baked.find(|b| shared && b.shared && *b.sig == *sig).map(|b| b.texture.clone()) {
            Some(texture) => Ok(texture),
            None => self.bake(renderer, px, draw),
        };
        match made {
            Ok(texture) => {
                let ids: Rc<[Id]> = (0..slices).map(|_| Id::new()).collect();
                let bytes = (px.0.max(1) * px.1.max(1)) as usize * 4 + key.len() + sig.len() * 4;
                self.baked.insert(key.to_owned(), Baked { texture: texture.clone(), sig: sig.into(), ids: ids.clone(), shared }, bytes);
                Some((texture, ids))
            }
            Err(err) => {
                tracing::warn!(?err, key, "bake failed");
                None
            }
        }
    }

    fn cached(
        &mut self,
        id: &str,
        program: impl FnOnce(&Programs) -> &GlesPixelProgram,
        area: Rectangle<i32, Logical>,
        sig: &[f32],
        uniforms: impl FnOnce() -> Vec<Uniform<'static>>,
    ) -> PixelShaderElement {
        self.cached_opaque(id, program, area, || None, sig, 1.0, uniforms)
    }

    /// Like [`Self::cached`], with opaque regions (element relative, asked
    /// for only when the element is made or changes) so the damage tracker
    /// skips whatever the element fully covers, at `alpha` (an element of
    /// another opacity is made anew).
    #[allow(clippy::too_many_arguments)] // a GPU element: its id, program, area, opaque parts, uniforms, scale and opacity
    fn cached_opaque(
        &mut self,
        id: &str,
        program: impl FnOnce(&Programs) -> &GlesPixelProgram,
        area: Rectangle<i32, Logical>,
        opaque: impl FnOnce() -> Option<Vec<Rectangle<i32, Logical>>>,
        sig: &[f32],
        alpha: f32,
        uniforms: impl FnOnce() -> Vec<Uniform<'static>>,
    ) -> PixelShaderElement {
        // A faded plate hides nothing under it: what is under it must be
        // drawn, or the frame keeps whatever was there before (on a
        // monitor, an old pointer; in a screenshot, nothing).
        let opaque = || opaque().filter(|_| alpha >= 1.0);
        if let Some(c) = self.cache.get(id).filter(|c| c.alpha == alpha) {
            // A plate that turned translucent in place (faded under a sheet)
            // must give up its opaque region too, or what is under it is
            // never drawn and its fill shows at full strength.
            if c.area != area || *c.sig != *sig {
                c.elem.resize(area, opaque());
                c.area = area;
            }
            if *c.sig != *sig {
                c.elem.update_uniforms(uniforms());
                c.sig.clear();
                c.sig.extend_from_slice(sig);
            }
            return c.elem.clone();
        }
        let elem = PixelShaderElement::new(program(&self.programs).clone(), area, opaque(), alpha, uniforms(), Kind::Unspecified);
        let bytes = std::mem::size_of::<Cached>() + id.len() + sig.len() * 4 + ELEMENT_OVERHEAD;
        self.cache.insert(id.to_owned(), Cached { elem: elem.clone(), area, sig: sig.to_vec(), alpha }, bytes);
        elem
    }

    /// A plate at `rect`, the whole of it at `alpha` ([`nova_paint::Prim::Opacity`]).
    pub fn plate(&mut self, id: &str, rect: RectF, style: &PlateStyle, scale: f64, alpha: f32) -> PixelShaderElement {
        let (area, shape) = plate_area(to_area(rect), style);
        let s = scale as f32;
        let colors = [style.top, style.bottom, style.rim, style.edge_in, style.ring, style.sheen, style.shade, style.lit, style.bloom, style.glow, style.spot, style.spot_mid, style.outline]
            .map(|c| c.premultiplied());
        let (rim_w, edge_w, glow_w) = (style.rim_w, style.edge_w, style.glow_w * style.grow);
        let at = [style.spot_at.0, style.spot_at.1];
        let bx = [shape.x * s, shape.y * s, shape.w * s, shape.h * s];
        let across = if style.across { 1.0f32 } else { 0.0 };
        let ring_w = style.ring_w;
        let sig: [f32; 66] = sig([s, style.radius, rim_w, edge_w, glow_w, style.grow, across, ring_w].into_iter().chain(at).chain(bx).chain(colors.iter().flatten().copied()));
        let radius = style.radius * style.grow * s;
        // A solid plate hides what is under it, except the rounded corners
        // and its smoothed edge: a pixel along it is only partly covered,
        // and what is under it must show through there (drawn as opaque,
        // a dot's rim was its colour faded to black, unblended).
        let opaque = || (style.top.a >= 1.0 && style.bottom.a >= 1.0)
            .then(|| plate_opaque(area.size.w, area.size.h, style.radius));
        self.cached_opaque(id, |p| &p.plate, area, opaque, &sig, alpha, move || {
            vec![
                Uniform::new("px_scale", s),
                Uniform::new("radius", radius),
                u4("fill_top", colors[0]),
                u4("fill_bottom", colors[1]),
                Uniform::new("across", across),
                u4("rim", colors[2]),
                u4("edge_in", colors[3]),
                u4("ring", colors[4]),
                u4("sheen", colors[5]),
                u4("shade", colors[6]),
                Uniform::new("rim_w", rim_w),
                Uniform::new("edge_w", edge_w),
                Uniform::new("ring_w", ring_w),
                u4("lit", colors[7]),
                u4("bloom", colors[8]),
                u4("glow", colors[9]),
                Uniform::new("glow_w", glow_w),
                u4("spot", colors[10]),
                u4("spot_mid", colors[11]),
                Uniform::new("spot_at", (at[0], at[1])),
                u4("outline", colors[12]),
                u4("box", bx),
            ]
        })
    }

    /// A group of CSS box-shadows cast by one shape (`frame`, `radius`),
    /// listed like in CSS (first on top).
    ///
    /// The shadows are baked once into a small texture holding the shape's
    /// corners, then drawn as up to eight slices whose middle rows and columns
    /// are stretched — along a straight edge a box shadow does not change. A
    /// window that moves costs a few texture copies instead of a blur shader
    /// over its whole area. A faded shape casts them at `alpha`.
    #[allow(clippy::too_many_arguments)] // a GPU draw: the renderer, what, where, and the output's scale and opacity
    pub fn shadows(&mut self, renderer: &mut GlesRenderer, id: &str, frame: RectF, radius: f32, drops: &[ShadowStyle], scale: f64, alpha: f32) -> Vec<Sharp<TextureElement>> {
        if drops.is_empty() {
            return Vec::new();
        }
        let s = scale as f32;
        let (fw, fh) = (frame.w.round().max(1.0), frame.h.round().max(1.0));
        // Margin around the shape and the smallest shape that still has a
        // straight middle row / column.
        let (mut margin, mut need_w, mut need_h) = (0.0f32, 2.0 * radius + 2.0, 2.0 * radius + 2.0);
        for d in drops {
            let sigma = d.blur / 2.0;
            let sp = d.spread.max(-(fw / 2.0 - 0.5)).max(-(fh / 2.0 - 0.5));
            let rc = (radius + sp).max(0.0);
            margin = margin.max(3.0 * sigma + d.offset_y.abs() + sp.max(0.0));
            need_w = need_w.max(2.0 * (rc + 3.0 * sigma - sp) + 2.0);
            need_h = need_h.max(2.0 * (rc + 3.0 * sigma - sp + d.offset_y.abs()) + 2.0);
        }
        let margin = margin.ceil() + 1.0;
        let even = |v: f32| (v.ceil() / 2.0).ceil() * 2.0;
        let (slice_x, slice_y) = (fw > even(need_w) + 2.0, fh > even(need_h) + 2.0);
        let bw = if slice_x { even(need_w) } else { fw };
        let bh = if slice_y { even(need_h) } else { fh };
        let (tw, th) = (bw + 2.0 * margin, bh + 2.0 * margin);
        let px = ((tw * s).ceil() as i32, (th * s).ceil() as i32);

        // Built in a buffer kept for it: a frame of many windows and
        // panels allocates nothing for their shadows.
        let mut sig = std::mem::take(&mut self.sig);
        sig.clear();
        sig.extend([s, bw, bh, radius]);
        for d in drops {
            sig.extend([d.offset_y, d.blur, d.spread]);
            sig.extend(d.color.premultiplied());
        }
        let baked = self.baked(renderer, id, &sig, px, 9, true, |programs, f| {
            let full = Rectangle::<f64, Buffer>::from_size((px.0 as f64, px.1 as f64).into());
            let dest = Rectangle::<i32, Physical>::from_size(px.into());
            for d in drops.iter().rev() {
                let sp = d.spread.max(-(bw / 2.0 - 0.5)).max(-(bh / 2.0 - 0.5));
                let bx = [(margin - sp) * s, (margin - sp + d.offset_y) * s, (bw + 2.0 * sp) * s, (bh + 2.0 * sp) * s];
                let cut = [margin * s, margin * s, bw * s, bh * s];
                f.render_pixel_shader_to(
                    &programs.shadow,
                    full,
                    dest,
                    full.size.to_i32_round(),
                    None,
                    1.0,
                    &[
                        Uniform::new("px_scale", 1.0f32),
                        u4("box", bx),
                        u4("cut", cut),
                        Uniform::new("radius", (radius + sp).max(0.0) * s),
                        Uniform::new("cut_radius", radius * s),
                        Uniform::new("sigma", d.blur / 2.0 * s),
                        u4("color", d.color.premultiplied()),
                    ],
                )?;
            }
            Ok(())
        });
        self.sig = sig;
        let Some((texture, ids)) = baked else {
            return Vec::new();
        };

        // Slices in whole physical pixels, sharing their edges.
        let cols = slices::axis(slice_x, scale, frame.x - margin, px.0, margin + bw / 2.0, fw - bw);
        let rows = slices::axis(slice_y, scale, frame.y - margin, px.1, margin + bh / 2.0, fh - bh);
        let mut out = Vec::with_capacity(8);
        for (ri, r) in rows.iter().enumerate() {
            for (ci, c) in cols.iter().enumerate() {
                if slice_x && slice_y && ri == 1 && ci == 1 {
                    continue; // under the shape: cut out, transparent
                }
                let src = Rectangle::<f64, Logical>::new((c.src.0 as f64, r.src.0 as f64).into(), (c.src.1 as f64, r.src.1 as f64).into());
                let dst = Rectangle::<i32, Physical>::new((c.dst.0, r.dst.0).into(), (c.dst.1, r.dst.1).into());
                let loc: Point<f64, Physical> = (dst.loc.x as f64, dst.loc.y as f64).into();
                let size: Size<i32, Logical> = dst.size.to_f64().to_logical(scale).to_i32_round();
                let elem = TextureRenderElement::from_static_texture(
                    ids[ri * 3 + ci].clone(),
                    renderer.context_id(),
                    loc,
                    texture.clone(),
                    1,
                    Transform::Normal,
                    (alpha < 1.0).then_some(alpha),
                    Some(src),
                    Some(size),
                    None,
                    Kind::Unspecified,
                );
                out.push(Sharp::shadow(elem, dst));
            }
        }
        out
    }

    /// Round the bottom corners of a window's content element.
    pub fn clip<E: Element>(&self, inner: E, radius: f32, scale: f64) -> Clipped<E> {
        let size = inner.geometry(Scale::from(scale)).size;
        Clipped::new(
            inner,
            self.programs.clip.clone(),
            vec![
                Uniform::new("clip_size", (size.w as f32, size.h as f32)),
                Uniform::new("clip_radius", radius * scale as f32),
            ],
            (radius * scale as f32).ceil() as i32,
        )
    }
}

fn to_area(r: RectF) -> Rectangle<i32, Logical> {
    let (x0, y0) = (r.x.round() as i32, r.y.round() as i32);
    let (x1, y1) = ((r.x + r.w).round() as i32, (r.y + r.h).round() as i32);
    Rectangle::new((x0, y0).into(), ((x1 - x0).max(1), (y1 - y0).max(1)).into())
}

/// Where a plate laid out at `base` (whole pixels) is drawn: the element,
/// and the shape inside it relative to its top-left, in logical px. The
/// shape grows about the centre of `base` by [`PlateStyle::grow`], to any
/// fraction of a pixel; the element takes it in whole pixels, with room
/// for the outline. Without either, both are `base`.
fn plate_area(base: Rectangle<i32, Logical>, style: &PlateStyle) -> (Rectangle<i32, Logical>, RectF) {
    let (w, h) = (base.size.w as f32, base.size.h as f32);
    let reach = if style.outline.a > 0.0 { 1.0 } else { 0.0 };
    if style.grow == 1.0 && reach == 0.0 {
        return (base, RectF::new(0.0, 0.0, w, h));
    }
    let (gw, gh) = (w * style.grow, h * style.grow);
    let (x, y) = (base.loc.x as f32 + (w - gw) / 2.0, base.loc.y as f32 + (h - gh) / 2.0);
    let (x0, y0) = ((x - reach).floor() as i32, (y - reach).floor() as i32);
    let (x1, y1) = ((x + gw + reach).ceil() as i32, (y + gh + reach).ceil() as i32);
    let area = Rectangle::new((x0, y0).into(), ((x1 - x0).max(1), (y1 - y0).max(1)).into());
    (area, RectF::new(x - x0 as f32, y - y0 as f32, gw, gh))
}

/// Opaque strips across the plate's centre, inset from the smoothed edge.
fn plate_opaque(w: i32, h: i32, radius: f32) -> Vec<Rectangle<i32, Logical>> {
    let r = (radius.ceil() as i32).min(w / 2).min(h / 2);
    [((r, 1), (w - 2 * r, h - 2)), ((1, r), (w - 2, h - 2 * r))]
        .into_iter()
        .filter(|&(_, (w, h))| w > 0 && h > 0)
        .map(|(origin, size)| Rectangle::new(origin.into(), size.into()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_pixel_plates_skip_the_opaque_strip_that_does_not_fit() {
        for (w, h, expected) in [
            (1, 17, Rectangle::new((0, 1).into(), (1, 15).into())),
            (17, 1, Rectangle::new((1, 0).into(), (15, 1).into())),
        ] {
            assert_eq!(plate_opaque(w, h, 2.0), [expected]);
        }
        assert!(plate_opaque(1, 1, 2.0).is_empty());
    }

    #[test]
    fn a_plate_grows_smoothly_inside_whole_pixels() {
        let base = Rectangle::new((10, 20).into(), (40, 28).into());
        // A plain plate is drawn where it was laid out.
        assert_eq!(plate_area(base, &PlateStyle::FLAT), (base, RectF::new(0.0, 0.0, 40.0, 28.0)));
        // An outline needs a pixel around it.
        let ringed = PlateStyle { outline: Color::WHITE, ..PlateStyle::FLAT };
        assert_eq!(plate_area(base, &ringed), (Rectangle::new((9, 19).into(), (42, 30).into()), RectF::new(1.0, 1.0, 40.0, 28.0)));
        // Pressed: 3.5 % bigger about the same centre, to a fraction of a pixel.
        let (area, shape) = plate_area(base, &PlateStyle { grow: 1.035, ..ringed });
        assert_eq!(area, Rectangle::new((8, 18).into(), (44, 32).into()));
        assert!((shape.w - 41.4).abs() < 1e-4 && (shape.h - 28.98).abs() < 1e-4);
        let centre = (area.loc.x as f32 + shape.x + shape.w / 2.0, area.loc.y as f32 + shape.y + shape.h / 2.0);
        assert!((centre.0 - 30.0).abs() < 1e-4 && (centre.1 - 34.0).abs() < 1e-4, "{centre:?}");
    }

}
