// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A borrowed view of one buffer of a window: BGRA rows as `wl_shm`
//! ARGB8888 or XRGB8888 lay them out in memory.

use crate::Rect;

/// Pixels of one commit, borrowed from the program's buffer.
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    /// Bytes from one row to the next (at least `width * 4`).
    pub stride: usize,
    /// XRGB8888: the fourth byte means nothing and is sent as 255.
    pub opaque: bool,
    pixels: &'a [u8],
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum FrameError {
    #[error("stride {stride} is under a row of {width} pixels")]
    Stride { stride: usize, width: u32 },
    #[error("buffer of {have} bytes is short of {need} for {width}x{height}")]
    Short { have: usize, need: usize, width: u32, height: u32 },
}

impl<'a> Frame<'a> {
    pub fn new(width: u32, height: u32, stride: usize, opaque: bool, pixels: &'a [u8]) -> Result<Self, FrameError> {
        let row = width as usize * 4;
        if stride < row {
            return Err(FrameError::Stride { stride, width });
        }
        let need = if height == 0 { 0 } else { stride * (height as usize - 1) + row };
        if pixels.len() < need {
            return Err(FrameError::Short { have: pixels.len(), need, width, height });
        }
        Ok(Self { width, height, stride, opaque, pixels })
    }

    /// Bytes of row `y` between pixels `x0` and `x1`.
    pub(crate) fn row(&self, y: u32, x0: u32, x1: u32) -> &'a [u8] {
        let start = y as usize * self.stride;
        &self.pixels[start + x0 as usize * 4..start + x1 as usize * 4]
    }

    /// The pixel at the start of `rect`, with the alpha of an opaque frame.
    fn first(&self, rect: Rect) -> u32 {
        let px = self.row(rect.y, rect.x, rect.x + 1);
        let v = u32::from_le_bytes([px[0], px[1], px[2], px[3]]);
        if self.opaque { v | 0xff00_0000 } else { v }
    }

    /// The colour of `rect` if every pixel has it.
    pub(crate) fn solid(&self, rect: Rect) -> Option<[u8; 4]> {
        let want = self.first(rect);
        let mask = if self.opaque { 0x00ff_ffff } else { u32::MAX };
        for y in rect.y..rect.y + rect.h {
            let row = self.row(y, rect.x, rect.x + rect.w);
            if !row.as_chunks::<4>().0.iter().all(|p| u32::from_le_bytes(*p) & mask == want & mask) {
                return None;
            }
        }
        Some(want.to_le_bytes())
    }

    /// The pixels of `rect` row after row, with the alpha of an opaque frame.
    pub(crate) fn copy(&self, rect: Rect, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(rect.area() as usize * 4);
        for y in rect.y..rect.y + rect.h {
            out.extend_from_slice(self.row(y, rect.x, rect.x + rect.w));
        }
        if self.opaque {
            out.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_buffer_or_stride_is_refused() {
        assert_eq!(Frame::new(4, 2, 15, false, &[0; 32]).unwrap_err(), FrameError::Stride { stride: 15, width: 4 });
        assert!(matches!(Frame::new(4, 2, 20, false, &[0; 35]), Err(FrameError::Short { need: 36, .. })));
        assert!(Frame::new(4, 2, 20, false, &[0; 36]).is_ok(), "the last row needs no padding");
    }

    #[test]
    fn solid_ignores_the_padding_byte_of_xrgb() {
        let mut px = vec![10, 20, 30, 0, 10, 20, 30, 77];
        let frame = Frame::new(2, 1, 8, true, &px).unwrap();
        assert_eq!(frame.solid(Rect::new(0, 0, 2, 1)), Some([10, 20, 30, 255]));
        let mut out = Vec::new();
        frame.copy(Rect::new(0, 0, 2, 1), &mut out);
        assert_eq!(out, [10, 20, 30, 255, 10, 20, 30, 255]);
        px[7] = 77;
        px[4] = 11;
        let frame = Frame::new(2, 1, 8, false, &px).unwrap();
        assert_eq!(frame.solid(Rect::new(0, 0, 2, 1)), None);
    }
}
