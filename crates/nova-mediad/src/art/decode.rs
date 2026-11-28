// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A cover file as squares of premultiplied RGBA: decoded by `nova-image`,
//! its middle square cut out (a video's 16:9 thumbnail
//! becomes the square YouTube Music shows) and averaged down to each size.

use nova_media::Pixels;

/// Nor pictures of more pixels (a small file can claim a huge picture).
const MAX_PIXELS: u64 = 40_000_000;

/// The picture in `bytes` as squares of each of `sizes` (never larger than
/// the picture's own square), each with corners rounded by its part of
/// the side.
pub fn squares(bytes: &[u8], sizes: &[(u32, f32)]) -> Result<Vec<Pixels>, String> {
    let (w, h, rgba) = nova_image::decode(bytes, MAX_PIXELS)?;
    let side = w.min(h);
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    Ok(sizes
        .iter()
        .map(|&(size, round)| {
            let mut px = shrink(&rgba, w, (x0, y0), side, size.clamp(1, side));
            let r = round * px.size as f32;
            corners(&mut px, r);
            px
        })
        .collect())
}

/// Cuts the corners of premultiplied `px` to a radius of `r` pixels, the
/// edge smoothed over a pixel.
fn corners(px: &mut Pixels, r: f32) {
    let n = px.size as usize;
    let r = r.min(n as f32 / 2.0);
    if r < 0.5 {
        return;
    }
    let reach = r.ceil() as usize;
    for y in 0..reach.min(n) {
        for x in 0..reach.min(n) {
            let (dx, dy) = (r - (x as f32 + 0.5), r - (y as f32 + 0.5));
            if dx <= 0.0 || dy <= 0.0 {
                continue;
            }
            let cover = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            // The same corner of each of the four.
            for (cx, cy) in [(x, y), (n - 1 - x, y), (x, n - 1 - y), (n - 1 - x, n - 1 - y)] {
                let i = (cy * n + cx) * 4;
                for c in &mut px.rgba[i..i + 4] {
                    *c = (*c as f32 * cover).round() as u8;
                }
            }
        }
    }
}

/// The `side`² square at `(x0, y0)` of straight RGBA `w` wide, averaged
/// (premultiplied) down to `size`².
fn shrink(rgba: &[u8], w: u32, (x0, y0): (u32, u32), side: u32, size: u32) -> Pixels {
    let (side, size) = (side as u64, size as u64);
    let mut out = vec![0u8; (size * size * 4) as usize];
    for ty in 0..size {
        let (ya, yb) = (ty * side / size, ((ty + 1) * side).div_ceil(size));
        for tx in 0..size {
            let (xa, xb) = (tx * side / size, ((tx + 1) * side).div_ceil(size));
            let mut sum = [0u64; 4];
            for y in ya..yb {
                let row = (y + y0 as u64) * w as u64;
                for x in xa..xb {
                    let i = ((row + x + x0 as u64) * 4) as usize;
                    let a = rgba[i + 3] as u64;
                    sum[0] += rgba[i] as u64 * a;
                    sum[1] += rgba[i + 1] as u64 * a;
                    sum[2] += rgba[i + 2] as u64 * a;
                    sum[3] += a;
                }
            }
            let n = (yb - ya) * (xb - xa);
            let o = ((ty * size + tx) * 4) as usize;
            for c in 0..3 {
                out[o + c] = (sum[c] / (255 * n)) as u8;
            }
            out[o + 3] = (sum[3] / n) as u8;
        }
    }
    Pixels { size: size as u32, rgba: out }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG of `w`×`h`: its left half `left`, the rest `right`.
    pub(crate) fn png_of(w: u32, h: u32, left: [u8; 4], right: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let px: Vec<u8> = (0..h).flat_map(|_| (0..w).flat_map(|x| if x < w / 2 { left } else { right })).collect();
        writer.write_image_data(&px).unwrap();
        drop(writer);
        out
    }

    #[test]
    fn a_wide_cover_is_cut_to_its_middle_square_at_each_size() {
        // 160×90 like a video thumbnail: red left half, blue right half.
        let bytes = png_of(160, 90, [255, 0, 0, 255], [0, 0, 255, 255]);
        let squares = squares(&bytes, &[(600, 0.0), (2, 0.0)]).unwrap();
        assert_eq!(squares[0].size, 90, "never made larger than the picture's square");
        assert!(squares[0].valid() && squares[1].valid());
        assert_eq!(&squares[1].rgba[..4], &[255, 0, 0, 255], "the middle square: its left half red");
        assert_eq!(&squares[1].rgba[4..8], &[0, 0, 255, 255], "its right half blue");
    }

    #[test]
    fn corners_are_cut_round() {
        let bytes = png_of(20, 20, [200, 200, 200, 255], [200, 200, 200, 255]);
        let px = &squares(&bytes, &[(20, 0.25)]).unwrap()[0];
        let at = |x: usize, y: usize| px.rgba[(y * 20 + x) * 4 + 3];
        assert_eq!((at(0, 0), at(19, 0), at(0, 19), at(19, 19)), (0, 0, 0, 0), "every corner is clear");
        assert_eq!((at(10, 0), at(0, 10), at(10, 10)), (255, 255, 255), "the edges and the middle are not");
        assert!(at(1, 1) < 255 && at(2, 2) == 255, "the curve is smooth: {}", at(1, 1));
        assert_eq!(px.rgba[0], 0, "premultiplied: clear is black");
    }

    #[test]
    fn transparency_is_premultiplied_and_other_files_refused() {
        let bytes = png_of(2, 2, [255, 0, 0, 0], [255, 255, 255, 255]);
        assert_eq!(squares(&bytes, &[(1, 0.0)]).unwrap()[0].rgba, [127, 127, 127, 127]);
        assert!(squares(b"<html>", &[(10, 0.0)]).is_err());
    }
}
