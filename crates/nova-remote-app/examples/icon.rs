// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The app's icon, drawn from NovaOS's own orb: `cargo run -p
//! nova-remote-app --example icon -- OUT.png` writes it 1024 px square, on
//! the tile a Mac gives app icons (scripts/remote-mac-app makes the .icns).

use nova_paint::{OrbChannels, OrbPhase, OrbView};
use nova_raster::tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, PixmapPaint, Point, SpreadMode, Transform,
};

/// The canvas, and the tile on it as macOS's icon grid lays it out.
const SIZE: u32 = 1024;
const TILE: f32 = 824.0;
const RADIUS: f32 = 185.0;
/// The orb on the tile.
const ORB: u32 = 860;

fn tile() -> Option<nova_raster::tiny_skia::Path> {
    let (x, y, w, r) = ((SIZE as f32 - TILE) / 2.0, (SIZE as f32 - TILE) / 2.0, TILE, RADIUS);
    // A rounded square; the curve's handles at 0.55 of the radius.
    let k = r * 0.552;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + w - r);
    pb.cubic_to(x + w, y + w - r + k, x + w - r + k, y + w, x + w - r, y + w);
    pb.line_to(x + r, y + w);
    pb.cubic_to(x + r - k, y + w, x, y + w - r + k, x, y + w - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "icon.png".into());
    let mut icon = Pixmap::new(SIZE, SIZE).expect("a canvas");
    let top = (SIZE as f32 - TILE) / 2.0;
    let shader = LinearGradient::new(
        Point::from_xy(0.0, top),
        Point::from_xy(0.0, top + TILE),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(0x24, 0x2a, 0x3d, 0xff)),
            GradientStop::new(1.0, Color::from_rgba8(0x0b, 0x0d, 0x14, 0xff)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .expect("a gradient");
    let paint = Paint { shader, anti_alias: true, ..Paint::default() };
    icon.fill_path(&tile().expect("the tile"), &paint, FillRule::Winding, Transform::identity(), None);

    let view = OrbView {
        phase: OrbPhase::Recording,
        level: 0.35,
        time: 3.7,
        opacity: 1.0,
        motion: false,
        channels: OrbChannels { level: 0.35, flow: 0.35, time: 3.7, ..OrbChannels::reduced(OrbPhase::Recording) },
    };
    let orb = nova_raster::orb::pixmap(&view, ORB);
    let at = ((SIZE - ORB) / 2) as i32;
    icon.draw_pixmap(at, at, orb.as_ref(), &PixmapPaint::default(), Transform::identity(), None);
    icon.save_png(&out).expect("the icon written");
    println!("{out}");
}
