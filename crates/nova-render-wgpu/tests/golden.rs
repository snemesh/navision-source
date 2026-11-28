// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Golden pictures: the shell's scenes drawn by nova-render (GLES, as
//! NovaOS draws them, on Mesa's software EGL) and by nova-render-wgpu (on a
//! software adapter, lavapipe or llvmpipe, whatever GPU the machine has: a
//! real one rounds its own way, and the tolerance holds for software only)
//! must agree pixel for pixel within a small tolerance. Skipped where either
//! software renderer is missing.
//!
//! `NOVA_SNAPSHOTS=dir` writes both pictures and their difference there.

#![cfg(target_os = "linux")]

mod golden_ref;

use nova_anim::RectF;
use nova_core::WindowId;
use nova_paint::{Prim, WallpaperLook};
use nova_render_wgpu::{offscreen, NoSurfaces, Renderer, Scene, SystemRaster, Wall};
use nova_shell_ui::{ShellInput, WinInfo};
use nova_theme::{Mode, Theme};

fn theme() -> Theme {
    Theme::from_json(include_str!("../../../design/tokens.json")).unwrap()
}

fn window(id: u64, frame: RectF, focused: bool) -> WinInfo {
    WinInfo {
        id: WindowId(id),
        frame,
        title: "Терминал".into(),
        app_id: "foot".into(),
        focused,
        maximized: false,
        fullscreen: false,
        decorated: true,
        strip: None,
        clear: false,
        shadow: true,
        input: frame,
        dialog: false,
        alpha: 1.0,
        shade: 0.0,
        scale: 1.0,
        lit: if focused { 1.0 } else { 0.0 },
        picture: false,
        spark: None,
        tabs: Vec::new(),
        tab_drop: None,
    }
}

/// The shell of one screen: two windows, the top bar, the dock.
fn shell(theme: &Theme, mode: Mode, size: (f32, f32)) -> Vec<Prim> {
    let windows = [window(1, RectF::new(80.0, 90.0, 560.0, 380.0), false), window(2, RectF::new(360.0, 200.0, 640.0, 420.0), true)];
    let input = ShellInput {
        windows: &windows,
        dock: true,
        workspaces: 3,
        clock: "02:05",
        date: "сб, 24 окт.",
        layout: "RU",
        blur: true,
        ..ShellInput::bare(size, RectF::new(0.0, 0.0, size.0, size.1), theme, mode, false)
    };
    nova_shell_ui::build(&input, &mut Mono).prims
}

/// Widths by letter count: both renderers get the same layout (the
/// client draws what the server laid out, with no say in it).
struct Mono;

impl nova_paint::Measure for Mono {
    fn text_width(&mut self, text: &str, style: &nova_paint::TextStyle) -> f32 {
        text.chars().count() as f32 * style.size * 0.55
    }
}

fn wall(theme: &Theme, mode: Mode) -> WallpaperLook {
    WallpaperLook::of(theme.chosen_wallpaper(), theme.palette(mode).wallpaper_base, mode)
}

/// How far two pictures are apart.
#[derive(Debug)]
struct Diff {
    /// The largest difference of a channel, 0–255.
    worst: u8,
    /// The mean difference over all channels.
    mean: f64,
    /// Share of pixels with a channel more than 2 apart.
    off: f64,
}

fn diff(a: &[u8], b: &[u8]) -> (Diff, Vec<u8>) {
    let mut worst = 0u8;
    let mut sum = 0u64;
    let mut off = 0usize;
    let mut picture = Vec::with_capacity(a.len());
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        let d = pa.iter().zip(pb).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
        worst = worst.max(d);
        sum += pa.iter().zip(pb).map(|(x, y)| u64::from(x.abs_diff(*y))).sum::<u64>();
        off += usize::from(d > 2);
        let v = d.saturating_mul(16);
        picture.extend_from_slice(&[v, v, v, 255]);
    }
    let n = (a.len() / 4).max(1);
    (Diff { worst, mean: sum as f64 / a.len().max(1) as f64, off: off as f64 / n as f64 }, picture)
}

fn snapshot(name: &str, px: &[u8], (w, h): (u32, u32)) {
    let Some(dir) = std::env::var_os("NOVA_SNAPSHOTS") else { return };
    let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(px).unwrap();
}

/// Draws `prims` both ways and compares; `None` when a GPU is missing.
fn compare(name: &str, prims: &[Prim], wall: Option<WallpaperLook>, size: (f32, f32), scale: f64) -> Option<Diff> {
    compare_dust(name, prims, wall, None, size, scale)
}

/// As [`compare`], the wallpaper with star dust twinkling at `dust`.
fn compare_dust(name: &str, prims: &[Prim], wall: Option<WallpaperLook>, dust: Option<f32>, size: (f32, f32), scale: f64) -> Option<Diff> {
    let px = ((f64::from(size.0) * scale).round() as u32, (f64::from(size.1) * scale).round() as u32);
    let Some(reference) = golden_ref::draw(prims, wall, dust, size, scale) else {
        eprintln!("skipped: no software EGL for nova-render");
        return None;
    };
    let (device, queue) = offscreen::software_for_test()?;
    eprintln!("{name}: drawn on {}", offscreen::software_adapter().unwrap_or("?"));
    let mut r = Renderer::new(&device, &queue, wgpu::TextureFormat::Rgba8Unorm, Box::new(SystemRaster::new("Inter", "JetBrains Mono")));
    r.render(&Scene { size, scale, wall: wall.map(|look| Wall { look, phase: 0.0, dust: dust.is_some(), time: dust.unwrap_or(0.0) }.into()), prims, surfaces: &NoSurfaces });
    let ours = offscreen::read(&device, &queue, r.canvas()?);
    let (d, picture) = diff(&reference, &ours);
    snapshot(&format!("{name}-novaos"), &reference, px);
    snapshot(&format!("{name}-wgpu"), &ours, px);
    snapshot(&format!("{name}-diff"), &picture, px);
    eprintln!("{name}: {d:?}");
    Some(d)
}

#[test]
fn the_shell_looks_the_same() {
    let theme = theme();
    for (mode, tag) in [(Mode::Light, "light"), (Mode::Dark, "dark")] {
        for scale in [1.0, 2.0] {
            let size = (1280.0, 800.0);
            let Some(d) = compare(&format!("shell-{tag}-{scale}"), &shell(&theme, mode, size), Some(wall(&theme, mode)), size, scale) else { return };
            // On lavapipe/llvmpipe: worst 3, mean 0.07, off 5e-6 (2026-11-12).
            assert!(d.off < 0.001 && d.mean < 0.2 && d.worst < 16, "{tag} at {scale}: {d:?}");
        }
    }
}

#[test]
fn the_star_dust_looks_the_same() {
    let theme = theme();
    for (mode, tag) in [(Mode::Light, "light"), (Mode::Dark, "dark")] {
        for scale in [1.0, 1.5, 2.0] {
            let size = (1280.0, 800.0);
            // Bare wallpaper: every star shows, the twinkling ones partway.
            let Some(d) = compare_dust(&format!("dust-{tag}-{scale}"), &[], Some(wall(&theme, mode)), Some(3.7), size, scale) else { return };
            // On lavapipe/llvmpipe: worst 2, mean 0.04, off 0 (2026-11-12);
            // stars dimmed to 85 % make worst 10–24 and off 0.1 %.
            assert!(d.off < 0.0005 && d.mean < 0.1 && d.worst < 8, "{tag} at {scale}: {d:?}");
        }
    }
}

#[test]
fn text_fog_looks_the_same_in_both_renderers() {
    let style = nova_paint::TextStyle { size: 24.0, weight: 500, color: nova_theme::Color::WHITE,
        mono: false, read: 0, tracking: 0.0, italic: false };
    for scale in [1.0, 1.5, 2.0] {
        for blur in [0.0, 0.25, 4.0, 9.0] {
            let prims = [Prim::TextEffect { blur }, Prim::Opacity(0.8),
                Prim::Text { pos: (40.0, 35.0), text: "Туман Fog 👍".into(), style },
                Prim::TextEffect { blur: 0.0 }];
            let Some(d) = compare(&format!("text-fog-{scale}-{blur}"), &prims, None, (300.0, 120.0), scale) else { return };
            // Two RGBA8 convolution targets may round a texel by one on each pass.
            assert!(d.worst <= 3 && d.mean < 0.2, "scale {scale}, sigma {blur}: {d:?}");
        }
    }
}
