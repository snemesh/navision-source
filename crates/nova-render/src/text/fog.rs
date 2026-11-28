// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Separable Gaussian convolution of cached text textures. Only effect spans
//! get targets; no rasterization, clocks or blur-indexed history.
//!
//! An appearing span changes sigma every frame (#1695): each frame is a new
//! key. So only the span's columns are convolved (not its whole run), and
//! targets are recycled: what one frame let go the next takes, instead of
//! two `create_buffer`s per span per frame.

use crate::{texture_chain as chain, cache::Lru};
use smithay::{
    backend::{allocator::Fourcc, renderer::{
        element::Id, gles::{GlesError, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType},
        Bind, Frame, Offscreen, Renderer,
    }},
    utils::{Physical, Rectangle, Size, Transform},
};

// Reuse the text cache's byte budget: at most two frames' effect working
// sets, with old entries evicted first. A current frame larger than it
// stays intact (as normal text does); a larger run is never truncated.
const EFFECT_BYTES: usize = 64 << 20;
// Keep the current frame and its predecessor, so an unchanged effect reuses
// its texture and id. Once a span settles, its temporary targets go away.
const EFFECT_FRAMES: u64 = 2;

// The cache value retains the source even on a failed make: GL cannot
// recycle its name into another string while this key is remembered.
/// Source texture, sigma, colour, and the padded columns convolved.
type Key = (u32, u32, [u8; 4], (i32, i32));
struct Made {
    /// A [`bucket`]-sized target; the blur fills its top-left `px`.
    texture: GlesTexture,
    px: (i32, i32),
    id: Id,
}

/// Targets come in 64 px steps: sigma (so 3σ padding) and the span's columns
/// change from frame to frame, and an exact size would rarely be reused.
/// 64 wastes at most 63 px per side while one bucket serves ~20 frames of
/// a clearing tail at 1x (6σ shrinks by 2–4 px per frame).
const BUCKET: i32 = 64;
fn bucket(px: (i32, i32)) -> (i32, i32) {
    let up = |v: i32| (v + BUCKET - 1) / BUCKET * BUCKET;
    (up(px.0), up(px.1))
}

pub(super) struct Fog {
    cache: Lru<Key, (GlesTexture, Option<Made>)>,
    gpu: Option<(smithay::backend::renderer::ContextId<GlesTexture>, Option<GlesTexProgram>)>,
    spare: Spare,
}

impl Default for Fog {
    fn default() -> Self { Self { cache: Lru::new(EFFECT_BYTES, EFFECT_FRAMES), gpu: None, spare: Spare::default() } }
}

/// Targets no frame draws any more, by size, for the next convolution. Kept
/// one frame: a settled tail leaves nothing behind (no history, no limit to
/// tune), and the budget is the cache's (what it just let go).
#[derive(Default)]
struct Spare {
    free: Vec<((i32, i32), GlesTexture, bool)>,
    made: usize,
    /// This frame asked for a convolution: a frame without one (the tail
    /// settled) keeps no spare targets.
    busy: bool,
}

impl Spare {
    /// A target of `bucket(px)`.
    fn take(&mut self, renderer: &mut GlesRenderer, px: (i32, i32)) -> Result<GlesTexture, GlesError> {
        let size = bucket(px);
        if let Some(k) = self.free.iter().position(|f| f.0 == size) { return Ok(self.free.swap_remove(k).1) }
        self.made += 1;
        renderer.create_buffer(Fourcc::Abgr8888, size.into())
    }
    /// A target (made for `px`) whose content no element draws any more.
    fn give(&mut self, px: (i32, i32), texture: GlesTexture) { self.free.push((bucket(px), texture, true)); }
    fn end_frame(&mut self) {
        let busy = std::mem::take(&mut self.busy);
        self.free.retain(|f| busy && f.2);
        for f in &mut self.free { f.2 = false; }
    }
    fn bytes(&self) -> usize { self.free.iter().map(|f| f.0.0 as usize * f.0.1 as usize * 4).sum() }
}

impl Fog {
    pub fn end_frame(&mut self) {
        let spare = &mut self.spare;
        let busy = spare.busy;
        spare.end_frame();
        self.cache.end_frame_with(|(_, made)| if let Some(m) = made.filter(|_| busy) { spare.give(m.px, m.texture) });
    }
    pub fn bytes(&self) -> usize { self.cache.bytes() + self.spare.bytes() }
    /// Targets ever allocated (the rest were recycled).
    #[cfg(test)]
    pub fn made(&self) -> usize { self.spare.made }

    /// The blurred columns `cols` (of the run padded by `pad`, all if None):
    /// texture, its size and id, and the first column's offset.
    #[allow(clippy::too_many_arguments)] // source, kernel, colour key and the span's columns
    pub fn texture(&mut self, renderer: &mut GlesRenderer, source: &GlesTexture, px: (i32, i32),
        sigma: f32, pad: i32, color: [u8; 4], cols: Option<(i32, i32)>) -> Option<(GlesTexture, (i32, i32), Id, i32)>
    {
        let full = px.0 + 2 * pad;
        let cols = cols.map(|(a, z)| (a.clamp(0, full), z.clamp(0, full))).filter(|c| c.1 > c.0).unwrap_or((0, full));
        if self.gpu.as_ref().is_none_or(|g| g.0 != renderer.context_id()) {
            self.cache = Lru::new(EFFECT_BYTES, EFFECT_FRAMES);
            let uniforms = [UniformName::new("dir", UniformType::_2f), UniformName::new("sigma", UniformType::_1f),
                UniformName::new("texel", UniformType::_2f), UniformName::new("mapping", UniformType::_4f),
                UniformName::new("reach", UniformType::_1f)];
            let gpu = renderer.compile_custom_texture_shader(BLUR, &uniforms)
                .inspect_err(|err| tracing::warn!(?err, "text blur unavailable: drawing sharp text")).ok();
            self.gpu = Some((renderer.context_id(), gpu));
        }
        let gpu = self.gpu.as_ref()?.1.as_ref()?;
        self.spare.busy = true;
        let key = (source.tex_id(), sigma.to_bits(), color, cols);
        if let Some((_, m)) = self.cache.get(&key) {
            return m.as_ref().map(|m| (m.texture.clone(), m.px, m.id.clone(), cols.0));
        }
        let spare = &mut self.spare;
        let made = chain::with_framebuffer(renderer, |renderer, fbo| make(renderer, spare, source, px, sigma, pad, cols, gpu, fbo))
            .inspect_err(|err| tracing::warn!(?err, "text blur failed: drawing sharp text")).ok();
        let result = made.as_ref().map(|m| (m.texture.clone(), m.px, m.id.clone(), cols.0));
        let bytes = px.0 as usize * px.1 as usize * 4
            + made.as_ref().map_or(0, |m| { let b = bucket(m.px); b.0 as usize * b.1 as usize * 4 });
        self.cache.insert(key, (source.clone(), made), bytes + std::mem::size_of::<Made>());
        result
    }
}

#[allow(clippy::too_many_arguments)] // a convolution's source, kernel, columns and GPU program
fn make(renderer: &mut GlesRenderer, spare: &mut Spare, source: &GlesTexture, px: (i32, i32), sigma: f32, pad: i32,
    cols: (i32, i32), program: &GlesTexProgram, fbo: u32) -> Result<Made, GlesError>
{
    // Horizontal pass first: its columns need only source columns ±3σ,
    // which the source (with its transparent decal edge) always has.
    let out = (cols.1 - cols.0, px.1 + 2 * pad);
    let across = spare.take(renderer, out)?;
    let mut done = match spare.take(renderer, out) {
        Ok(done) => done,
        Err(err) => { spare.give(out, across); return Err(err) }
    };
    // Two passes, one submission, as the backdrop's chain. The frame
    // binds the final target, which neither pass samples.
    {
        let last = done.clone();
        let whole = bucket(out);
        let size: Size<i32, Physical> = whole.into();
        let all = Rectangle::from_size(Size::from(out));
        let mut fb = renderer.bind(&mut done)?;
        let mut frame = renderer.render(&mut fb, size, Transform::Normal)?;
        let result = pass(&mut frame, all, fbo, (source, px), (&across, whole), program, sigma, (pad - cols.0, pad), true)
            .and_then(|()| pass(&mut frame, all, fbo, (&across, whole), (&last, whole), program, sigma, (0, 0), false));
        let detached = chain::detach(&mut frame, fbo);
        let finished = result.and(detached).and_then(|()| frame.finish().map(|_| ()));
        // GL orders a later draw into it after these passes have read it.
        spare.give(out, across);
        finished?;
    }
    let id = Id::new();
    Ok(Made { texture: done, px: out, id })
}

/// Convolve into the `out` corner of `to` (a whole target is cleared, so
/// what lies beyond reads as the transparent border, as the decal edge).
/// `offset`: where that corner's first texel is in `from`, negated (the
/// padding, minus the span's first column). Textures with their full sizes.
#[allow(clippy::too_many_arguments)] // one convolution pass: frame, source, target, mapping and kernel
fn pass(frame: &mut smithay::backend::renderer::gles::GlesFrame<'_, '_>, out: Rectangle<i32, Physical>, fbo: u32,
    (from, from_px): (&GlesTexture, (i32, i32)), (to, to_px): (&GlesTexture, (i32, i32)), program: &GlesTexProgram,
    sigma: f32, offset: (i32, i32), horizontal: bool) -> Result<(), GlesError>
{
    chain::target(frame, fbo, to, to_px)?;
    frame.clear(smithay::backend::renderer::Color32F::TRANSPARENT, &[Rectangle::from_size(Size::from(to_px))])?;
    let out_px = (out.size.w, out.size.h);
    let out = &[out][..];
    let all = out[0];
    let (w, h) = (from_px.0 as f32, from_px.1 as f32);
    let dir = if horizontal { (1.0 / w, 0.0) } else { (0.0, 1.0 / h) };
    let uniforms = [Uniform::new("dir", dir), Uniform::new("texel", (1.0 / w, 1.0 / h)),
        Uniform::new("sigma", sigma), Uniform::new("reach", (3.0 * sigma).ceil()),
        Uniform::new("mapping", (out_px.0 as f32 / w, out_px.1 as f32 / h, -(offset.0 as f32) / w, -(offset.1 as f32) / h))];
    chain::step(frame, all, fbo, from, from_px, to, to_px, Some(program), &uniforms, Some(out))
}

const BLUR: &str = r#"#version 100
//_DEFINES_
#if defined(EXTERNAL)
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#if defined(EXTERNAL)
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
varying vec2 v_coords;
uniform vec2 dir;
uniform vec2 texel;
uniform float sigma;
uniform float reach;
uniform vec4 mapping;
// Linear filtering with a transparent border: clamping the fetch alone
// would extend the first/last row of ink into the halo.
vec4 decal(vec2 uv) {
    vec2 edge = clamp(min(uv, 1.0 - uv) / texel + 0.5, 0.0, 1.0);
    return texture2D(tex, clamp(uv, texel * 0.5, 1.0 - texel * 0.5)) * edge.x * edge.y;
}
void main() {
    vec2 uv = v_coords * mapping.xy + mapping.zw;
    vec4 sum = decal(uv);
    float total = 1.0;
    // Combine adjacent Gaussian taps into one bilinear fetch on either
    // side. The result is the same discrete kernel with half the reads.
    for (int i = 1; i <= int(reach); i += 2) {
        float x = float(i);
        float w1 = exp(-0.5 * x * x / (sigma * sigma));
        float w2 = x + 1.0 <= reach ? exp(-0.5 * (x + 1.0) * (x + 1.0) / (sigma * sigma)) : 0.0;
        float weight = w1 + w2;
        if (weight == 0.0) continue;
        vec2 offset = dir * (x + w2 / weight);
        sum += (decal(uv + offset) + decal(uv - offset)) * weight;
        total += 2.0 * weight;
    }
    gl_FragColor = sum / total * alpha;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TextRasterizer;
    use nova_paint::TextStyle;
    use nova_theme::Color;
    use smithay::backend::{egl::{EGLContext, EGLDevice, EGLDisplay}, renderer::{
        damage::OutputDamageTracker, element::Element, ExportMem,
    }};
    use smithay::utils::Buffer;

    fn renderer() -> Option<GlesRenderer> {
        let device = std::panic::catch_unwind(EGLDevice::enumerate).ok()?.ok()?.find(EGLDevice::is_software)?;
        // SAFETY: the display owns the device; the new context is not current elsewhere.
        let display = unsafe { EGLDisplay::new(device) }.ok()?;
        let context = EGLContext::new(&display).ok()?;
        unsafe { GlesRenderer::new(context) }.ok()
    }

    #[test]
    fn gles_effect_ids_and_partial_damage_follow_sigma_without_rasterizing() {
        let Some(mut renderer) = renderer() else { eprintln!("skipped: no software EGL"); return };
        let mut text = TextRasterizer::new("Inter", "JetBrains Mono");
        let style = TextStyle { size: 24.0, weight: 500, color: Color::WHITE,
            mono: false, read: 0, tracking: 0.0, italic: false };
        let mut tracker = OutputDamageTracker::new((260, 120), 1.0, Transform::Normal);
        let mut target: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, (260, 120).into()).unwrap();
        let mut previous_id = None;
        let mut previous = Vec::new();
        for (i, blur) in [9.0, 8.5, 4.0, 0.0].into_iter().enumerate() {
            let left = nova_anim::RectF::new(0.0, 0.0, 110.0, 120.0);
            let right = nova_anim::RectF::new(110.0, 0.0, 150.0, 120.0);
            let element = text.element_span(&mut renderer, (60.0, 40.0), "Туман Fog", &style,
                1.0, 0.65, blur, 1, Some(right)).unwrap();
            let again = text.element_span(&mut renderer, (60.0, 40.0), "Туман Fog", &style,
                1.0, 0.65, blur, 1, Some(right)).unwrap();
            assert_eq!(element.id(), again.id(), "an unchanged effect is stable");
            if let Some(id) = previous_id { assert_ne!(element.id(), &id, "sigma changes the element's damage identity") }
            previous_id = Some(element.id().clone());
            if blur > 0.0 {
                let g = element.geometry(1.0.into());
                let whole = text.element_effect(&mut renderer, (60.0, 40.0), "Туман Fog", &style, 1.0, 0.65, blur).unwrap();
                let w = whole.geometry(1.0.into());
                assert!(w.loc.x < 60, "the effect has a halo");
                assert_eq!((g.loc.x, g.loc.x + g.size.w), (110, w.loc.x + w.size.w), "#1695: only the span's columns, to the halo's end");
                // The span's pixels are the whole run's blur, clipped.
                let cut = Rectangle::new((110, 0).into(), (150, 120).into());
                let shot = |renderer: &mut GlesRenderer, e: crate::Sharp<crate::TextureElement>| {
                    let mut t: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, (260, 120).into()).unwrap();
                    let mut fb = renderer.bind(&mut t).unwrap();
                    let mut d = OutputDamageTracker::new((260, 120), 1.0, Transform::Normal);
                    d.render_output(renderer, &mut fb, 0, &[crate::Scissor::new(e, cut, 1.0.into()).unwrap()], [0.0; 4]).unwrap();
                    let m = renderer.copy_framebuffer(&fb, Rectangle::from_size((260, 120).into()), Fourcc::Abgr8888).unwrap();
                    renderer.map_texture(&m).unwrap().to_vec()
                };
                let cropped = text.element_span(&mut renderer, (60.0, 40.0), "Туман Fog", &style, 1.0, 0.65, blur, 1, Some(right)).unwrap();
                let (c, w) = (shot(&mut renderer, cropped), shot(&mut renderer, whole));
                let diff: Vec<(usize, u8, u8)> = c.iter().zip(&w).enumerate().filter(|(_, (a, b))| a != b).map(|(i, (a, b))| (i, *a, *b)).collect();
                let cols: std::collections::BTreeSet<usize> = diff.iter().map(|d| d.0 / 4 % 260).collect();
                let max = diff.iter().map(|d| (d.1 as i32 - d.2 as i32).abs()).max().unwrap_or(0);
                // Same kernel, same taps: only float rounding of the shifted
                // texture coordinates may move a byte by one.
                assert!(max <= 1 && diff.len() * 1000 <= c.len(), "cropping changed {} bytes, max {max}, columns {cols:?} at {blur}", diff.len());
            }
            let old = text.element_span(&mut renderer, (60.0, 40.0), "Туман Fog", &style,
                1.0, 1.0, 0.0, 0, Some(left)).unwrap();
            assert_ne!(old.id(), element.id(), "same raster, independent draw identities");
            let cut = |r: nova_anim::RectF| Rectangle::new((r.x as i32, r.y as i32).into(), (r.w as i32, r.h as i32).into());
            let elements = [crate::Scissor::new(element, cut(right), 1.0.into()).unwrap(),
                crate::Scissor::new(old, cut(left), 1.0.into()).unwrap()];
            let buffer: Size<i32, Buffer> = (260, 120).into();
            let mut fb = renderer.bind(&mut target).unwrap();
            let partial = tracker.render_output(&mut renderer, &mut fb, usize::from(i > 0), &elements, [0.0; 4]).unwrap();
            assert!(partial.damage.is_some(), "sigma is damage, even at unchanged padded size");
            let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(buffer), Fourcc::Abgr8888).unwrap();
            let px = renderer.map_texture(&mapping).unwrap().to_vec();
            if !previous.is_empty() {
                assert_ne!(previous, px, "the blur really changes pixels");
                let left = |v: &[u8]| v.as_chunks::<{ 260 * 4 }>().0.iter().flat_map(|row| row[..110 * 4].iter().copied()).collect::<Vec<_>>();
                assert_eq!(left(&previous), left(&px), "the old span is pixel-identical");
            }
            previous = px.clone();
            let mut full = OutputDamageTracker::new((260, 120), 1.0, Transform::Normal);
            full.render_output(&mut renderer, &mut fb, 0, &elements, [0.0; 4]).unwrap();
            let mapping = renderer.copy_framebuffer(&fb, Rectangle::from_size(buffer), Fourcc::Abgr8888).unwrap();
            assert_eq!(px, renderer.map_texture(&mapping).unwrap(), "partial matches full at {blur}");
            text.end_frame();
        }
        assert_eq!(text.made().0, 1, "blur does not rasterize again");
        assert_eq!(text.fog.bytes(), 0, "temporary effect textures leave when the run settles");
    }

    /// #1695: a sigma that changes every frame reuses the targets the cache
    /// let go of, instead of allocating two textures per frame.
    #[test]
    fn a_tail_clearing_frame_by_frame_recycles_its_targets() {
        let Some(mut renderer) = renderer() else { eprintln!("skipped: no software EGL"); return };
        let mut text = TextRasterizer::new("Inter", "JetBrains Mono");
        let style = TextStyle { size: 24.0, weight: 500, color: Color::WHITE,
            mono: false, read: 0, tracking: 0.0, italic: false };
        let span = Some(nova_anim::RectF::new(110.0, 0.0, 150.0, 120.0));
        let frames = 39;
        for k in 0..frames {
            let blur = 9.0 * (1.0 - k as f32 / frames as f32);
            text.element_span(&mut renderer, (60.0, 40.0), "Туман Fog", &style, 1.0, 0.65, blur, 1, span).unwrap();
            text.end_frame();
        }
        let made = text.fog.made();
        // Was 78 (two per frame). Now a bucket serves frames until 6σ
        // shrinks out of it: ~2 targets per 64 px of padding.
        assert!(made <= 12, "{made} targets for {frames} frames: they are recycled, not two per frame");
        text.element_span(&mut renderer, (60.0, 40.0), "Туман Fog", &style, 1.0, 1.0, 0.0, 1, span).unwrap();
        text.end_frame();
        text.end_frame();
        assert_eq!(text.fog.bytes(), 0, "nothing kept once it settled");
    }
}
