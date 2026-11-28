// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Post-raster text effects: finite support, cache reuse, clipping and damage.
use nova_anim::RectF;
use nova_paint::{Icon, Prim, TextStyle};
use nova_render_wgpu::{offscreen, NoSurfaces, Pixels, Raster, Renderer, Scene, TextPixels};
use nova_theme::Color;
use std::{cell::Cell, rc::Rc};

struct BoxText(Rc<Cell<usize>>);
impl Raster for BoxText {
    fn text(&mut self, _: &str, _: &TextStyle, _: f64, _: Option<[u8; 4]>, _: u32) -> TextPixels {
        self.0.set(self.0.get() + 1);
        TextPixels { pixels: Pixels { size: (24, 18), rgba: [255; 4].repeat(24 * 18) }, own_colours: false }
    }
    fn icon_px(&self, _: f32, _: f64) -> u32 { 1 }
    fn icon(&mut self, _: Icon, _: u32, _: Color) -> Option<Pixels> { None }
}
fn text() -> Prim {
    Prim::Text { pos: (60.0, 50.0), text: "run".into(), style: TextStyle {
        size: 18.0, weight: 400, color: Color::WHITE, mono: false, read: 0, tracking: 0.0, italic: false,
    } }
}
fn scene(prims: &[Prim]) -> Scene<'_> {
    Scene { size: (180.0, 120.0), scale: 1.0, wall: None, prims, surfaces: &NoSurfaces }
}
fn alpha(px: &[u8], x: usize, y: usize) -> u8 { px[(y * 180 + x) * 4 + 3] }

#[test]
fn blur_has_a_soft_halo_and_changes_damage_without_rasterizing() {
    let Some((device, queue)) = offscreen::for_test() else { return };
    let count = Rc::new(Cell::new(0));
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(BoxText(count.clone())));
    let prims = |blur| vec![Prim::TextEffect { blur }, text(), Prim::TextEffect { blur: 0.0 }];
    r.render(&scene(&prims(9.0)));
    let blurred = offscreen::read(&device, &queue, r.canvas().unwrap());
    let a = alpha(&blurred, 54, 58);
    assert!(a > 10 && a < 100, "visible soft halo six pixels beyond the ink: {a}");
    assert!(alpha(&blurred, 60, 58) < alpha(&blurred, 70, 58));
    assert_eq!(alpha(&blurred, 20, 58), 0, "nothing outside three sigma");
    assert!(r.render(&scene(&prims(9.0))).is_empty(), "same effect causes no damage");
    let changed = r.render(&scene(&prims(8.99)));
    assert!(!changed.is_empty(), "sigma changed, padded geometry stayed the same");
    assert!(changed.iter().any(|r| r.x <= 33 && r.y <= 23 && r.right() >= 111 && r.bottom() >= 95));
    r.render(&scene(&prims(0.0)));
    let sharp = offscreen::read(&device, &queue, r.canvas().unwrap());
    assert_eq!(alpha(&sharp, 54, 58), 0, "old halo is erased by partial damage");
    assert_eq!(alpha(&sharp, 60, 58), 255);
    assert_eq!(count.get(), 1, "sigma never changes the raster key");
    r.render(&scene(&[text()]));
    assert_eq!(sharp, offscreen::read(&device, &queue, r.canvas().unwrap()), "zero is the unchanged pixel path");
    for invalid in [f32::NAN, -1.0, f32::INFINITY] {
        assert!(r.render(&scene(&prims(invalid))).is_empty(), "invalid blur normalizes to sharp state");
        assert_eq!(sharp, offscreen::read(&device, &queue, r.canvas().unwrap()));
    }
}

#[test]
fn clipped_new_span_leaves_old_text_exact_and_partial_frames_match_full() {
    let Some((device, queue)) = offscreen::for_test() else { return };
    let make = || Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(BoxText(Rc::new(Cell::new(0)))));
    let mut r = make();
    // The app draws the SAME whole run twice, with complementary clips.
    let prims = |blur| vec![
        Prim::Clip(Some(RectF::new(0.0, 0.0, 72.0, 120.0))), text(),
        Prim::Clip(Some(RectF::new(72.0, 0.0, 108.0, 120.0))),
        Prim::TextEffect { blur }, Prim::Opacity(0.7), text(),
        Prim::TextEffect { blur: 0.0 }, Prim::Opacity(1.0), Prim::Clip(None),
    ];
    let mut old = Vec::new();
    for blur in [9.0, 8.99, 4.0, 0.0] {
        r.render(&scene(&prims(blur)));
        let partial = offscreen::read(&device, &queue, r.canvas().unwrap());
        let mut full = make();
        full.render(&scene(&prims(blur)));
        assert_eq!(partial, offscreen::read(&device, &queue, full.canvas().unwrap()), "partial frame at {blur}");
        let left: Vec<_> = partial.as_chunks::<{ 180 * 4 }>().0.iter().flat_map(|row| row[..72 * 4].iter().copied()).collect();
        if !old.is_empty() { assert_eq!(old, left, "old span is pixel-identical") }
        old = left;
        assert_eq!(alpha(&partial, 71, 58), 255, "old text stays fully sharp");
        r.end_frame();
        if blur == 0.0 {
            assert_eq!(r.stats().text_bytes, full.stats().text_bytes, "effect targets are released after reset");
        }
    }
}
