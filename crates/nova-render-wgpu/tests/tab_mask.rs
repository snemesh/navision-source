// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T61 (test-writer): a new tab's screen opening in a circle over the tab
//! before it, cut on the GPU: a window's picture may be cut by a circle
//! ([`Surface::mask`], [`TabMask`], logical px of the screen as its
//! `rect`), showing only inside it (the new tab's screen) or only outside
//! it (the screen before), as nova-comp cuts the apps' surfaces
//! (`render/tab_reveal.rs`, `Painter::circle`). Skipped without an adapter.

use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{PlateStyle, Prim};
use nova_render_wgpu::{offscreen, Raster, Renderer, Scene, Surface, Surfaces, TabMask, TextPixels};
use nova_theme::Color;

struct NoText;

impl Raster for NoText {
    fn text(&mut self, _: &str, _: &nova_paint::TextStyle, _: f64, _: Option<[u8; 4]>, _: u32) -> TextPixels {
        TextPixels { pixels: nova_render_wgpu::Pixels { rgba: Vec::new(), size: (0, 0) }, own_colours: false }
    }
    fn icon_px(&self, size: f32, scale: f64) -> u32 {
        (f64::from(size) * scale).round() as u32
    }
    fn icon(&mut self, _: nova_paint::Icon, _: u32, _: Color) -> Option<nova_render_wgpu::Pixels> {
        None
    }
}

const SIZE: (u32, u32) = (200, 100);
/// The window's content: its picture goes here.
const CONTENT: RectF = RectF { x: 40.0, y: 20.0, w: 120.0, h: 70.0 };
const WINDOW: WindowId = WindowId(5);

/// Two pictures of one window, as a tab opening draws them: the screen
/// before (blue) under the new one (green), each with its cut.
struct Two<'a> {
    before: Option<(&'a wgpu::TextureView, f32, Option<TabMask>)>,
    new: (&'a wgpu::TextureView, Option<TabMask>),
    serial: u64,
}

impl Surfaces for Two<'_> {
    fn window(&self, window: WindowId) -> Vec<Surface<'_>> {
        if window != WINDOW {
            return Vec::new();
        }
        let mut all = Vec::new();
        if let Some((view, alpha, mask)) = self.before {
            all.push(Surface { view, rect: CONTENT, radius: 0.0, alpha, opaque: true, serial: self.serial, mask });
        }
        all.push(Surface { view: self.new.0, rect: CONTENT, radius: 0.0, alpha: 1.0, opaque: true, serial: self.serial + 1, mask: self.new.1 });
        all
    }
}

fn solid(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4]) -> wgpu::Texture {
    let (w, h) = (CONTENT.w as u32, CONTENT.h as u32);
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tab"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &rgba.repeat((w * h) as usize),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    texture
}

fn pixel(px: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE.0 + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

/// A red ground under the window's content, then its pictures.
fn prims() -> Vec<Prim> {
    let red = Color::hex(0xFF0000);
    vec![
        Prim::Plate { id: "ground".into(), rect: RectF::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), style: PlateStyle::fill(0.0, red, red) },
        Prim::Content { window: WINDOW },
    ]
}

const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// The circle opens from the top of the content, under the new tab.
fn circle(radius: f32, inside: bool) -> TabMask {
    TabMask { x: 100.0, y: CONTENT.y, radius, inside }
}

#[test]
fn tab_mask_shows_the_new_screen_inside_the_circle_and_the_one_before_outside_it() {
    let Some((device, queue)) = offscreen::for_test() else {
        return;
    };
    let (green, blue) = (solid(&device, &queue, GREEN), solid(&device, &queue, BLUE));
    let (green, blue) = (green.create_view(&Default::default()), blue.create_view(&Default::default()));
    let prims = prims();
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(NoText));
    let draw = |r: &mut Renderer, surfaces: &Two| {
        r.render(&Scene { size: (SIZE.0 as f32, SIZE.1 as f32), scale: 1.0, wall: None, prims: &prims, surfaces });
        offscreen::read(&device, &queue, r.canvas().unwrap())
    };
    // Points well off the circle's soft edge: (100, 30) 10 px from its
    // middle, (150, 80) about 78 px.
    let (near, far) = ((100, 30), (150, 80));

    // The new screen alone, cut to a circle of 30 px.
    let px = draw(&mut r, &Two { before: None, new: (&green, Some(circle(30.0, true))), serial: 1 });
    assert_eq!(pixel(&px, near.0, near.1), GREEN, "inside the circle: the new tab's screen");
    assert_eq!(pixel(&px, far.0, far.1), RED, "outside it: not the new screen, what is under it");
    assert_eq!(pixel(&px, 20, 50), RED, "off the content: nothing of either");

    // The screen before under it, cut outside the same circle, dimmed.
    let both = Two { before: Some((&blue, 0.5, Some(circle(30.0, false)))), new: (&green, Some(circle(30.0, true))), serial: 10 };
    let px = draw(&mut r, &both);
    assert_eq!(pixel(&px, near.0, near.1), GREEN, "inside: the new screen, nothing of the one before");
    let [red, g, b, _] = pixel(&px, far.0, far.1);
    assert!(g < 8, "outside: nothing of the new screen: {:?}", pixel(&px, far.0, far.1));
    assert!((100..=155).contains(&b) && (100..=155).contains(&red), "outside: the screen before, half opaque over the ground: {:?}", pixel(&px, far.0, far.1));

    // The edge moves as the pictures stay: the circle grows on the same serials.
    let wider = Two { before: Some((&blue, 0.5, Some(circle(90.0, false)))), new: (&green, Some(circle(90.0, true))), serial: 10 };
    let px = draw(&mut r, &wider);
    assert_eq!(pixel(&px, far.0, far.1), GREEN, "the circle grew past it with the pictures unchanged: drawn again");

    // No cut: the picture as it always was.
    let px = draw(&mut r, &Two { before: None, new: (&green, None), serial: 20 });
    assert_eq!(pixel(&px, far.0, far.1), GREEN, "no mask: all of the picture");
    assert_eq!(pixel(&px, near.0, near.1), GREEN);
}
