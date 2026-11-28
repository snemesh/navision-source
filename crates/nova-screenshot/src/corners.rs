// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thumbnail's picture with rounded corners, as the card around it is
//! rounded: its pixels fade to clear outside a rounded rectangle. They are
//! premultiplied, so every channel fades. Done on the saving thread with
//! the rest of the thumbnail.

/// Round the corners of `px` (premultiplied RGBA rows, `w`×`h`) by `r` pixels.
pub fn round(px: &mut [u8], w: u32, h: u32, r: f32) {
    let r = r.min(w.min(h) as f32 / 2.0);
    if r <= 0.0 {
        return;
    }
    let span = r.ceil() as u32;
    for y in (0..span.min(h)).chain(h.saturating_sub(span).max(span)..h) {
        for x in (0..span.min(w)).chain(w.saturating_sub(span).max(span)..w) {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            // The centre of the corner's circle this pixel is nearest.
            let ox = if cx < r { r } else if cx > w as f32 - r { w as f32 - r } else { continue };
            let oy = if cy < r { r } else if cy > h as f32 - r { h as f32 - r } else { continue };
            let d = ((cx - ox).powi(2) + (cy - oy).powi(2)).sqrt();
            let cover = (r - d + 0.5).clamp(0.0, 1.0);
            if cover < 1.0 {
                let i = ((y * w + x) * 4) as usize;
                for c in &mut px[i..i + 4] {
                    *c = (*c as f32 * cover).round() as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_corners_go_clear_and_the_middle_stays() {
        let (w, h) = (20, 12);
        let mut px = vec![255u8; (w * h * 4) as usize];
        round(&mut px, w, h, 5.0);
        let at = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        assert_eq!((at(0, 0), at(w - 1, 0), at(0, h - 1), at(w - 1, h - 1)), (0, 0, 0, 0), "the corners");
        assert_eq!((at(10, 0), at(0, 6), at(10, 6)), (255, 255, 255), "the edges' middles and the inside");
        assert!(at(1, 1) < 255 && at(2, 2) > 0, "an edge in between, smooth");
        let mut none = vec![255u8; 16];
        round(&mut none, 2, 2, 0.0);
        assert!(none.iter().all(|&c| c == 255));
    }
}
