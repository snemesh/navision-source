// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Original VOX liquid-paint geometry and SVG filters, without a WebView:
//! the orb of an [`OrbView`] as pixels ([`pixmap`]). Several milliseconds
//! of CPU a frame, so it is rasterized on a thread of its own ([`OrbRasterizer`]).
mod worker;

use nova_paint::{OrbChannels, OrbPhase, OrbView};
use resvg::{tiny_skia, usvg};
use std::fmt::Write;
pub use worker::{OrbRasterizer, Pixels};

/// One paint of the orb: hue, blob size, drift, spin, and its blob's shape.
type Paint = (f32, f32, f32, f32, [[f32; 4]; 3]);

const PAINTS: [Paint; 4] = [
    (
        200.,
        62.,
        0.,
        8.,
        [
            [2., 0.12, 0.45, 0.],
            [3., 0.08, -0.6, 2.1],
            [5., 0.04, 0.8, 4.],
        ],
    ),
    (
        318.,
        42.,
        34.,
        -13.,
        [
            [2., 0.16, 0.55, 1.2],
            [3., 0.09, -0.5, 3.6],
            [4., 0.05, 0.7, 0.9],
        ],
    ),
    (
        258.,
        38.,
        42.,
        17.,
        [
            [2., 0.18, -0.5, 2.7],
            [4., 0.08, 0.65, 5.],
            [5., 0.04, -0.9, 1.6],
        ],
    ),
    (
        168.,
        28.,
        48.,
        22.,
        [
            [2., 0.2, 0.6, 0.5],
            [3., 0.1, -0.75, 1.8],
            [6., 0.05, 1., 3.2],
        ],
    ),
];
fn blob(radius: f32, time: f32, harmonics: [[f32; 4]; 3], energy: f32) -> String {
    let mut path = String::with_capacity(1200);
    for i in 0..=72 {
        let theta = i as f32 / 72.0 * std::f32::consts::TAU;
        let r = radius
            * (1.0
                + harmonics
                    .iter()
                    .map(|h| h[1] * energy * (h[0] * theta + h[2] * time + h[3]).sin())
                    .sum::<f32>());
        write!(
            path,
            "{}{:0.1} {:0.1}",
            if i == 0 { 'M' } else { 'L' },
            r * theta.cos(),
            r * theta.sin()
        )
        .unwrap();
    }
    path.push('Z');
    path
}
fn color(h: f32, s: f32, l: f32) -> String {
    // Emit sRGB because not every SVG parser accepts CSS Color 4 HSL syntax.
    let a = s / 100.0 * l.min(100.0 - l) / 100.0;
    let channel = |n: f32| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        ((l / 100.0 - a * (-1.0f32).max((k - 3.0).min(9.0 - k).min(1.0))) * 255.0)
            .round()
            .clamp(0., 255.) as u8
    };
    format!("#{:02x}{:02x}{:02x}", channel(0.), channel(8.), channel(4.))
}
#[cfg(test)]
fn svg(view: &OrbView) -> String {
    document(view, false)
}
fn filter_region(path: &str, margin: f32) -> (f32, f32, f32, f32) {
    let values: Vec<f32> = path
        .split(|c: char| c.is_ascii_alphabetic() || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap())
        .collect();
    let (mut x0, mut y0, mut x1, mut y1) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for xy in values.as_chunks::<2>().0 {
        x0 = x0.min(xy[0]);
        x1 = x1.max(xy[0]);
        y0 = y0.min(xy[1]);
        y1 = y1.max(xy[1]);
    }
    (
        x0 - margin,
        y0 - margin,
        x1 - x0 + margin * 2.,
        y1 - y0 + margin * 2.,
    )
}
fn document(view: &OrbView, optimized: bool) -> String {
    let s = if view.motion {
        view.channels
    } else {
        OrbChannels::reduced(view.phase)
    };
    let t = s.time;
    let speaking = view.phase == OrbPhase::Recording;
    let busy = view.phase == OrbPhase::Processing;
    let idle = !speaking && !busy;
    let energy = s.energy * if speaking { 0.4 + s.flow * 2.4 } else { 1.0 };
    let pump = if speaking { s.flow * 0.22 } else { 0.0 };
    let bound_e = if speaking {
        (s.flow - 0.25).max(0.0) * 2.6
    } else if busy {
        0.45
    } else {
        0.06
    };
    let boundary = blob(
        90.,
        t * 0.5,
        [
            [3., 0.045, 0.32, 0.],
            [4., 0.03, -0.24, 2.2],
            [6., 0.02, 0.4, 4.4],
        ],
        bound_e,
    );
    // orb-defs.svg is VOX's OrbHTML.swift at 2d9c75164d35 (its repository: crates/nova-voxd/UPSTREAM.md);
    // the note stays here, not in the file: the file is a string of every program that draws the orb.
    let mut defs = include_str!("orb-defs.svg")
        .replace("@boundary@", &boundary)
        .replace("@displacement@", &format!("{:0.1}", 12. + s.flow * 92.));
    if optimized {
        let (x, y, w, h) = filter_region(&boundary, 21.);
        defs = defs.replace(r#"id="vx-maskblur" x="-30%" y="-30%" width="160%" height="160%""#,
            &format!(r#"id="vx-maskblur" filterUnits="userSpaceOnUse" x="{x}" y="{y}" width="{w}" height="{h}""#));
    }
    let sat = (s.sat + s.level * 10.).min(100.);
    let lit = 54. + s.level * 20. + s.kick * 8.;
    for (i, p) in PAINTS.iter().enumerate() {
        defs = defs
            .replace(
                &format!("@p{i}s0@"),
                &color(p.0 + s.hue_shift, sat, (lit + 8.).min(76.)),
            )
            .replace(
                &format!("@p{i}s1@"),
                &color(p.0 + s.hue_shift + 40., sat - 6., (lit - 12.).max(38.)),
            );
    }
    for (i, hue) in [0., 75., -70.].iter().enumerate() {
        defs = defs.replace(
            &format!("@a{i}@"),
            &color(210. + s.hue_shift + hue, 95., 64.),
        );
    }
    // CSS saturate() brightness() from paintChrome, expressed as SVG primitives.
    let scale = if speaking {
        1. + s.level * 0.12 + s.kick * 0.06
    } else {
        1. + s.level * 0.04
    };
    let saturation = 1.05 + s.level * 0.35;
    let brightness = 1. + s.level * 0.12 + s.kick * 0.08;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="300" viewBox="-150 -150 300 300">{defs}<defs><filter id="chrome" x="-40%" y="-40%" width="180%" height="180%" color-interpolation-filters="sRGB"><feColorMatrix type="saturate" values="{saturation}"/><feComponentTransfer><feFuncR type="linear" slope="{brightness}"/><feFuncG type="linear" slope="{brightness}"/><feFuncB type="linear" slope="{brightness}"/></feComponentTransfer></filter></defs><g transform="scale({scale})" filter="url(#chrome)"><g style="mix-blend-mode:screen">"#
    );
    for (i, (ph, orb, off, radius)) in [
        (0., 14., 4., 118.),
        (2.1, -19., 5., 114.),
        (4.2, 24., 6., 110.),
    ]
    .iter()
    .enumerate()
    {
        let r = radius
            * (1. + 0.05 * (t * 1.1 + ph).sin())
            * (1. + s.level * 0.12 + s.kick * 0.03)
            * (0.94 + 0.06 * s.glow);
        let angle = (t * orb + ph * 60.) % 360.;
        let opacity = 0.22 * s.glow + s.level * 0.22 + s.kick * 0.1;
        write!(out,r#"<circle r="{r:.1}" fill="url(#vx-aura{i})" transform="rotate({angle}) translate({off} 0)" opacity="{opacity}"/>"#).unwrap();
    }
    let wob = (t * 0.5).sin() * 10. + (t * 0.17 + 1.3).sin() * 6.;
    let bscale = 1. + 0.024 * (t * 0.9).sin() * if idle { 1. } else { 0.35 };
    write!(out,r#"</g><g mask="url(#vx-softclip)"><g filter="url(#vx-liquid)"><g style="isolation:isolate" transform="rotate({wob:.2}) scale({bscale:.4})">"#).unwrap();
    for (i, p) in PAINTS.iter().enumerate() {
        let i_f = i as f32;
        let a = p.2 * s.off_mul * 0.55;
        let x = a * ((t * (0.11 + i_f * 0.03) + i_f * 1.7).sin() + 0.5 * (t * 0.23 - i_f).sin());
        let y =
            a * ((t * (0.13 + i_f * 0.025) - i_f * 1.1).cos() + 0.5 * (t * 0.19 + i_f * 2.).sin());
        let angle = (t * p.3 * 0.35) % 360.;
        let path = blob(p.1 * (1. + pump), t, p.4, energy);
        let (glow_id, body_id) = if optimized {
            for (name, sigma) in [("glow", 14.), ("body", 6.)] {
                let (fx, fy, fw, fh) = filter_region(&path, sigma * 3.5);
                write!(out,r#"<defs><filter id="{name}{i}" filterUnits="userSpaceOnUse" x="{fx}" y="{fy}" width="{fw}" height="{fh}"><feGaussianBlur stdDeviation="{sigma}"/></filter></defs>"#).unwrap();
            }
            (format!("glow{i}"), format!("body{i}"))
        } else {
            ("vx-glowf".into(), "vx-bodyf".into())
        };
        write!(out,r#"<g transform="translate({x:.1} {y:.1}) rotate({angle:.1})"><path d="{path}" fill="url(#vx-p{i})" opacity=".6" filter="url(#{glow_id})" style="mix-blend-mode:screen"/><path d="{path}" fill="url(#vx-p{i})" opacity=".7" filter="url(#{body_id})" style="mix-blend-mode:screen"/></g>"#).unwrap();
    }
    let mut core_r = 24. + s.level * 28. + s.kick * 16.;
    let mut core_o = 0.18 + s.level * 0.5 + s.kick * 0.3;
    if busy {
        core_r += ((t * 2.1).sin() + (t * 3.4 + 1.3).sin()) * 5.;
        core_o += 0.14 + 0.1 * (t * 1.7).sin();
    }
    write!(out,r#"</g></g><circle r="{core_r:.1}" fill="url(#vx-coreglow)" opacity="{}" style="mix-blend-mode:screen"/><circle r="96" fill="url(#vx-gloss)" opacity="0.5"/></g></g></svg>"#,core_o.min(1.)).unwrap();
    if optimized {
        out = out.replace(r#"id="chrome" x="-40%" y="-40%" width="180%" height="180%""#,
            r#"id="chrome" filterUnits="userSpaceOnUse" x="-150" y="-150" width="300" height="300""#);
    }
    out
}

// resvg 0.48.1 multiplies displacement scale twice (filter/mod.rs passes
// scale_coordinates(fe.scale(), ...) and displacement_map.rs multiplies by
// fe.scale() again). Compensate only at this backend boundary; exported SVG
// keeps the original VOX scale. Revisit when upgrading the pinned renderer.
fn tree(view: &OrbView) -> usvg::Tree {
    backend_tree(document(view, true))
}
fn backend_tree(mut document: String) -> usvg::Tree {
    let start = document.find("in2=\"n\" scale=\"").unwrap() + "in2=\"n\" scale=\"".len();
    let end = start + document[start..].find('"').unwrap();
    let scale: f32 = document[start..end].parse().unwrap();
    document.replace_range(start..end, &format!("{:.6}", scale.sqrt()));
    usvg::Tree::from_str(&document, &usvg::Options::default()).expect("native VOX SVG")
}

/// VOX authors the orb on a 120px SVG canvas. Its soft filters are
/// band-limited; rasterize that intermediate once at its authored size and
/// let the GPU sample it at output scale. HiDPI must not quadruple eight
/// CPU blur passes. Geometry, animation and logical screen size stay intact.
pub fn pixel_size(output_px: u32) -> u32 {
    output_px.clamp(1, 120)
}

/// The orb of `view` as `px`×`px` pixels ([`pixel_size`]), premultiplied RGBA.
pub fn pixmap(view: &OrbView, px: u32) -> tiny_skia::Pixmap {
    let tree = tree(view);
    let mut pixmap = tiny_skia::Pixmap::new(px, px).expect("orb dimensions");
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(px as f32 / 300., px as f32 / 300.),
        &mut pixmap.as_mut(),
    );
    pixmap
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "manual renderer benchmark"]
    fn benchmark_orb_frames() {
        for output_px in [130, 260] {
            for level in [0.0, 0.28, 0.65, 1.0] {
                let mut channels = OrbChannels::reduced(OrbPhase::Recording);
                channels.level = level;
                channels.flow = level;
                channels.kick = level;
                channels.time = 3.7;
                let mut view = OrbView {
                    phase: OrbPhase::Recording,
                    motion: true,
                    channels,
                    ..Default::default()
                };
                for reference in [true, false] {
                    let px = if reference {
                        output_px
                    } else {
                        pixel_size(output_px)
                    };
                    let mut samples = Vec::new();
                    for frame in 0..10 {
                        view.channels.time = 3.7 + frame as f32 / 60.;
                        let start = std::time::Instant::now();
                        let tree = if reference {
                            backend_tree(svg(&view))
                        } else {
                            tree(&view)
                        };
                        let mut pix = tiny_skia::Pixmap::new(px, px).unwrap();
                        resvg::render(
                            &tree,
                            tiny_skia::Transform::from_scale(px as f32 / 300., px as f32 / 300.),
                            &mut pix.as_mut(),
                        );
                        samples.push(start.elapsed().as_secs_f64() * 1000.);
                    }
                    samples.sort_by(f64::total_cmp);
                    eprintln!(
                        "{} output={output_px}px level={level}: p50={:.2}ms p90={:.2}ms",
                        if reference { "before" } else { "after" },
                        samples[4],
                        samples[8]
                    );
                }
            }
        }
    }
    #[test]
    fn bounded_filters_and_intermediate_preserve_appearance() {
        for level in [0.0, 0.28, 0.65, 1.0] {
            let mut channels = OrbChannels::reduced(OrbPhase::Recording);
            channels.level = level;
            channels.flow = level;
            channels.time = 3.7;
            channels.kick = level;
            let view = OrbView {
                phase: OrbPhase::Recording,
                motion: true,
                channels,
                ..Default::default()
            };
            let mut before = tiny_skia::Pixmap::new(260, 260).unwrap();
            let mut after = before.clone();
            let transform = tiny_skia::Transform::from_scale(260. / 300., 260. / 300.);
            resvg::render(&backend_tree(svg(&view)), transform, &mut before.as_mut());
            resvg::render(&tree(&view), transform, &mut after.as_mut());
            let error: f64 = before
                .data()
                .iter()
                .zip(after.data())
                .map(|(a, b)| a.abs_diff(*b) as f64)
                .sum::<f64>()
                / before.data().len() as f64;
            eprintln!("level {level}: mean channel error={error:.4}/255");
            let mut low = tiny_skia::Pixmap::new(120, 120).unwrap();
            let start = std::time::Instant::now();
            resvg::render(
                &tree(&view),
                tiny_skia::Transform::from_scale(120. / 300., 120. / 300.),
                &mut low.as_mut(),
            );
            eprintln!("120px rendering: {:?}", start.elapsed());
            let mut up = tiny_skia::Pixmap::new(260, 260).unwrap();
            let paint = tiny_skia::PixmapPaint { quality: tiny_skia::FilterQuality::Bilinear, ..Default::default() };
            up.draw_pixmap(
                0,
                0,
                low.as_ref(),
                &paint,
                tiny_skia::Transform::from_scale(260. / 120., 260. / 120.),
                None,
            );
            let up_error: f64 = before
                .data()
                .iter()
                .zip(up.data())
                .map(|(a, b)| a.abs_diff(*b) as f64)
                .sum::<f64>()
                / before.data().len() as f64;
            eprintln!("120px upsampled: mean channel error={up_error:.4}/255");
            assert!(up_error < 1.5, "resampling changed the image: {up_error}");
            if let Ok(dir) = std::env::var("NOVA_ORB_PROOF") {
                up.save_png(format!("{dir}/upsampled-{level}.png")).unwrap();
            }
            assert!(error < 1.0, "filter bounds changed the image: {error}");
            if let Ok(dir) = std::env::var("NOVA_ORB_PROOF") {
                for (name, color) in [
                    ("dark", tiny_skia::Color::from_rgba8(32, 35, 55, 255)),
                    ("light", tiny_skia::Color::WHITE),
                ] {
                    let mut comparison = tiny_skia::Pixmap::new(520, 260).unwrap();
                    comparison.fill(color);
                    comparison.draw_pixmap(
                        0,
                        0,
                        before.as_ref(),
                        &tiny_skia::PixmapPaint::default(),
                        tiny_skia::Transform::identity(),
                        None,
                    );
                    comparison.draw_pixmap(
                        260,
                        0,
                        up.as_ref(),
                        &tiny_skia::PixmapPaint::default(),
                        tiny_skia::Transform::identity(),
                        None,
                    );
                    comparison
                        .save_png(format!("{dir}/compare-{level}-{name}.png"))
                        .unwrap();
                }
                before
                    .save_png(format!("{dir}/reference-{level}.png"))
                    .unwrap();
                after
                    .save_png(format!("{dir}/optimized-{level}.png"))
                    .unwrap();
            }
        }
    }
    #[test]
    fn svg_filters_render_transparent_liquid_at_all_scales() {
        for phase in [
            OrbPhase::Connecting,
            OrbPhase::Recording,
            OrbPhase::Processing,
        ] {
            for px in [130, 260] {
                let view = OrbView {
                    phase,
                    opacity: 1.0,
                    motion: true,
                    channels: OrbChannels::reduced(phase),
                    ..Default::default()
                };
                let document = svg(&view);
                assert!(!document.contains('@'));
                let tree = tree(&view);
                let mut pixmap = tiny_skia::Pixmap::new(px, px).unwrap();
                let start = std::time::Instant::now();
                resvg::render(
                    &tree,
                    tiny_skia::Transform::from_scale(px as f32 / 300., px as f32 / 300.),
                    &mut pixmap.as_mut(),
                );
                eprintln!("{phase:?} {px}px: {:?}", start.elapsed());
                assert!(pixmap.pixel(px / 2, px / 2).unwrap().alpha() > 50);
                // A core glow alone also has a nonzero center. Require real paint
                // coverage so a broken displacement map cannot pass this test.
                assert!(
                    pixmap.pixels().iter().filter(|p| p.alpha() > 150).count()
                        > (px * px / 100) as usize
                );
                assert_eq!(pixmap.pixel(0, 0).unwrap().alpha(), 0);
                if let Ok(dir) = std::env::var("NOVA_ORB_PROOF") {
                    pixmap
                        .save_png(format!("{dir}/{phase:?}-{px}.png"))
                        .unwrap();
                    std::fs::write(format!("{dir}/{phase:?}-{px}.svg"), &document).unwrap();
                    let mut background = tiny_skia::Pixmap::new(px, px).unwrap();
                    background.fill(tiny_skia::Color::from_rgba8(32, 35, 55, 255));
                    background.draw_pixmap(
                        0,
                        0,
                        pixmap.as_ref(),
                        &tiny_skia::PixmapPaint::default(),
                        tiny_skia::Transform::identity(),
                        None,
                    );
                    background
                        .save_png(format!("{dir}/{phase:?}-{px}-dark.png"))
                        .unwrap();
                }
            }
        }
        assert_eq!(pixel_size(0), 1);
        assert_eq!(pixel_size(80), 80);
        assert_eq!(pixel_size(130), 120);
        assert_eq!(pixel_size(260), 120);
    }
    #[test]
    fn reduced_motion_is_independent_of_live_audio_and_time() {
        let mut view = OrbView {
            phase: OrbPhase::Recording,
            ..Default::default()
        };
        let before = svg(&view);
        view.level = 1.0;
        view.time = 20.0;
        view.channels.time = 20.0;
        view.channels.kick = 1.0;
        assert_eq!(before, svg(&view));
    }
}
