// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `h264-test`: a [`FrameDecoder`] on openh264 (on the processor), for
//! tests, the stand of У3c and `remote_probe`. The Mac shows through
//! VideoToolbox (`nova-remote-app`), not this.

use openh264::decoder::Decoder;
use openh264::formats::YUVSource;

use crate::FrameDecoder;

/// What a NAL unit goes to openh264 with: it reads Annex B.
const START: [u8; 4] = [0, 0, 0, 1];

/// openh264's decoder, one session per key frame.
#[derive(Default)]
pub struct OpenH264 {
    decoder: Option<Decoder>,
    /// The size the key frame's tile names; every picture is checked against it.
    size: (u32, u32),
}

impl OpenH264 {
    pub fn new() -> Self {
        Self::default()
    }
}

/// AVCC (each NAL with a 4-byte big-endian length ahead) as Annex B.
fn annex_b(avcc: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(avcc.len());
    let mut rest = avcc;
    while !rest.is_empty() {
        let (len, tail) = rest.split_first_chunk::<4>().ok_or_else(|| format!("{} bytes left, no NAL length", rest.len()))?;
        let len = u32::from_be_bytes(*len) as usize;
        if len > tail.len() {
            return Err(format!("a NAL of {len} bytes, {} left", tail.len()));
        }
        out.extend_from_slice(&START);
        out.extend_from_slice(&tail[..len]);
        rest = &tail[len..];
    }
    Ok(out)
}

impl FrameDecoder for OpenH264 {
    fn start(&mut self, sps: &[u8], pps: &[u8], width: u32, height: u32) -> Result<(), String> {
        self.decoder = None;
        let mut decoder = Decoder::new().map_err(|e| format!("openh264 does not open: {e}"))?;
        let params = [&START[..], sps, &START[..], pps].concat();
        decoder.decode(&params).map_err(|e| format!("openh264 refuses SPS/PPS: {e}"))?;
        self.decoder = Some(decoder);
        self.size = (width, height);
        Ok(())
    }

    fn frame(&mut self, data: &[u8]) -> Result<Vec<u8>, String> {
        let decoder = self.decoder.as_mut().ok_or("no session: no key frame before this frame")?;
        let picture = decoder.decode(&annex_b(data)?).map_err(|e| format!("openh264: {e}"))?.ok_or("openh264 gave no picture for the frame")?;
        let (w, h) = picture.dimensions();
        if (w, h) != (self.size.0 as usize, self.size.1 as usize) {
            return Err(format!("the SPS names {w}x{h}, the tile {}x{}", self.size.0, self.size.1));
        }
        let mut rgba = vec![0; w * h * 4];
        picture.write_rgba8(&mut rgba);
        rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
        Ok(rgba)
    }
}
