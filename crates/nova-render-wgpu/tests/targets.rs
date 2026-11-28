// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Several targets (windows) drawn with the same resources: one device,
//! one set of pipelines, one raster with one cache of text and one of
//! pictures, but each target with a frame of its own — what it drew last
//! (by the prims' ids), its canvas and its blurs of glass. A second target
//! comes from the first by [`Renderer::share`]; everything else is the
//! renderer as the client already uses it. Skipped without an adapter.

use nova_anim::RectF;
use nova_paint::{BackdropStyle, Icon, PlateStyle, Prim, TextStyle};
use nova_render_wgpu::{offscreen, NoSurfaces, Pixels, Raster, Renderer, Scene, TextPixels};
use nova_theme::Color;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// How many times the raster was asked for text and for icons.
#[derive(Default)]
struct Calls {
    texts: AtomicUsize,
    icons: AtomicUsize,
}

/// Text as a box of coverage 7 px a letter, icons as a solid square, and
/// every call counted: a second target drawing what the first one did must
/// not ask again.
struct Counting(Arc<Calls>);

impl Raster for Counting {
    fn text(&mut self, text: &str, style: &TextStyle, scale: f64, paint: Option<[u8; 4]>, _: u32) -> TextPixels {
        self.0.texts.fetch_add(1, Ordering::SeqCst);
        let w = (text.chars().count() as f64 * 7.0 * scale) as u32;
        let h = (f64::from(style.size) * scale) as u32;
        let px = paint.unwrap_or([255; 4]);
        TextPixels { pixels: Pixels { rgba: px.repeat((w * h) as usize), size: (w, h) }, own_colours: false }
    }
    fn icon_px(&self, size: f32, scale: f64) -> u32 {
        (f64::from(size) * scale).round() as u32
    }
    fn icon(&mut self, _: Icon, px: u32, color: Color) -> Option<Pixels> {
        self.0.icons.fetch_add(1, Ordering::SeqCst);
        let [r, g, b, a] = color.to_rgba8();
        Some(Pixels { rgba: [r, g, b, a].repeat((px * px) as usize), size: (px, px) })
    }
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
        offscreen::for_test()
}

/// The first target and the counts of its raster.
fn first(device: &wgpu::Device, queue: &wgpu::Queue) -> (Renderer, Arc<Calls>) {
    let calls = Arc::new(Calls::default());
    (Renderer::new(device, queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(Counting(calls.clone()))), calls)
}

fn scene(size: (f32, f32), prims: &[Prim]) -> Scene<'_> {
    Scene { size, scale: 1.0, wall: None, prims, surfaces: &NoSurfaces }
}

/// A plate filling `w`×`h` in one colour, under the id `id`.
fn fill(id: &str, w: f32, h: f32, c: u32) -> Prim {
    Prim::Plate { id: id.into(), rect: RectF::new(0.0, 0.0, w, h), style: PlateStyle::fill(0.0, Color::hex(c), Color::hex(c)) }
}

/// Glass over what is under it, nothing over it: what shows is the blur.
fn glass(id: &str, rect: RectF) -> Prim {
    Prim::Backdrop { id: id.into(), rect, style: BackdropStyle::frosted(8.0, 12.0, 1.0, Color::rgba(0.2, 0.2, 0.2, 1.0)) }
}

fn pixel(px: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

fn canvas(device: &wgpu::Device, queue: &wgpu::Queue, r: &Renderer) -> Vec<u8> {
    offscreen::read(device, queue, r.canvas().expect("the target drew a canvas"))
}

#[test]
fn two_targets_same_ids_do_not_collide() {
    let Some((device, queue)) = gpu() else { return };
    let (mut a, _) = first(&device, &queue);
    let mut b = a.share();
    // The same id in both, and canvases of different sizes: a frame state
    // (or a canvas) kept by the prim's id alone, or one for both targets,
    // makes each draw undo the other's.
    let red = [fill("win", 200.0, 100.0, 0xFF0000)];
    let blue = [fill("win", 300.0, 150.0, 0x0000FF)];

    assert_eq!(a.render(&scene((200.0, 100.0), &red)).len(), 1, "a's first frame draws all of it");
    assert_eq!(b.render(&scene((300.0, 150.0), &blue)).len(), 1, "b's first frame draws all of it");

    let again = a.render(&scene((200.0, 100.0), &red));
    assert!(again.is_empty(), "a drew nothing new: b's frame of the same id is not a's last frame: {again:?}");
    let again = b.render(&scene((300.0, 150.0), &blue));
    assert!(again.is_empty(), "b drew nothing new: {again:?}");

    let ca = a.canvas().expect("a has a canvas");
    let cb = b.canvas().expect("b has a canvas");
    assert_eq!((ca.width(), ca.height()), (200, 100), "a's canvas is its own size");
    assert_eq!((cb.width(), cb.height()), (300, 150), "b's canvas is its own size");
    assert_eq!(pixel(&canvas(&device, &queue, &a), 200, 100, 50), [255, 0, 0, 255], "a shows its red");
    assert_eq!(pixel(&canvas(&device, &queue, &b), 300, 150, 75), [0, 0, 255, 255], "b shows its blue");

    // A change in one target is damage in that one only.
    let green = [fill("win", 200.0, 100.0, 0x00FF00)];
    assert!(!a.render(&scene((200.0, 100.0), &green)).is_empty(), "a's change is drawn");
    let again = b.render(&scene((300.0, 150.0), &blue));
    assert!(again.is_empty(), "a's change is not b's: {again:?}");
    assert_eq!(pixel(&canvas(&device, &queue, &a), 200, 100, 50), [0, 255, 0, 255], "a shows its green");
    assert_eq!(pixel(&canvas(&device, &queue, &b), 300, 150, 75), [0, 0, 255, 255], "b still shows its blue");
}

#[test]
fn blur_does_not_see_another_target() {
    let Some((device, queue)) = gpu() else { return };
    let (mut a, _) = first(&device, &queue);
    let mut b = a.share();
    let (w, h) = (200.0, 100.0);
    let here = RectF::new(60.0, 20.0, 80.0, 60.0);
    // Glass of the same id, place and look in both, over red in a and blue
    // in b: each blurs its own canvas.
    let red = vec![fill("under", w, h, 0xFF0000), glass("bar", here)];
    let blue = vec![fill("under", w, h, 0x0000FF), glass("bar", here)];
    a.render(&scene((w, h), &red));
    b.render(&scene((w, h), &blue));

    let [r, _, bl, _] = pixel(&canvas(&device, &queue, &a), 200, 100, 50);
    assert!(i32::from(r) > i32::from(bl) + 100, "a's glass blurs a's red: r {r} b {bl}");
    let [r, _, bl, _] = pixel(&canvas(&device, &queue, &b), 200, 100, 50);
    assert!(i32::from(bl) > i32::from(r) + 100, "b's glass blurs b's blue, not a's red: r {r} b {bl}");

    let sa = a.stats();
    assert_eq!((sa.blurs, sa.blurs_made), (1, 1), "a keeps and made its one blur: {sa:?}");
    let sb = b.stats();
    assert_eq!((sb.blurs, sb.blurs_made), (1, 1), "b keeps and made its one blur: {sb:?}");

    // Over a's glass something changes: its blur is made again from a's
    // canvas, as b left its own.
    let mut red_text = red.clone();
    let style = TextStyle { size: 10.0, weight: 400, color: Color::hex(0x000000), mono: false, read: 0, tracking: 0.0, italic: false };
    red_text.push(Prim::Text { pos: (62.0, 22.0), text: "a".into(), style });
    assert!(!a.render(&scene((w, h), &red_text)).is_empty(), "the change over a's glass is drawn");
    let [r, _, bl, _] = pixel(&canvas(&device, &queue, &a), 200, 100, 50);
    assert!(i32::from(r) > i32::from(bl) + 100, "a's new blur is still of a's red: r {r} b {bl}");

    // b moves its glass of the same id: a's blur, kept, is still a's.
    let moved = vec![fill("under", w, h, 0x0000FF), glass("bar", RectF::new(10.0, 10.0, 50.0, 50.0))];
    assert!(!b.render(&scene((w, h), &moved)).is_empty(), "b's glass moved");
    let _ = a.stats();
    let again = a.render(&scene((w, h), &red_text));
    assert!(again.is_empty(), "nothing changed in a: b's glass is not a's: {again:?}");
    assert_eq!(a.stats().blurs_made, 0, "a made no blur for b's glass");
}

#[test]
fn one_glyph_cache_for_all_targets() {
    let Some((device, queue)) = gpu() else { return };
    let (mut a, calls) = first(&device, &queue);
    let mut b = a.share();
    let style = TextStyle { size: 12.0, weight: 400, color: Color::hex(0xFFFFFF), mono: false, read: 0, tracking: 0.0, italic: false };
    let icon = Color::hex(0x00FF00);
    // The same text and icon, in other places and other ids around them.
    let in_a = vec![
        fill("a-ground", 200.0, 100.0, 0x000000),
        Prim::Text { pos: (10.0, 10.0), text: "Hello".into(), style },
        Prim::Icon { rect: RectF::new(150.0, 10.0, 16.0, 16.0), icon: Icon::Search, color: icon },
    ];
    let in_b = vec![
        fill("b-ground", 300.0, 150.0, 0x000000),
        Prim::Text { pos: (40.0, 60.0), text: "Hello".into(), style },
        Prim::Icon { rect: RectF::new(200.0, 100.0, 16.0, 16.0), icon: Icon::Search, color: icon },
    ];
    assert!(!a.render(&scene((200.0, 100.0), &in_a)).is_empty(), "a draws");
    assert!(!b.render(&scene((300.0, 150.0), &in_b)).is_empty(), "b draws");

    assert_eq!(calls.texts.load(Ordering::SeqCst), 1, "the text was rasterized once, for both targets");
    assert_eq!(calls.icons.load(Ordering::SeqCst), 1, "the icon was rasterized once, for both targets");
    assert_eq!(a.stats().texts, 1, "one text kept, seen from a");
    assert_eq!(b.stats().texts, 1, "the same one text kept, seen from b");

    // Each drew them from the shared textures: the text and icon are there
    // in both, at the same place from each one's prim.
    let px = canvas(&device, &queue, &a);
    assert_eq!(pixel(&px, 200, 13, 15), [255, 255, 255, 255], "a's text");
    assert_eq!(pixel(&px, 200, 158, 18), [0, 255, 0, 255], "a's icon");
    let px = canvas(&device, &queue, &b);
    assert_eq!(pixel(&px, 300, 43, 65), [255, 255, 255, 255], "b's text, from a's raster");
    assert_eq!(pixel(&px, 300, 208, 108), [0, 255, 0, 255], "b's icon, from a's raster");
}
