// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A picture as a tile of the composer: its middle cut to a square and
//! its corners rounded into the pixels (a bitmap is drawn square; the
//! tile is not). Runs on the thumbnails' worker with `decode`.

use super::decode::{self, Small};
use std::path::Path;

/// The picture at `path` as a square tile `side` px wide with corners
/// `radius` px round.
pub fn tile(path: &Path, side: u32, radius: u32) -> Result<Small, String> {
    let (w, h, rgba) = decode::read(path)?;
    let (cut, cw) = middle(w, h, &rgba);
    let mut small = decode::shrink(cw, cw, &cut, side.max(1));
    round(&mut small, radius);
    Ok(small)
}

/// The middle square of straight RGBA `w`×`h`, and its side.
fn middle(w: u32, h: u32, rgba: &[u8]) -> (Vec<u8>, u32) {
    let side = w.min(h);
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    let mut out = Vec::with_capacity(side as usize * side as usize * 4);
    for y in y0..y0 + side {
        let from = (y as usize * w as usize + x0 as usize) * 4;
        out.extend_from_slice(&rgba[from..from + side as usize * 4]);
    }
    (out, side)
}

/// Clear premultiplied `s` outside its rounded corners, with a soft edge
/// one pixel wide.
fn round(s: &mut Small, radius: u32) {
    let r = (radius.min(s.width.min(s.height) / 2)) as f32;
    if r <= 0.0 {
        return;
    }
    let (w, h) = (s.width as f32, s.height as f32);
    for y in 0..s.height {
        for x in 0..s.width {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // The distance past the corner's arc, when the pixel is in a corner.
            let cx = if px < r { r - px } else if px > w - r { px - (w - r) } else { continue };
            let cy = if py < r { r - py } else if py > h - r { py - (h - r) } else { continue };
            let past = (cx * cx + cy * cy).sqrt() - r;
            let keep = (0.5 - past).clamp(0.0, 1.0);
            if keep < 1.0 {
                let i = (y as usize * s.width as usize + x as usize) * 4;
                for c in &mut s.rgba[i..i + 4] {
                    *c = (*c as f32 * keep).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_picture_gives_its_middle_with_round_corners() {
        // 30×10: red, green, blue thirds; the middle square is the green.
        let mut rgba = Vec::new();
        for _ in 0..10 {
            for x in 0..30 {
                rgba.extend_from_slice(match x / 10 {
                    0 => &[255, 0, 0, 255],
                    1 => &[0, 255, 0, 255],
                    _ => &[0, 0, 255, 255],
                });
            }
        }
        let (cut, side) = middle(30, 10, &rgba);
        assert_eq!((side, cut.len()), (10, 10 * 10 * 4));
        assert!(cut.chunks(4).all(|p| p == [0, 255, 0, 255]), "only the middle third");
        let mut s = decode::shrink(side, side, &cut, 10);
        round(&mut s, 4);
        let at = |x: usize, y: usize| &s.rgba[(y * 10 + x) * 4..(y * 10 + x) * 4 + 4];
        assert_eq!(at(0, 0), [0, 0, 0, 0], "a corner is clear");
        assert_eq!(at(9, 9), [0, 0, 0, 0]);
        assert_eq!(at(5, 0), [0, 255, 0, 255], "an edge's middle stays");
        assert_eq!(at(5, 5), [0, 255, 0, 255]);
        let soft = at(1, 1)[3];
        assert!(soft > 0 && soft < 255, "the arc's edge is soft: {soft}");
    }

    #[test]
    fn a_tile_is_made_from_a_file() {
        let dir = std::env::temp_dir().join(format!("nova-brain-tile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.png");
        std::fs::write(&path, decode::tests::png_of(300, 120, [10, 20, 30, 255])).unwrap();
        let t = tile(&path, 56, 10).unwrap();
        assert_eq!((t.width, t.height), (56, 56), "square whatever the picture");
        assert_eq!(&t.rgba[..4], &[0, 0, 0, 0]);
        assert_eq!(&t.rgba[(28 * 56 + 28) * 4..(28 * 56 + 28) * 4 + 4], &[10, 20, 30, 255]);
        assert_eq!(tile(&path, 56, 0).unwrap().rgba[..4], [10, 20, 30, 255], "no radius: square corners");
        let _ = std::fs::remove_dir_all(dir);
    }
}
