// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The marked-up picture as a PNG: the crop (or the canvas grown past the
//! picture, the backdrop there), with every mark drawn at the picture's
//! own resolution by the same code the window draws with.

use crate::{
    geom::RectF,
    image::{encode_png, Image},
    mark::{Mark, Shape},
    raster::{draw_mark, spotlight, Fonts, Xf},
};
use std::sync::Arc;
use tiny_skia::{IntSize, Pixmap};

/// What saving needs, taken from the document at once (saving runs on a
/// thread of its own).
#[derive(Debug, Clone)]
pub struct Export {
    pub image: Arc<Image>,
    pub marks: Vec<Mark>,
    /// What is kept: a part of the picture, or more than it.
    pub crop: RectF,
    pub unit: f32,
    /// Past the picture's edges (premultiplied RGBA).
    pub backdrop: [u8; 4],
}

/// The kept area with its marks: (width, height, premultiplied RGBA).
pub fn render(e: &Export, fonts: &mut Fonts) -> (u32, u32, Vec<u8>) {
    let img = &e.image;
    let (x0, y0) = (e.crop.x.round() as i64, e.crop.y.round() as i64);
    let (w, h) = (e.crop.w.round().max(1.0) as u32, e.crop.h.round().max(1.0) as u32);
    let mut px = e.backdrop.repeat((w * h) as usize);
    // The picture's part of it, row by row.
    let (ix0, ix1) = (x0.max(0), (x0 + w as i64).min(img.width as i64));
    for y in y0.max(0)..(y0 + h as i64).min(img.height as i64) {
        if ix1 <= ix0 {
            break;
        }
        let src = ((y * img.width as i64 + ix0) * 4) as usize;
        let dst = (((y - y0) * w as i64 + ix0 - x0) * 4) as usize;
        let n = ((ix1 - ix0) * 4) as usize;
        px[dst..dst + n].copy_from_slice(&img.rgba[src..src + n]);
    }
    let size = IntSize::from_wh(w, h).expect("a crop is never empty");
    let mut pm = Pixmap::from_vec(px, size).expect("the pixels fit the size");
    let xf = Xf { k: 1.0, dx: -(x0 as f32), dy: -(y0 as f32) };
    // Spotlights dim the picture under the marks, their holes cut together.
    let holes: Vec<RectF> = e.marks.iter().filter_map(|m| if let Shape::Spot(r) = m.shape { Some(xf.r(r)) } else { None }).collect();
    if let Some(dim) = (!holes.is_empty()).then(|| spotlight(w, h, &holes, SPOT_RADIUS * e.unit)).flatten() {
        pm.draw_pixmap(0, 0, dim.as_ref(), &tiny_skia::PixmapPaint::default(), tiny_skia::Transform::identity(), None);
    }
    for m in &e.marks {
        draw_mark(&mut pm, m, e.unit, xf, img, fonts);
    }
    (w, h, pm.take())
}

/// How round a spotlight's hole is, in points.
pub const SPOT_RADIUS: f32 = 8.0;

/// The result as PNG bytes.
pub fn png(e: &Export, fonts: &mut Fonts) -> Result<Vec<u8>, String> {
    let (w, h, px) = render(e, fonts);
    encode_png(w, h, &px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mark::{Shape, Width, PALETTE};

    #[test]
    fn the_crop_is_cut_and_marks_land_where_they_were() {
        let img = Image { width: 100, height: 80, rgba: [255u8, 255, 255, 255].repeat(100 * 80) };
        let line = Mark { id: 1, rev: 1, shape: Shape::Line { from: (20.0, 40.0), to: (90.0, 40.0) }, color: PALETTE[0].1, width: Width::Medium };
        let e = Export { image: Arc::new(img), marks: vec![line], crop: RectF::new(10.0, 20.0, 60.0, 40.0), unit: 1.0, backdrop: [0, 0, 0, 0] };
        let (w, h, px) = render(&e, &mut Fonts::new("Inter"));
        assert_eq!((w, h), (60, 40));
        // The line at y = 40 of the picture is at 20 of the crop.
        let at = |x: u32, y: u32| px[((y * w + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(30, 20), vec![0xFF, 0x3B, 0x30, 255]);
        assert_eq!(at(30, 2), vec![255, 255, 255, 255]);
        let bytes = png(&e, &mut Fonts::new("Inter")).unwrap();
        let path = std::env::temp_dir().join(format!("nova-shot-export-{}.png", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(crate::image::png_size(&path).unwrap(), (60, 40));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_spotlight_dims_the_picture_around_it_and_marks_stay_bright() {
        let img = Image { width: 100, height: 60, rgba: [255u8, 255, 255, 255].repeat(6000) };
        let spot = Mark { id: 1, rev: 1, shape: Shape::Spot(RectF::new(20.0, 10.0, 40.0, 30.0)), color: PALETTE[0].1, width: Width::Medium };
        let line = Mark { id: 2, rev: 1, shape: Shape::Line { from: (70.0, 50.0), to: (95.0, 50.0) }, color: PALETTE[0].1, width: Width::Medium };
        let e = Export { image: Arc::new(img), marks: vec![spot, line], crop: RectF::new(0.0, 0.0, 100.0, 60.0), unit: 1.0, backdrop: [0, 0, 0, 0] };
        let (w, _, px) = render(&e, &mut Fonts::new("Inter"));
        let at = |x: u32, y: u32| px[((y * w + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(40, 25), vec![255, 255, 255, 255], "in the light");
        assert!(at(5, 5)[0] < 140, "dimmed: {:?}", at(5, 5));
        assert_eq!(at(85, 50), vec![0xFF, 0x3B, 0x30, 255], "a mark outside it stays bright");
    }

    #[test]
    fn a_grown_canvas_keeps_the_picture_in_its_place_and_fills_the_rest() {
        let img = Image { width: 20, height: 10, rgba: [255u8, 255, 255, 255].repeat(200) };
        let line = Mark { id: 1, rev: 1, shape: Shape::Line { from: (10.0, -20.0), to: (10.0, 5.0) }, color: PALETTE[0].1, width: Width::Medium };
        let e = Export { image: Arc::new(img), marks: vec![line], crop: RectF::new(-5.0, -30.0, 30.0, 40.0), unit: 1.0, backdrop: [0, 0, 255, 255] };
        let (w, h, px) = render(&e, &mut Fonts::new("Inter"));
        assert_eq!((w, h), (30, 40));
        let at = |x: u32, y: u32| px[((y * w + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(1, 1), vec![0, 0, 255, 255], "the backdrop");
        assert_eq!(at(7, 35), vec![255, 255, 255, 255], "the picture, 5 right and 30 down");
        assert_eq!(at(15, 15), vec![0xFF, 0x3B, 0x30, 255], "the line past the picture");
    }
}
