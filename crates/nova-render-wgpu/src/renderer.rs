// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`Target`] (exported as `Renderer`): a frame's prims onto the canvas,
//! only where they changed, and the canvas onto the caller's target; what
//! draws them, [`Renderer`], is one for all targets on a device.

use crate::backdrop::{Backdrops, Blurs, Pane};
use crate::damage::{self, Seen};
use crate::encode::{self, Gpu, Groups};
use crate::geom::Px;
use crate::gpu::{Batch, Blit, Canvas, Pipelines, Uncover};
use crate::items::{FillData, GlassData, ImageData, Item};
use crate::plate::PlateData;
use crate::scene::{Raster, Scene};
use crate::shadow::ShadowData;
use crate::stars::StarData;
use crate::text::{Texts, TEXT_BYTES, TEXT_FRAMES};
use crate::textures::{Tex, Textures};
use crate::wallpaper::Walls;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use wgpu::{Device, Queue, TextureFormat, TextureView};

/// Draws NovaOS's prims with wgpu, looking as nova-render draws them, onto
/// a target of its own (a window).
///
/// The frame is drawn into a canvas kept between frames, only where it
/// changed ([`Target::render`] returns where); [`Target::present`]
/// copies the canvas onto the caller's target. A frame where nothing
/// changed costs a comparison of two lists and no GPU work.
///
/// Targets made by [`Target::share`] draw with the same device, pipelines,
/// raster, text cache and textures of pictures; each has its own frame.
/// What they share ages once per frame of the Mac, however many targets
/// drew in it: [`Target::end_frame`] after the last.
pub struct Target {
    /// What draws, shared by the targets; the frame being drawn is lent to it.
    engine: Rc<RefCell<Renderer>>,
    frame: Frame,
}

/// A target's own frame: what it drew last by the prims' ids, its canvas,
/// its blurs of glass, and what else is kept by the prims' ids.
struct Frame {
    canvas: Option<Canvas>,
    old: Option<(Canvas, Uncover)>,
    seen: Vec<Seen>,
    orb: Option<Orb>,
    previews: Textures<String, (Vec<u32>, Tex)>,
    blurs: Blurs,
}

impl Frame {
    fn new() -> Self {
        Self { canvas: None, old: None, seen: Vec::new(), orb: None, previews: Textures::new(PREVIEW_BYTES, PICTURE_FRAMES), blurs: Blurs::default() }
    }
}

impl Target {
    /// A renderer drawing for targets of `format` on `device`. Text, icons
    /// and the voice orb come from `raster`.
    pub fn new(device: &Device, queue: &Queue, format: TextureFormat, raster: Box<dyn Raster>) -> Self {
        Self { engine: Rc::new(RefCell::new(Renderer::new(device, queue, format, raster))), frame: Frame::new() }
    }

    /// A renderer for another target (a window of its own) drawing with
    /// what this one has: the device, the pipelines, the raster, the text
    /// cache and the textures of pictures. Its frame is its own: what it
    /// drew last (by the prims' ids), its canvas and its blurs of glass.
    pub fn share(&self) -> Self {
        Self { engine: self.engine.clone(), frame: Frame::new() }
    }

    /// Draw `scene` onto the canvas where it differs from the last frame;
    /// returns where (physical px), empty when nothing changed.
    pub fn render(&mut self, scene: &Scene<'_>) -> Vec<Px> {
        self.with(|r| r.render(scene))
    }

    /// Copy the canvas onto `target` (a view of a texture the size of the
    /// last scene, of `format`: a surface's image, say). Call after a
    /// [`Target::render`] that drew something.
    pub fn present(&mut self, target: &TextureView, format: TextureFormat) {
        self.with(|r| r.present(target, format));
    }

    /// Keep the canvas as it is now, the frame before a theme changes: it
    /// is drawn over the next ones as [`Target::uncover`] says. Nothing
    /// to keep before the first frame.
    pub fn keep_old(&mut self) {
        self.with(Renderer::keep_old);
    }

    /// How much of the kept frame is still drawn over the canvas; `None`
    /// lets it go (the new theme is open).
    pub fn uncover(&mut self, uncover: Option<Uncover>) {
        self.with(|r| r.uncover(uncover));
    }

    /// The Mac's frame is drawn, every target's: what all targets share
    /// (pictures, icons, text) ages by one frame, once however many
    /// targets drew in it; what this frame drew stays. Call once per frame
    /// of the Mac, after the last target drew in it.
    pub fn end_frame(&mut self) {
        self.engine.borrow_mut().end_frame();
    }

    /// The canvas, as the last frame left it (for snapshots and tests).
    pub fn canvas(&self) -> Option<&wgpu::Texture> {
        self.frame.canvas.as_ref().map(|c| &c.texture)
    }

    /// How many blurs of glass this target keeps and how many it made
    /// since the last call; the bytes of text textures kept for all
    /// targets (for profiles and tests).
    pub fn stats(&mut self) -> Stats {
        let (blurs, blurs_made) = self.frame.blurs.made();
        let engine = self.engine.borrow();
        let text_bytes = engine.texts.bytes() + engine.text_fog.as_ref().map_or(0, |f| f.bytes());
        Stats { blurs, blurs_made, text_bytes, texts: engine.texts.len() }
    }

    /// `f` on the renderer with this target's frame lent to it.
    fn with<T>(&mut self, f: impl FnOnce(&mut Renderer) -> T) -> T {
        let mut engine = self.engine.borrow_mut();
        engine.lend(&mut self.frame);
        let out = f(&mut engine);
        engine.lend(&mut self.frame);
        out
    }
}

/// What draws for the targets on one device: the device, the pipelines,
/// the raster and the caches of text and pictures, one for all. The frame
/// of the target being drawn (its canvas, what it drew last, its blurs,
/// its orb and wallpaper miniatures) is lent to it ([`Renderer::lend`]).
pub(crate) struct Renderer {
    pub(crate) device: Device,
    pub(crate) queue: Queue,
    /// The canvas's: the caller's format without sRGB encoding, as NovaOS
    /// blends in the encoded values.
    pub(crate) format: TextureFormat,
    pub(crate) pipelines: Pipelines,
    globals: wgpu::Buffer,
    canvas: Option<Canvas>,
    /// The frame before a theme changed, still drawn over the canvas as
    /// the new theme opens ([`Renderer::uncover`]); none at rest.
    old: Option<(Canvas, Uncover)>,
    blits: HashMap<TextureFormat, Blit>,
    pub(crate) raster: Box<dyn Raster>,
    pub(crate) fills: Batch<FillData>,
    pub(crate) plates: Batch<PlateData>,
    pub(crate) shadows: Batch<ShadowData>,
    pub(crate) images: Batch<ImageData>,
    pub(crate) glasses: Batch<GlassData>,
    pub(crate) stars: Batch<StarData>,
    pub(crate) bitmaps: Textures<u64>,
    pub(crate) icons: Textures<(nova_paint::Icon, u32, [u8; 4])>,
    pub(crate) texts: Texts,
    pub(crate) previews: Textures<String, (Vec<u32>, Tex)>,
    pub(crate) walls: Walls,
    pub(crate) backdrops: Backdrops,
    /// The glass of the frame being drawn.
    pub(crate) panes: Vec<Pane>,
    pub(crate) text_fog: Option<crate::text_fog::Fog>,
    /// What the last frame drew.
    seen: Vec<Seen>,
    /// The voice orb's last picture; one at a time, gone with the orb.
    pub(crate) orb: Option<Orb>,
}

/// The voice orb's picture on the GPU.
pub(crate) struct Orb {
    /// What it was made from: the same `Arc` is the same picture.
    pub pixels: std::sync::Arc<crate::scene::Pixels>,
    pub tex: Tex,
    /// Counts the pictures: a new one is damage, the prim being the same.
    pub serial: u64,
    /// Drawn this frame: one that is not lets go of its texture.
    pub used: bool,
}

/// Bitmaps kept besides what the current frame draws: the shell's are app
/// icons and covers, a few dozen KiB each; a screenshot is the big one (a
/// 4K one is 32 MiB). As nova-render's `BITMAP_BYTES`, counted once here
/// (the client keeps the pixels themselves).
const BITMAP_BYTES: usize = 96 << 20;
/// A bitmap, icon or orb picture nobody drew for this many frames goes.
const PICTURE_FRAMES: u64 = 240;
/// Icons kept besides the current frame's: a few KiB each, a few hundred
/// at most in a frame of the shell.
const ICON_BYTES: usize = 16 << 20;
/// Wallpaper miniatures besides the current frame's: about 1 MiB each in
/// Settings' list of wallpapers.
const PREVIEW_BYTES: usize = 32 << 20;

impl Renderer {
    /// A renderer drawing for targets of `format` on `device`. Text, icons
    /// and the voice orb come from `raster`.
    pub fn new(device: &Device, queue: &Queue, format: TextureFormat, raster: Box<dyn Raster>) -> Self {
        let canvas_format = format.remove_srgb_suffix();
        let pipelines = Pipelines::new(device, canvas_format);
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("nova globals"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            walls: Walls::new(device, &pipelines, canvas_format),
            backdrops: Backdrops::new(device),
            text_fog: None,
            device: device.clone(),
            queue: queue.clone(),
            format: canvas_format,
            pipelines,
            globals,
            canvas: None,
            old: None,
            blits: HashMap::new(),
            raster,
            fills: Batch::new("nova fills"),
            plates: Batch::new("nova plates"),
            shadows: Batch::new("nova shadows"),
            images: Batch::new("nova images"),
            glasses: Batch::new("nova glass"),
            stars: Batch::new("nova stars"),
            bitmaps: Textures::new(BITMAP_BYTES, PICTURE_FRAMES),
            icons: Textures::new(ICON_BYTES, PICTURE_FRAMES),
            texts: Textures::new(TEXT_BYTES, TEXT_FRAMES),
            previews: Textures::new(PREVIEW_BYTES, PICTURE_FRAMES),
            panes: Vec::new(),
            seen: Vec::new(),
            orb: None,
        }
    }

    /// Swap the frame drawn with `frame`: lent before drawing a target,
    /// given back after.
    fn lend(&mut self, frame: &mut Frame) {
        std::mem::swap(&mut self.canvas, &mut frame.canvas);
        std::mem::swap(&mut self.old, &mut frame.old);
        std::mem::swap(&mut self.seen, &mut frame.seen);
        std::mem::swap(&mut self.orb, &mut frame.orb);
        std::mem::swap(&mut self.previews, &mut frame.previews);
        std::mem::swap(&mut self.backdrops.blurs, &mut frame.blurs);
    }

    /// Draw `scene` onto the canvas where it differs from the last frame;
    /// returns where (physical px), empty when nothing changed.
    pub fn render(&mut self, scene: &Scene<'_>) -> Vec<Px> {
        let px = scene.px();
        let all = Px::new(0, 0, px.0 as i32, px.1 as i32);
        let fresh = self.canvas.as_ref().is_none_or(|c| c.size != px);
        if fresh {
            self.canvas = Some(Canvas::new(&self.device, self.format, px));
            self.seen.clear();
        }
        self.clear_batches();
        let (items, seen) = self.prepare(scene, all);
        let changed = if fresh { vec![all] } else { damage::merge(damage::between(&self.seen, &seen), all) };
        // Glass without a blur of its own yet (`prepare` marked it) takes all of its area.
        let forced: Vec<Px> = self.panes.iter().filter(|p| p.remake).map(|p| p.plan.area).collect();
        let areas: Vec<Px> = self.panes.iter().map(|p| p.plan.area).collect();
        let damage = if changed.is_empty() && forced.is_empty() {
            Vec::new()
        } else {
            damage::spread(changed.into_iter().chain(forced).collect(), &areas, all)
        };
        self.seen = seen;
        if !damage.is_empty() {
            for pane in &mut self.panes {
                pane.remake |= damage.iter().any(|d| d.overlaps(pane.plan.area));
            }
            self.draw(&items, &damage);
        }
        self.end_target();
        damage
    }

    /// Copy the canvas onto `target` (a view of a texture the size of the
    /// last scene, of `format`: a surface's image, say). Call after a
    /// [`Renderer::render`] that drew something.
    pub fn present(&mut self, target: &TextureView, format: TextureFormat) {
        let Some(canvas) = &self.canvas else { return };
        let blit = self.blits.entry(format).or_insert_with(|| Blit::new(&self.device, format));
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("nova present") });
        let old = self.old.as_ref().filter(|(o, _)| o.size == canvas.size).map(|(o, u)| (o, *u));
        blit.record(&self.device, &self.queue, &mut encoder, canvas, old, target);
        self.queue.submit([encoder.finish()]);
    }

    /// Keep the canvas as it is now, the frame before a theme changes: it
    /// is drawn over the next ones as [`Renderer::uncover`] says. Nothing
    /// to keep before the first frame.
    pub fn keep_old(&mut self) {
        let Some(canvas) = &self.canvas else { return };
        let old = Canvas::new(&self.device, self.format, canvas.size);
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("nova old frame") });
        let extent = wgpu::Extent3d { width: canvas.size.0.max(1), height: canvas.size.1.max(1), depth_or_array_layers: 1 };
        encoder.copy_texture_to_texture(canvas.texture.as_image_copy(), old.texture.as_image_copy(), extent);
        self.queue.submit([encoder.finish()]);
        self.old = Some((old, Uncover::Fade(1.0)));
    }

    /// How much of the kept frame is still drawn over the canvas; `None`
    /// lets it go (the new theme is open).
    pub fn uncover(&mut self, uncover: Option<Uncover>) {
        match uncover {
            Some(u) => {
                if let Some((_, was)) = &mut self.old {
                    *was = u;
                }
            }
            None => self.old = None,
        }
    }

    fn clear_batches(&mut self) {
        self.fills.clear();
        self.plates.clear();
        self.shadows.clear();
        self.images.clear();
        self.glasses.clear();
        self.stars.clear();
        self.panes.clear();
    }

    /// A target drew its frame: what is its own (its wallpaper
    /// miniatures, blurs of glass and orb, lent to it) ages by one frame.
    fn end_target(&mut self) {
        self.previews.end_frame();
        self.backdrops.end_frame();
        match &mut self.orb {
            Some(orb) if orb.used => orb.used = false,
            _ => self.orb = None,
        }
    }

    /// The Mac's frame is drawn, every target's: what the targets share
    /// ages by one frame ([`Target::end_frame`]).
    fn end_frame(&mut self) {
        self.bitmaps.end_frame();
        self.icons.end_frame();
        self.texts.end_frame();
        if let Some(fog) = &mut self.text_fog { fog.end_frame(); }
        self.raster.end_frame();
    }

    /// Record and submit the frame's draws inside `damage`.
    fn draw(&mut self, items: &[Item], damage: &[Px]) {
        let Some(canvas) = &self.canvas else { return };
        let size = [canvas.size.0 as f32, canvas.size.1 as f32, 0.0, 0.0];
        self.queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&size));
        for d in damage {
            self.fills.push(FillData { dst: d.f32x4(), color: [0.0; 4] });
        }
        let Self { device, queue, pipelines, globals, canvas, fills, plates, shadows, images, glasses, stars, backdrops, panes, .. } = self;
        let Some(canvas) = canvas.as_ref() else { return };
        let layout = &pipelines.shapes;
        fills.upload(device, queue, layout, globals);
        plates.upload(device, queue, layout, globals);
        shadows.upload(device, queue, layout, globals);
        images.upload(device, queue, layout, globals);
        glasses.upload(device, queue, layout, globals);
        stars.upload(device, queue, layout, globals);
        let groups = Groups {
            fill: fills.group(),
            plate: plates.group(),
            shadow: shadows.group(),
            image: images.group(),
            glass: glasses.group(),
            star: stars.group(),
        };
        let gpu = Gpu { device, pipelines, canvas, groups };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("nova frame") });
        encode::frame(&gpu, backdrops, panes, &mut encoder, items, damage, fills.items.len() as u32);
        queue.submit([encoder.finish()]);
    }

}

/// What the renderer keeps, for profiles and tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stats {
    pub blurs: usize,
    pub blurs_made: u64,
    pub text_bytes: usize,
    pub texts: usize,
}

#[cfg(test)]
mod tests {
    //! T37: the caches all targets share (pictures, icons, text) age once
    //! per frame of the Mac ([`Target::end_frame`]), not once per target
    //! drawn: two windows drawn in one frame of the Mac age them by one
    //! frame, and what one drew is not let go over the budget for what the
    //! other draws after it in the same frame. Skipped without an adapter.

    use super::*;
    use crate::scene::{NoSurfaces, Pixels, TextPixels};
    use nova_anim::RectF;
    use nova_paint::{Bitmap, Icon, PlateStyle, Prim, TextStyle};
    use nova_theme::Color;

    /// Nothing but pictures and plates are drawn here.
    struct Plain;

    impl Raster for Plain {
        fn text(&mut self, _: &str, _: &TextStyle, _: f64, _: Option<[u8; 4]>, _: u32) -> TextPixels {
            TextPixels { pixels: Pixels { rgba: Vec::new(), size: (0, 0) }, own_colours: false }
        }
        fn icon_px(&self, size: f32, scale: f64) -> u32 {
            (f64::from(size) * scale).round() as u32
        }
        fn icon(&mut self, _: Icon, _: u32, _: Color) -> Option<Pixels> {
            None
        }
    }

    /// Two targets on one device, the second shared from the first.
    fn targets() -> Option<(Target, Target)> {
        let (device, queue) = crate::offscreen::for_test()?;
        let a = Target::new(&device, &queue, TextureFormat::Rgba8Unorm, Box::new(Plain));
        let b = a.share();
        Some((a, b))
    }

    /// A picture of 8 × 8 in one colour: 256 bytes of pixels.
    fn picture(seed: u8) -> Bitmap {
        Bitmap::new(8, 8, [seed, 0, 255 - seed, 255].repeat(64))
    }

    /// A window of 64 × 64 with `bitmap` on a plate, or the plate alone.
    fn window(id: &str, bitmap: Option<&Bitmap>) -> Vec<Prim> {
        let ground = PlateStyle::fill(0.0, Color::hex(0x202020), Color::hex(0x202020));
        let mut prims = vec![Prim::Plate { id: id.into(), rect: RectF::new(0.0, 0.0, 64.0, 64.0), style: ground }];
        if let Some(bitmap) = bitmap {
            prims.push(Prim::Bitmap { rect: RectF::new(8.0, 8.0, 16.0, 16.0), bitmap: bitmap.clone(), src: None });
        }
        prims
    }

    fn draw(target: &mut Target, prims: &[Prim]) {
        target.render(&Scene { size: (64.0, 64.0), scale: 1.0, wall: None, prims, surfaces: &NoSurfaces });
    }

    /// How many pictures the shared textures keep.
    fn kept(target: &Target) -> usize {
        target.engine.borrow().bitmaps.len()
    }

    /// Whether the shared textures hold `bitmap`; marks it drawn, so only
    /// as the last look.
    fn holds(target: &Target, bitmap: &Bitmap) -> bool {
        target.engine.borrow_mut().bitmaps.get(&bitmap.id()).is_some()
    }

    #[test]
    fn a_frame_of_b_does_not_evict_what_a_drew() {
        let Some((mut a, mut b)) = targets() else { return };
        // Room for one picture of the two: over the budget once both are in.
        a.engine.borrow_mut().bitmaps = Textures::new(300, PICTURE_FRAMES);
        let (x, y) = (picture(10), picture(200));

        // One frame of the Mac: window A draws x, then window B draws y.
        draw(&mut a, &window("a", Some(&x)));
        draw(&mut b, &window("b", Some(&y)));
        assert_eq!(kept(&a), 2, "A drew x in this frame of the Mac: B's picture after it does not push it out over the budget");
        a.end_frame();
        assert_eq!(kept(&a), 2, "both were drawn in the frame that ended: over the budget, both stay");

        // The next frame of the Mac: only B draws y; once it ends, x, drawn
        // by nobody in it, goes over the budget (the caches still age).
        draw(&mut b, &window("b", Some(&y)));
        draw(&mut a, &window("a", None));
        a.end_frame();
        assert_eq!(kept(&a), 1, "x, drawn by no target in the last frame, lets go over the budget");
        assert!(holds(&b, &y) && !holds(&a, &x), "y, drawn in it, is the one that stays");
    }

    #[test]
    fn shared_caches_age_once_per_mac_frame() {
        let Some((mut a, mut b)) = targets() else { return };
        let x = picture(10);
        // A frame of the Mac: both windows drawn, then the frame ends.
        let mac_frame = |a: &mut Target, b: &mut Target, with_x: bool| {
            draw(a, &window("a", with_x.then_some(&x)));
            draw(b, &window("b", None));
            a.end_frame();
        };
        mac_frame(&mut a, &mut b, true);
        // PICTURE_FRAMES frames of the Mac in all, the last of them
        // PICTURE_FRAMES - 1 after the one that drew x: two targets drew in
        // each, but each frame ages the cache once.
        for _ in 1..PICTURE_FRAMES {
            mac_frame(&mut a, &mut b, false);
        }
        assert_eq!(kept(&a), 1, "x drawn {} frames of the Mac ago, two windows drawn in each: still within its age of {PICTURE_FRAMES}", PICTURE_FRAMES - 1);
        mac_frame(&mut a, &mut b, false);
        assert_eq!(kept(&a), 0, "x drawn by nobody for {PICTURE_FRAMES} frames of the Mac: gone");
    }
}
