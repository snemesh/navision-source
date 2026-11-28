// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! SNI's own pictures (`IconPixmap`, `a(iiay)`): ARGB32 in network byte
//! order, any number of sizes. The best size is taken and drawn into the
//! square asked for, as premultiplied RGBA.

use crate::tray::RawPixmap;
use resvg::tiny_skia::{FilterQuality, Pixmap, PixmapPaint, PixmapRef, Transform};

/// The largest side taken at all: a program cannot make the service
/// allocate gigabytes.
const MAX_SIDE: i32 = 1024;

/// The picture to draw `px` wide from: the smallest at least that big,
/// else the largest. Malformed pictures do not count.
pub fn best(pixmaps: &[RawPixmap], px: u32) -> Option<&RawPixmap> {
    let px = px as i32;
    let valid = pixmaps.iter().filter(|p| valid(p));
    let side = |p: &RawPixmap| p.width.max(p.height);
    valid.clone().filter(|p| side(p) >= px).min_by_key(|p| side(p)).or_else(|| valid.max_by_key(|p| side(p)))
}

fn valid(p: &RawPixmap) -> bool {
    p.width > 0 && p.height > 0 && p.width <= MAX_SIDE && p.height <= MAX_SIDE && p.argb.len() == p.width as usize * p.height as usize * 4
}

/// The pictures drawn `px` square, centred, premultiplied RGBA; `None`
/// when there is none or it is fully transparent.
pub fn draw(pixmaps: &[RawPixmap], px: u32) -> Option<Pixmap> {
    let raw = best(pixmaps, px)?;
    let rgba = premultiplied(&raw.argb);
    let (w, h) = (raw.width as u32, raw.height as u32);
    let source = PixmapRef::from_bytes(&rgba, w, h)?;
    let mut out = Pixmap::new(px, px)?;
    if (w, h) == (px, px) {
        out.data_mut().copy_from_slice(&rgba);
    } else {
        let s = px as f32 / w.max(h) as f32;
        let (dx, dy) = ((px as f32 - w as f32 * s) / 2.0, (px as f32 - h as f32 * s) / 2.0);
        let paint = PixmapPaint { quality: FilterQuality::Bicubic, ..Default::default() };
        out.draw_pixmap(0, 0, source, &paint, Transform::from_row(s, 0.0, 0.0, s, dx, dy), None);
    }
    out.pixels().iter().any(|p| p.alpha() > 0).then_some(out)
}

/// ARGB in network byte order to premultiplied RGBA.
pub fn premultiplied(argb: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(argb.len());
    for p in argb.as_chunks::<4>().0 {
        let a = u16::from(p[0]);
        let mul = |c: u8| ((u16::from(c) * a + 127) / 255) as u8;
        out.extend_from_slice(&[mul(p[1]), mul(p[2]), mul(p[3]), p[0]]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(side: i32, argb: [u8; 4]) -> RawPixmap {
        RawPixmap { width: side, height: side, argb: argb.repeat((side * side) as usize) }
    }

    #[test]
    fn byte_order_and_premultiplication() {
        assert_eq!(premultiplied(&[255, 0x3D, 0x7E, 0xFF]), [0x3D, 0x7E, 0xFF, 255], "opaque: the colour as is");
        assert_eq!(premultiplied(&[128, 255, 100, 0]), [128, 50, 0, 128]);
        assert_eq!(premultiplied(&[0, 255, 255, 255]), [0, 0, 0, 0]);
    }

    #[test]
    fn the_size_is_chosen_well() {
        let sizes = [solid(16, [255; 4]), solid(22, [255; 4]), solid(44, [255; 4]), solid(64, [255; 4])];
        assert_eq!(best(&sizes, 36).unwrap().width, 44, "the smallest at least as big");
        assert_eq!(best(&sizes, 22).unwrap().width, 22);
        assert_eq!(best(&sizes, 128).unwrap().width, 64, "none big enough: the largest");
        let broken = RawPixmap { width: 100, height: 100, argb: vec![0; 10] };
        assert_eq!(best(&[broken.clone(), solid(16, [255; 4])], 36).unwrap().width, 16, "a malformed picture is passed over");
        assert!(best(&[broken], 36).is_none());
        assert!(best(&[], 36).is_none());
    }

    #[test]
    fn pictures_are_scaled_into_the_square() {
        let blue = [255, 0x3D, 0x7E, 0xFF];
        let out = draw(&[solid(22, blue), solid(44, blue)], 36).unwrap();
        assert_eq!((out.width(), out.height()), (36, 36));
        let mid = out.pixel(18, 18).unwrap();
        assert_eq!((mid.red(), mid.green(), mid.blue(), mid.alpha()), (0x3D, 0x7E, 0xFF, 255));
        let exact = draw(&[solid(22, blue)], 22).unwrap();
        assert_eq!(&exact.data()[..4], &[0x3D, 0x7E, 0xFF, 255]);
    }

    #[test]
    fn a_wide_picture_is_centred() {
        let wide = RawPixmap { width: 20, height: 10, argb: [255u8, 255, 0, 0].repeat(200) };
        let out = draw(&[wide], 20).unwrap();
        assert_eq!(out.pixel(10, 0).unwrap().alpha(), 0, "empty above");
        assert_eq!(out.pixel(10, 10).unwrap().alpha(), 255);
        assert_eq!(out.pixel(10, 19).unwrap().alpha(), 0, "empty below");
    }

    #[test]
    fn a_transparent_picture_is_none() {
        assert!(draw(&[solid(22, [0, 255, 255, 255])], 22).is_none());
    }
}
