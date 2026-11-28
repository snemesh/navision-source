// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A part of a picture made any size, by `fast_image_resize`'s
//! convolution with the Lanczos-3 kernel: the filter Pillow
//! (`Image.LANCZOS`) and ImageMagick use by default for photos. Pixels are
//! premultiplied, so transparent edges do not bleed dark.

use fast_image_resize::{images::Image, images::ImageRef, FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};

/// A part of a picture, its pixels (fractions allowed).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Straight RGBA made premultiplied, in place.
pub fn premultiply(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
}

/// `region` of the premultiplied picture `rgba` (`w`×`h`) as `tw`×`th`
/// premultiplied pixels. A region past the picture's edges is kept on it.
pub fn resample(rgba: &[u8], w: u32, h: u32, region: Region, tw: u32, th: u32) -> Vec<u8> {
    let (tw, th) = (tw.max(1), th.max(1));
    let blank = || vec![0u8; tw as usize * th as usize * 4];
    let Ok(src) = ImageRef::new(w, h, rgba, PixelType::U8x4) else { return blank() };
    let x = region.x.clamp(0.0, w as f64 - 1.0);
    let y = region.y.clamp(0.0, h as f64 - 1.0);
    let rw = region.w.clamp(1.0, w as f64 - x);
    let rh = region.h.clamp(1.0, h as f64 - y);
    let mut dst = Image::new(tw, th, PixelType::U8x4);
    // Already premultiplied: the resizer must not do it again.
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3)).crop(x, y, rw, rh).use_alpha(false);
    match Resizer::new().resize(&src, &mut dst, &options) {
        Ok(()) => dst.into_vec(),
        Err(err) => {
            tracing::warn!(%err, "image: resample failed");
            blank()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_picture_stays_flat_at_any_size() {
        let px: Vec<u8> = (0..64 * 32).flat_map(|_| [200, 100, 50, 255]).collect();
        let small = resample(&px, 64, 32, Region { x: 0.0, y: 0.0, w: 64.0, h: 32.0 }, 16, 8);
        assert_eq!(small.len(), 16 * 8 * 4);
        assert!(small.chunks(4).all(|p| p == [200, 100, 50, 255]), "{:?}", &small[..8]);
        let big = resample(&px, 64, 32, Region { x: 10.0, y: 5.0, w: 8.0, h: 4.0 }, 80, 40);
        assert!(big.chunks(4).all(|p| p == [200, 100, 50, 255]));
        // Past the edges: kept on the picture.
        assert_eq!(resample(&px, 64, 32, Region { x: -50.0, y: -50.0, w: 500.0, h: 500.0 }, 4, 4).len(), 64);
    }

    #[test]
    fn halves_average_and_premultiplying_keeps_opaque_pixels() {
        // Left half black, right half white: shrunk to 2×1, each side its own.
        let px: Vec<u8> = (0..8 * 2).flat_map(|i| if i % 8 < 4 { [0, 0, 0, 255] } else { [255, 255, 255, 255] }).collect();
        let two = resample(&px, 8, 2, Region { x: 0.0, y: 0.0, w: 8.0, h: 2.0 }, 2, 1);
        assert!(two[0] < 40 && two[4] > 215, "{two:?}");
        let mut p = vec![255, 128, 0, 255, 255, 255, 255, 128];
        premultiply(&mut p);
        assert_eq!(p, [255, 128, 0, 255, 128, 128, 128, 128]);
    }
}
