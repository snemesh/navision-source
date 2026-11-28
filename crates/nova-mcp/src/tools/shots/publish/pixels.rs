// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The pixels of a picture made fit for people: laid on an opaque colour,
//! a margin of that colour around it, parts pixelated as «Разметка»'s blur
//! does so that nothing in them can be read. Pictures are premultiplied
//! RGBA ([`nova_shot::Image`]).

use nova_anim::RectF;
use nova_shot::{
    export::{self, Export},
    mark::{Mark, Rgba, Shape, Width},
    Fonts, Image,
};
use std::sync::Arc;

/// `img` laid over the opaque colour `bg`: «over» on premultiplied pixels
/// (`src + bg × (1 − α)`), so a soft shadow or a rounded corner takes the
/// colour it lies on, not black. The result is opaque.
pub(super) fn over(img: &mut Image, bg: [u8; 3]) {
    for p in img.rgba.as_chunks_mut::<4>().0 {
        let rest = 255 - p[3] as u32;
        for (c, b) in p[..3].iter_mut().zip(bg) {
            *c = (*c as u32 + (b as u32 * rest + 127) / 255).min(255) as u8;
        }
        p[3] = 255;
    }
}

/// `img` with `by` pixels of `fill` (premultiplied) on every side.
pub(super) fn pad(img: Image, by: u32, fill: [u8; 4]) -> Image {
    if by == 0 {
        return img;
    }
    let (w, h) = (img.width + 2 * by, img.height + 2 * by);
    let mut rgba = fill.repeat((w * h) as usize);
    let row = (img.width * 4) as usize;
    for y in 0..img.height {
        let src = (y * img.width * 4) as usize;
        let dst = (((y + by) * w + by) * 4) as usize;
        rgba[dst..dst + row].copy_from_slice(&img.rgba[src..src + row]);
    }
    Image { width: w, height: h, rgba }
}

/// `rects` of `img` (its pixels) pixelated in blocks of `block` pixels,
/// by the code «Разметка» draws its blur with: each block is the average
/// of what it covers.
pub(super) fn blur(img: Image, rects: &[RectF], block: f32) -> Image {
    if rects.is_empty() {
        return img;
    }
    let (width, height, crop) = (img.width, img.height, img.rect());
    let marks = rects.iter().enumerate().map(|(i, r)| Mark { id: i as u64 + 1, rev: 0, shape: Shape::Blur(*r), color: Rgba::WHITE, width: WIDTH }).collect();
    let unit = block / WIDTH.block(1.0);
    let e = Export { image: Arc::new(img), marks, crop, unit, backdrop: [0; 4] };
    // A blur draws no text: the fonts are never read.
    let (_, _, rgba) = export::render(&e, &mut Fonts::new(super::super::FONT));
    Image { width, height, rgba }
}

/// The blur's weight: its block is `unit × 17`.
const WIDTH: Width = Width::Thick;

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(w: u32, h: u32, px: [u8; 4]) -> Image {
        Image { width: w, height: h, rgba: px.repeat((w * h) as usize) }
    }

    #[test]
    fn a_transparent_picture_on_white_is_opaque_white() {
        let mut img = picture(3, 2, [0, 0, 0, 0]);
        over(&mut img, [255, 255, 255]);
        assert!(img.rgba.as_chunks::<4>().0.iter().all(|p| *p == [255, 255, 255, 255]));
    }

    #[test]
    fn opaque_pixels_keep_their_colour() {
        let mut img = picture(1, 1, [10, 200, 30, 255]);
        over(&mut img, [255, 255, 255]);
        assert_eq!(img.rgba, [10, 200, 30, 255]);
    }

    #[test]
    fn a_half_transparent_pixel_blends_without_a_dark_fringe() {
        // Black at half alpha (a shadow) on white: mid grey, not black.
        let mut shadow = picture(1, 1, [0, 0, 0, 128]);
        over(&mut shadow, [255, 255, 255]);
        assert_eq!(shadow.rgba, [127, 127, 127, 255]);
        // Red at half alpha, premultiplied (128, 0, 0, 128), on white: pink.
        let mut edge = picture(1, 1, [128, 0, 0, 128]);
        over(&mut edge, [255, 255, 255]);
        assert_eq!(edge.rgba, [255, 127, 127, 255]);
        // The same on a colour: each channel its own share.
        let mut on = picture(1, 1, [128, 0, 0, 128]);
        over(&mut on, [0, 0, 200]);
        assert_eq!(on.rgba, [128, 0, 100, 255]);
    }

    #[test]
    fn padding_frames_the_picture_in_its_colour() {
        let img = pad(picture(2, 1, [1, 2, 3, 255]), 2, [255, 255, 255, 255]);
        assert_eq!((img.width, img.height), (6, 5));
        assert_eq!(img.pixel(0, 0), [255, 255, 255, 255]);
        assert_eq!(img.pixel(2, 2), [1, 2, 3, 255]);
        assert_eq!(img.pixel(3, 2), [1, 2, 3, 255]);
        assert_eq!(img.pixel(4, 2), [255, 255, 255, 255]);
        assert_eq!(pad(picture(2, 1, [1, 2, 3, 255]), 0, [0; 4]).width, 2, "no padding: the same");
    }

    #[test]
    fn blur_changes_pixels_only_inside_its_rect() {
        // Stripes: black and white columns, so a block's average differs from each.
        let (w, h) = (64u32, 32u32);
        let rgba = (0..w * h).flat_map(|i| if (i % w) % 2 == 0 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let img = Image { width: w, height: h, rgba };
        let before = img.clone();
        let rect = RectF::new(16.0, 8.0, 32.0, 16.0);
        let out = blur(img, &[rect], 8.0);
        let mut changed_inside = 0;
        for y in 0..h {
            for x in 0..w {
                let inside = (16..48).contains(&x) && (8..24).contains(&y);
                if !inside {
                    assert_eq!(out.pixel(x, y), before.pixel(x, y), "({x}, {y}) is outside the rect");
                } else if out.pixel(x, y) != before.pixel(x, y) {
                    changed_inside += 1;
                }
            }
        }
        assert_eq!(changed_inside, 32 * 16, "every pixel inside is a block's grey");
        assert_eq!(blur(before.clone(), &[], 8.0).rgba, before.rgba, "no rects: untouched");
    }
}
