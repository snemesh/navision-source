// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The JPEG of a video region (C3): its tiles' pixels encoded by `image`'s
//! encoder, at the quality the daemon chose.

use image::{codecs::jpeg::JpegEncoder, ExtendedColorType};
use nova_remote_protocol::surface::Rect;
use std::time::Duration;

/// The lowest quality a region goes at, whatever the budget.
pub const MIN_QUALITY: u8 = 20;
/// The highest quality a region goes at, however large the budget.
pub const MAX_QUALITY: u8 = 90;
/// How long the video detector of a window stays off after its JPEG failed
/// (the encoder erred or panicked) or its client asked for it again
/// (`Resend`): its tiles go without loss meanwhile.
pub const DETECTOR_OFF: Duration = Duration::from_secs(30);

/// What encodes a region: `rect` of the BGRA rows `pixels` (`stride` bytes
/// from row to row) as one JPEG at `quality` (T62b: one encoding a strip,
/// the quality chosen by the daemon from the channel, a step a frame).
/// [`encode`] in the daemon; a failing one in the tests.
pub type Encode = fn(pixels: &[u8], stride: usize, rect: Rect, quality: u8) -> Result<Vec<u8>, String>;

/// `rect` of `pixels` as a JPEG at `quality` (clamped to
/// [`MIN_QUALITY`]..=[`MAX_QUALITY`]), encoded once; an error for a
/// rectangle that is empty or not in the rows.
pub fn encode(pixels: &[u8], stride: usize, rect: Rect, quality: u8) -> Result<Vec<u8>, String> {
    let rgb = rgb(pixels, stride, rect)?;
    let quality = quality.clamp(MIN_QUALITY, MAX_QUALITY);
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode(&rgb, rect.w, rect.h, ExtendedColorType::Rgb8)
        .map_err(|e| format!("{rect:?} at quality {quality}: {e}"))?;
    Ok(out)
}

/// The RGB rows of `rect` of the BGRA `pixels`, or why `rect` is not in them.
fn rgb(pixels: &[u8], stride: usize, rect: Rect) -> Result<Vec<u8>, String> {
    let out_of = || format!("{rect:?} is not in rows of {stride} bytes, {} bytes in all", pixels.len());
    if rect.w == 0 || rect.h == 0 || rect.w > u32::from(u16::MAX) || rect.h > u32::from(u16::MAX) {
        return Err(format!("{rect:?} has no size a JPEG can have"));
    }
    let right = rect.x.checked_add(rect.w).ok_or_else(out_of)? as usize * 4;
    let bottom = rect.y.checked_add(rect.h).ok_or_else(out_of)? as usize;
    if right > stride || (bottom - 1) * stride + right > pixels.len() {
        return Err(out_of());
    }
    let (x0, row) = (rect.x as usize * 4, rect.w as usize * 4);
    let mut out = vec![0u8; rect.w as usize * rect.h as usize * 3];
    for (y, dst) in (rect.y as usize..bottom).zip(out.chunks_exact_mut(rect.w as usize * 3)) {
        let src = &pixels[y * stride + x0..y * stride + x0 + row];
        // Eight pixels a step: this crate is built without optimisation in
        // the tests, where a step a pixel costs more than the encoding.
        let (src8, src_rest) = src.as_chunks::<32>();
        let (dst8, dst_rest) = dst.as_chunks_mut::<24>();
        for (s, d) in src8.iter().zip(dst8) {
            *d = [
                s[2], s[1], s[0], s[6], s[5], s[4], s[10], s[9], s[8], s[14], s[13], s[12], //
                s[18], s[17], s[16], s[22], s[21], s[20], s[26], s[25], s[24], s[30], s[29], s[28],
            ];
        }
        for (s, d) in src_rest.as_chunks::<4>().0.iter().zip(dst_rest.as_chunks_mut::<3>().0) {
            *d = [s[2], s[1], s[0]];
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
