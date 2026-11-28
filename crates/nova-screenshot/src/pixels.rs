// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pixels of a screenshot without a GPU or Wayland: scaled down by
//! averaging (thumbnails, the size an agent asks for) and written as PNG.

use std::borrow::Cow;

/// `rgba` (`w`×`h`) scaled down so its longer side is at most `max`, each
/// pixel the average of the ones it covers (a box filter: text stays
/// readable for a model at a fraction of the bytes). As it is when it fits.
pub fn fit(w: u32, h: u32, rgba: &[u8], max: Option<u32>) -> (u32, u32, Cow<'_, [u8]>) {
    let long = w.max(h);
    let Some(max) = max.filter(|&m| m > 0 && m < long) else { return (w, h, Cow::Borrowed(rgba)) };
    let side = |v: u32| ((v as u64 * max as u64 / long as u64) as u32).max(1);
    let (tw, th, out) = shrink(w, h, rgba, side(w), side(h));
    (tw, th, Cow::Owned(out))
}

/// `rgba` (`w`×`h`) scaled to `tw`×`th` (at most its own size), each pixel
/// the average of the ones it covers: screenshot thumbnails.
pub fn shrink(w: u32, h: u32, rgba: &[u8], tw: u32, th: u32) -> (u32, u32, Vec<u8>) {
    let (tw, th) = (tw.clamp(1, w.max(1)), th.clamp(1, h.max(1)));
    // Source span of target index `i` out of `n` along a side of `len`.
    let span = |i: u32, n: u32, len: u32| {
        let a = (i as u64 * len as u64 / n as u64) as u32;
        (a, ((((i + 1) as u64 * len as u64) / n as u64) as u32).max(a + 1))
    };
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let (y0, y1) = span(ty, th, h);
        for tx in 0..tw {
            let (x0, x1) = span(tx, tw, w);
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                let row = &rgba[(y * w * 4) as usize..][..(w * 4) as usize];
                for px in row[(x0 * 4) as usize..(x1 * 4) as usize].as_chunks::<4>().0 {
                    for (s, &c) in sum.iter_mut().zip(px) {
                        *s += c as u32;
                    }
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = ((ty * tw + tx) * 4) as usize;
            for (d, s) in out[o..o + 4].iter_mut().zip(sum) {
                *d = ((s + n / 2) / n) as u8;
            }
        }
    }
    (tw, th, out)
}

/// RGBA rows as the GPU reads them back (premultiplied) as a PNG, which
/// keeps colours apart from their alpha; compressed for speed: a 4K
/// desktop in a fraction of a second on one core.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let straight = straight_alpha(rgba);
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()?.write_image_data(straight.as_deref().unwrap_or(rgba))?;
    Ok(out)
}

/// Premultiplied pixels with their colours divided by their alpha (a
/// window's shadow, its rounded corners); `None` when all are opaque.
fn straight_alpha(rgba: &[u8]) -> Option<Vec<u8>> {
    if rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255) {
        return None;
    }
    let mut out = rgba.to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        let a = p[3] as u32;
        if a == 0 {
            p[..3].fill(0);
        } else if a < 255 {
            for c in &mut p[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn see_through_pixels_are_written_with_straight_alpha() {
        assert_eq!(straight_alpha(&[10, 20, 30, 255]), None, "opaque pictures are written as they are");
        // Half-transparent black shadow and a half-covered white corner.
        assert_eq!(straight_alpha(&[0, 0, 0, 128, 128, 128, 128, 128, 9, 9, 9, 0]), Some(vec![0, 0, 0, 128, 255, 255, 255, 128, 0, 0, 0, 0]));
    }

    #[test]
    fn big_shots_are_scaled_down_by_averaging() {
        // 4×2 → longest side 2: each target pixel averages a 2×2 block.
        let rgba: Vec<u8> = [[0, 0, 0, 255], [100, 0, 0, 255], [0, 200, 0, 255], [0, 0, 0, 255]]
            .iter()
            .cycle()
            .take(8)
            .flatten()
            .copied()
            .collect();
        let (w, h, out) = fit(4, 2, &rgba, Some(2));
        assert_eq!((w, h), (2, 1));
        assert_eq!(&out[..], &[50, 0, 0, 255, 0, 100, 0, 255]);
        // Small enough already, or no limit: the same pixels, not a copy.
        assert!(matches!(fit(4, 2, &rgba, Some(4)), (4, 2, Cow::Borrowed(_))));
        assert!(matches!(fit(4, 2, &rgba, None), (4, 2, Cow::Borrowed(_))));
    }
}
