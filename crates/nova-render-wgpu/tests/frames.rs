// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The renderer on a real (or software) GPU: frames draw, draw only what
//! changed, and nothing at all when nothing did. Skipped without an adapter.

use nova_anim::RectF;
use nova_paint::{BackdropStyle, Bitmap, Icon, PlateStyle, Prim, ShadowStyle, TextStyle, WallpaperLook};
use nova_render_wgpu::{offscreen, NoSurfaces, Pixels, Raster, Renderer, Scene, TextPixels, Wall};
use nova_theme::{Color, WallStyle};

/// Text as a box of white coverage 7 px a letter, icons as a solid square.
struct Boxes;

impl Raster for Boxes {
    fn text(&mut self, text: &str, style: &TextStyle, scale: f64, paint: Option<[u8; 4]>, _: u32) -> TextPixels {
        let w = (text.chars().count() as f64 * 7.0 * scale) as u32;
        let h = (f64::from(style.size) * scale) as u32;
        let px = paint.unwrap_or([255; 4]);
        TextPixels { pixels: Pixels { rgba: px.repeat((w * h) as usize), size: (w, h) }, own_colours: false }
    }
    fn icon_px(&self, size: f32, scale: f64) -> u32 {
        (f64::from(size) * scale).round() as u32
    }
    fn icon(&mut self, _: Icon, px: u32, color: Color) -> Option<Pixels> {
        let [r, g, b, a] = color.to_rgba8();
        Some(Pixels { rgba: [r, g, b, a].repeat((px * px) as usize), size: (px, px) })
    }
}

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
        offscreen::for_test()
}

fn wall() -> Wall {
    let c = [0x3A6FD8, 0x8A5CF0, 0xF2A97E, 0xE88BB5, 0xF6F1FF].map(Color::hex);
    Wall { look: WallpaperLook::new(WallStyle::Satin, Color::hex(0x101020), &c, false), phase: 0.0, dust: false, time: 0.0 }
}

fn shell(clock: &str) -> Vec<Prim> {
    let glass = BackdropStyle::frosted(14.0, 24.0, 1.6, Color::rgba(0.9, 0.9, 0.95, 1.0));
    let plate = PlateStyle { rim: Color::rgba(1.0, 1.0, 1.0, 0.6), ring: Color::rgba(0.0, 0.0, 0.0, 0.2), ..PlateStyle::fill(14.0, Color::rgba(1.0, 1.0, 1.0, 0.55), Color::rgba(1.0, 1.0, 1.0, 0.45)) };
    let shadow = ShadowStyle { radius: 14.0, offset_y: 10.0, blur: 30.0, spread: 0.0, color: Color::rgba(0.0, 0.0, 0.0, 0.3) };
    let text = TextStyle { size: 13.0, weight: 600, color: Color::rgba(0.0, 0.0, 0.0, 1.0), mono: false, read: 0, tracking: 0.0, italic: false };
    vec![
        Prim::Shadow { id: Prim::shadow_id("win", 0), frame: RectF::new(80.0, 60.0, 300.0, 200.0), style: shadow },
        Prim::Plate { id: "win".into(), rect: RectF::new(80.0, 60.0, 300.0, 200.0), style: PlateStyle::fill(14.0, Color::WHITE, Color::hex(0xF0F0F5)) },
        Prim::Bitmap { rect: RectF::new(100.0, 100.0, 32.0, 32.0), bitmap: Bitmap::new(2, 2, [255u8, 0, 0, 255].repeat(4)), src: None },
        Prim::Backdrop { id: "bar".into(), rect: RectF::new(0.0, 0.0, 480.0, 32.0), style: glass },
        Prim::Plate { id: "bar".into(), rect: RectF::new(0.0, 0.0, 480.0, 32.0), style: plate },
        Prim::Text { pos: (400.0, 9.0), text: clock.into(), style: text },
        Prim::Icon { rect: RectF::new(10.0, 8.0, 16.0, 16.0), icon: Icon::Search, color: Color::rgba(0.0, 0.0, 0.0, 1.0) },
    ]
}

/// The canvas as a PNG in `$NOVA_SNAPSHOTS`, when it is set: to look at.
fn snapshot(name: &str, px: &[u8], (w, h): (u32, u32)) {
    let Some(dir) = std::env::var_os("NOVA_SNAPSHOTS") else { return };
    let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

fn pixel(px: &[u8], w: u32, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * w + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

#[test]
fn a_frame_draws_and_only_what_changed_is_drawn_again() {
    let Some((device, queue)) = gpu() else { return };
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(Boxes));
    let prims = shell("12:00");
    let scene = |prims| Scene { size: (480.0, 300.0), scale: 1.0, wall: Some(wall().into()), prims, surfaces: &NoSurfaces };
    let damage = r.render(&scene(&prims));
    assert_eq!(damage.len(), 1, "the first frame draws all of it: {damage:?}");
    let px = offscreen::read(&device, &queue, r.canvas().unwrap());
    snapshot("frame", &px, (480, 300));
    assert_eq!(pixel(&px, 480, 230, 200)[3], 255, "the window is opaque");
    assert_eq!(pixel(&px, 480, 116, 116), [255, 0, 0, 255], "the bitmap, its pixels as they are");
    assert_eq!(pixel(&px, 480, 470, 290)[3], 255, "the wallpaper under everything");

    assert!(r.render(&scene(&prims)).is_empty(), "nothing changed: nothing drawn");
    let stats = r.stats();
    assert_eq!(stats.blurs_made, 1, "the bar's glass was blurred once");

    let next = shell("12:01");
    let damage = r.render(&scene(&next));
    assert!(!damage.is_empty() && damage.iter().all(|d| d.y < 120), "only the bar and its glass: {damage:?}");
    assert_eq!(r.stats().blurs_made, 1, "a change over the glass makes its blur again");
}

#[test]
fn a_bigger_screen_starts_over() {
    let Some((device, queue)) = gpu() else { return };
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Bgra8UnormSrgb, Box::new(Boxes));
    let prims = shell("12:00");
    let a = Scene { size: (480.0, 300.0), scale: 1.0, wall: None, prims: &prims, surfaces: &NoSurfaces };
    r.render(&a);
    let b = Scene { size: (480.0, 300.0), scale: 2.0, wall: None, prims: &prims, surfaces: &NoSurfaces };
    assert_eq!(r.render(&b), vec![nova_render_wgpu::geom::Px::new(0, 0, 960, 600)]);
    assert_eq!(r.canvas().unwrap().format(), wgpu::TextureFormat::Bgra8Unorm, "blended in encoded values, as NovaOS");
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: 960, height: 600, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bgra8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    r.present(&target.create_view(&Default::default()), wgpu::TextureFormat::Bgra8UnormSrgb);
    let canvas = offscreen::read(&device, &queue, r.canvas().unwrap());
    let shown = offscreen::read(&device, &queue, &target);
    let worst = canvas.iter().zip(&shown).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(worst <= 1, "an sRGB target shows the canvas's bytes: off by {worst}");
}

#[test]
fn a_new_theme_opens_over_the_old_frame_outside_a_growing_circle() {
    use nova_render_wgpu::Uncover;
    let Some((device, queue)) = gpu() else { return };
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(Boxes));
    let fill = |c: u32| vec![Prim::Plate { id: "all".into(), rect: RectF::new(0.0, 0.0, 200.0, 100.0), style: PlateStyle::fill(0.0, Color::hex(c), Color::hex(c)) }];
    let (old, new) = (fill(0xFF0000), fill(0x0000FF));
    let scene = |prims| Scene { size: (200.0, 100.0), scale: 1.0, wall: None, prims, surfaces: &NoSurfaces };
    r.render(&scene(&old));
    r.keep_old();
    r.render(&scene(&new));
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: 200, height: 100, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let shown = |r: &mut Renderer, uncover| {
        r.uncover(uncover);
        r.present(&view, wgpu::TextureFormat::Rgba8Unorm);
        offscreen::read(&device, &queue, &target)
    };
    let px = shown(&mut r, Some(Uncover::Circle { x: 50.0, y: 50.0, radius: 20.0 }));
    assert_eq!(pixel(&px, 200, 50, 50), [0, 0, 255, 255], "inside the circle: the new theme");
    assert_eq!(pixel(&px, 200, 150, 50), [255, 0, 0, 255], "outside it: the old frame still");
    let px = shown(&mut r, Some(Uncover::Fade(0.5)));
    let [red, _, blue, _] = pixel(&px, 200, 150, 50);
    assert!((100..=155).contains(&red) && (100..=155).contains(&blue), "half faded: {red} {blue}");
    let px = shown(&mut r, None);
    assert_eq!(pixel(&px, 200, 150, 50), [0, 0, 255, 255], "open: the old frame is gone");
}

// T63i: a program's Wallpaper of 20000×10 points (the daemon passes the
// program's own backdrop, T63b): its miniature is baked no bigger than the
// GPU takes, scaled down into its place, and the frame draws, not fails
// wgpu's check of the texture's size.
#[test]
fn a_wallpaper_wider_than_the_gpu_takes_still_draws() {
    let Some((device, queue)) = gpu() else { return };
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(Boxes));
    let max = device.limits().max_texture_dimension_2d;
    let wide = 20000.0_f32.max(max as f32 + 1.0);
    let prims = vec![Prim::Wallpaper { id: "wide".into(), rect: RectF::new(0.0, 0.0, wide, 10.0), radius: 0.0, look: wall().look }];
    let scene = Scene { size: (480.0, 300.0), scale: 1.0, wall: None, prims: &prims, surfaces: &NoSurfaces };
    assert!(!r.render(&scene).is_empty(), "the frame draws");
    let px = offscreen::read(&device, &queue, r.canvas().unwrap());
    assert_eq!(pixel(&px, 480, 240, 5)[3], 255, "the wallpaper's miniature in its place");
    assert!(r.render(&scene).is_empty(), "the same frame again: nothing drawn, the miniature kept");
}
