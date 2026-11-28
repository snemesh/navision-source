// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! T62: the JPEG of a region, read back as the client reads
//! it — `nova_remote_tiles::Canvas::apply` of a `Tile::Jpeg` (zune-jpeg,
//! strict mode, BGRA out, the JPEG's size checked against the tile's).
//!
//! The source is a smooth picture with texture and a little grain, as a
//! frame of a film is: on it `image`'s encoder gives about 34 dB at
//! quality 20 and 40–45 dB from quality 50 up (calibrated before these
//! tests were written), so 38 dB tells a good quality from the lowest.
//! White noise would not reach 38 dB at any sane quality.

use super::*;
use nova_remote_tiles::{Canvas, Tile};

/// A window of `width`×`height` BGRA pixels, opaque, with `pad` bytes after
/// each row: a film frame at time `t`.
struct Window {
    stride: usize,
    px: Vec<u8>,
}

impl Window {
    fn film(width: u32, height: u32, pad: usize, t: f64) -> Self {
        let stride = width as usize * 4 + pad;
        let mut px = vec![0u8; stride * height as usize];
        for y in 0..height {
            for x in 0..width {
                let (fx, fy) = (f64::from(x) / f64::from(width), f64::from(y) / f64::from(height));
                let grain = f64::from((x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)).wrapping_mul(2_246_822_519) >> 27) - 16.0;
                let tex = 25.0 * (f64::from(x) * 0.35).sin() * (f64::from(y) * 0.27).cos();
                let c = |v: f64| (v + tex + grain * 0.12).clamp(0.0, 255.0) as u8;
                let r = c(128.0 + 90.0 * (6.0 * fx + t).sin() * (3.0 * fy).cos());
                let g = c(40.0 + 180.0 * fy);
                let b = c(128.0 + 100.0 * (4.0 * (fx + fy) + 2.0 * t).cos());
                let i = y as usize * stride + x as usize * 4;
                px[i..i + 4].copy_from_slice(&[b, g, r, 255]);
            }
        }
        Self { stride, px }
    }

    /// The BGRA rows of `rect`, without padding.
    fn rows(&self, rect: Rect) -> Vec<u8> {
        (rect.y..rect.y + rect.h)
            .flat_map(|y| {
                let start = y as usize * self.stride + rect.x as usize * 4;
                self.px[start..start + rect.w as usize * 4].to_vec()
            })
            .collect()
    }
}

/// What the client shows of a JPEG of `rect`: the tile applied to a canvas
/// of the rectangle's size, as `nova-remote-app` applies it.
fn on_the_client(rect: Rect, quality: u8, data: Vec<u8>) -> Vec<u8> {
    let mut canvas = Canvas::new(rect.w, rect.h);
    let tile = Tile::Jpeg { rect: Rect::new(0, 0, rect.w, rect.h), quality, data };
    canvas.apply(&tile).unwrap_or_else(|e| panic!("the client decodes the JPEG of {rect:?}: {e}"));
    canvas.pixels
}

/// PSNR of `got` against `want` (BGRA), over the colour only: a JPEG has
/// no alpha, both sides are opaque.
fn psnr(want: &[u8], got: &[u8]) -> f64 {
    assert_eq!(want.len(), got.len(), "the decoded JPEG has the rectangle's pixels");
    let (mut sum, mut n) = (0.0, 0.0);
    for (a, b) in want.as_chunks::<4>().0.iter().zip(got.as_chunks::<4>().0) {
        for c in 0..3 {
            let e = f64::from(a[c]) - f64::from(b[c]);
            sum += e * e;
            n += 1.0;
        }
    }
    if sum == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0 * 255.0 / (sum / n)).log10()
}

/// Acceptance T62: a region encoded at the highest quality comes back on
/// the client at 38 dB at least — on even and odd sizes (257×145: JPEG's
/// 8×8 and 16×16 blocks do not fit it), on a rectangle inside a padded
/// window, and with blue and red where they were (BGRA in, BGRA out: a swap
/// is far under 38 dB on this picture). T62b: the encoder is given the
/// quality (the daemon steps it by the channel), not a budget to search.
#[test]
fn jpeg_roundtrip_psnr_38db() {
    let window = Window::film(1300, 740, 12, 0.3);
    for rect in [Rect::new(0, 0, 256, 144), Rect::new(3, 5, 257, 145), Rect::new(64, 64, 320, 192), Rect::new(7, 9, 1280, 720)] {
        let data = encode(&window.px, window.stride, rect, MAX_QUALITY).unwrap_or_else(|e| panic!("{rect:?} encodes: {e}"));
        let got = on_the_client(rect, MAX_QUALITY, data);
        let db = psnr(&window.rows(rect), &got);
        assert!(db >= 38.0, "{rect:?} at quality {MAX_QUALITY}: {db:.1} dB, want ≥ 38");
        assert!(got.as_chunks::<4>().0.iter().all(|p| p[3] == 255), "{rect:?}: the client's pixels are opaque");
    }
}

/// T62b (3) in place of T62's «quality from the budget» (which searched
/// the quality by encoding again and again): a lower quality never gives
/// more bytes, the lowest is far smaller than the highest, a quality out
/// of range is clamped (one above the highest gives the highest's bytes),
/// and every JPEG is one the client reads.
#[test]
fn jpeg_bytes_follow_the_quality() {
    let window = Window::film(640, 360, 0, 1.1);
    let rect = Rect::new(32, 16, 512, 288);
    let want = window.rows(rect);
    let mut last: Option<(u8, usize)> = None;
    for quality in [MAX_QUALITY, 75, 60, 45, 30, MIN_QUALITY] {
        let data = encode(&window.px, window.stride, rect, quality).unwrap_or_else(|e| panic!("quality {quality}: {e}"));
        if let Some((q, len)) = last {
            assert!(data.len() <= len, "quality {quality} after {q}: {} bytes, was {len}", data.len());
        }
        last = Some((quality, data.len()));
        let got = on_the_client(rect, quality, data);
        assert!(psnr(&want, &got) > 25.0, "quality {quality}: the picture is still there");
    }
    let top = encode(&window.px, window.stride, rect, MAX_QUALITY).unwrap();
    let bottom = encode(&window.px, window.stride, rect, MIN_QUALITY).unwrap();
    assert!(bottom.len() * 2 < top.len(), "the lowest quality ({} B) is well under the highest ({} B)", bottom.len(), top.len());
    assert_eq!(encode(&window.px, window.stride, rect, 100).unwrap(), top, "a quality over the highest is the highest");
    assert_eq!(encode(&window.px, window.stride, rect, 1).unwrap(), bottom, "a quality under the lowest is the lowest");
}

/// A rectangle the rows do not hold, or an empty one, is an error, not a
/// panic: the daemon then sends the tiles without loss.
#[test]
fn jpeg_refuses_a_rect_not_in_the_window() {
    let window = Window::film(320, 200, 4, 0.0);
    // Proves the encoder is there: the refusals below are about the rects.
    encode(&window.px, window.stride, Rect::new(0, 0, 320, 200), MAX_QUALITY).expect("the whole window encodes");
    for rect in [Rect::new(0, 0, 0, 10), Rect::new(0, 0, 10, 0), Rect::new(300, 0, 64, 64), Rect::new(0, 190, 64, 64), Rect::new(u32::MAX - 1, 0, 8, 8)] {
        assert!(encode(&window.px, window.stride, rect, MAX_QUALITY).is_err(), "{rect:?} is not in 320×200");
    }
    assert!(encode(&window.px[..1000], window.stride, Rect::new(0, 0, 320, 200), MAX_QUALITY).is_err(), "rows shorter than the rectangle");
}
