// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture file as a small premultiplied RGBA copy: decoded by
//! `nova-image` and scaled down with a box filter to fit a square. Runs on the thumbnails' worker,
//! never on the window's thread.

use crate::words::ui as w;
use std::path::Path;

/// Bigger files are not read for a thumbnail.
pub const MAX_FILE: u64 = 50 << 20;
/// Nor pictures of more pixels (a small file can claim a huge picture).
pub const MAX_PIXELS: u64 = 80_000_000;

/// Premultiplied RGBA rows.
#[derive(Debug, Clone, PartialEq)]
pub struct Small {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The picture at `path` fitted into a square of `max` px (never made
/// bigger than it is).
pub fn thumbnail(path: &Path, max: u32) -> Result<Small, String> {
    let (w, h, rgba) = read(path)?;
    Ok(shrink(w, h, &rgba, max.max(1)))
}

/// The picture at `path` decoded: its size and straight RGBA rows.
pub fn read(path: &Path) -> Result<(u32, u32, Vec<u8>), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > MAX_FILE {
        return Err(w::file_too_big(size >> 20));
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    nova_image::decode(&bytes, MAX_PIXELS)
}

/// Straight RGBA `w`×`h` averaged down (premultiplied) to fit `max`.
pub fn shrink(w: u32, h: u32, rgba: &[u8], max: u32) -> Small {
    let scale = (max as f64 / w.max(h) as f64).min(1.0);
    let (tw, th) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
    let mut out = vec![0u8; tw as usize * th as usize * 4];
    for ty in 0..th {
        let (y0, y1) = (ty as u64 * h as u64 / th as u64, ((ty as u64 + 1) * h as u64).div_ceil(th as u64));
        for tx in 0..tw {
            let (x0, x1) = (tx as u64 * w as u64 / tw as u64, ((tx as u64 + 1) * w as u64).div_ceil(tw as u64));
            let mut sum = [0u64; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w as u64 + x) as usize * 4;
                    let a = rgba[i + 3] as u64;
                    sum[0] += rgba[i] as u64 * a;
                    sum[1] += rgba[i + 1] as u64 * a;
                    sum[2] += rgba[i + 2] as u64 * a;
                    sum[3] += a;
                }
            }
            let n = (y1 - y0) * (x1 - x0);
            let o = (ty as usize * tw as usize + tx as usize) * 4;
            for c in 0..3 {
                out[o + c] = (sum[c] / (255 * n)) as u8;
            }
            out[o + 3] = (sum[3] / n) as u8;
        }
    }
    Small { width: tw, height: th, rgba: out }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG of `w`×`h` pixels, all `px`.
    pub(crate) fn png_of(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&px.repeat((w * h) as usize)).unwrap();
        drop(writer);
        out
    }

    #[test]
    fn a_png_is_decoded_and_shrunk_to_fit() {
        let bytes = png_of(400, 100, [200, 100, 50, 255]);
        let (w, h, rgba) = nova_image::decode(&bytes, MAX_PIXELS).unwrap();
        assert_eq!((w, h, rgba.len()), (400, 100, 400 * 100 * 4));
        let small = shrink(w, h, &rgba, 40);
        assert_eq!((small.width, small.height), (40, 10), "the long side fits");
        assert_eq!(&small.rgba[..4], &[200, 100, 50, 255]);
        let same = shrink(2, 2, &[9; 16], 40);
        assert_eq!((same.width, same.height), (2, 2), "never made bigger");
    }

    #[test]
    fn transparency_is_premultiplied_and_averaged() {
        // Half the pixels clear red, half opaque white: averaged, premultiplied.
        let rgba = [255, 0, 0, 0, 255, 255, 255, 255];
        let s = shrink(2, 1, &rgba, 1);
        assert_eq!(s.rgba, [127, 127, 127, 127]);
    }

    #[test]
    fn other_files_and_huge_pictures_are_refused() {
        let dir = std::env::temp_dir().join(format!("nova-brain-thumb-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, png_of(64, 64, [0, 0, 255, 255])).unwrap();
        let t = thumbnail(&path, 16).unwrap();
        assert_eq!((t.width, t.height), (16, 16));
        assert!(thumbnail(&dir.join("none.png"), 16).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
