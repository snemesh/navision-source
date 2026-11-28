// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What shows through a picture with transparency (a window taken with
//! its shadow): a checkerboard behind it on screen, as image editors show
//! it. The file keeps its alpha; only the window's pixels get the board.

/// Side of a square, logical px.
pub const CELL: f32 = 8.0;

/// The two greys of the squares in a light or a dark window.
pub fn greys(dark: bool) -> [u8; 2] {
    if dark {
        [78, 64]
    } else {
        [255, 232]
    }
}

/// `px` (premultiplied RGBA rows, `w` wide) laid over a board of `cell`
/// pixels; `origin` is where the pixels start on the board, so the
/// squares stay put while a zoomed picture scrolls. Opaque pixels stay
/// as they are.
pub fn under(px: &mut [u8], w: u32, origin: (f32, f32), cell: f32, greys: [u8; 2]) {
    let (w, cell) = (w.max(1) as usize, cell.max(1.0));
    for (i, p) in px.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        if p[3] == 255 {
            continue;
        }
        let x = ((i % w) as f32 + origin.0) / cell;
        let y = ((i / w) as f32 + origin.1) / cell;
        let grey = greys[((x.floor() + y.floor()) as i64).rem_euclid(2) as usize] as u32;
        let rest = 255 - p[3] as u32;
        for c in &mut p[..3] {
            *c = (*c as u32 + (grey * rest + 127) / 255).min(255) as u8;
        }
        p[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparency_shows_the_board_and_opaque_pixels_stay() {
        // Two by two pixels, squares of one pixel: clear, opaque red, half black, clear.
        let mut px = vec![0, 0, 0, 0, 255, 0, 0, 255, 0, 0, 0, 128, 0, 0, 0, 0];
        under(&mut px, 2, (0.0, 0.0), 1.0, [200, 100]);
        assert_eq!(&px[0..4], &[200, 200, 200, 255], "clear: the light square");
        assert_eq!(&px[4..8], &[255, 0, 0, 255], "opaque: unchanged");
        assert_eq!(&px[8..12], &[50, 50, 50, 255], "half black over the dark square");
        assert_eq!(&px[12..16], &[200, 200, 200, 255]);
        // The board is anchored to the picture: shifted by a square, the colours swap.
        let mut moved = vec![0; 4];
        under(&mut moved, 1, (1.0, 0.0), 1.0, [200, 100]);
        assert_eq!(moved, [100, 100, 100, 255]);
    }
}
