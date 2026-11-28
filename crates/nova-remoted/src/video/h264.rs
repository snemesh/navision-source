// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The H.264 of a video region (У3): [`Encoder`] turns the BGRA of a region into a frame of
//! one stream with openh264; [`Stream`] is the pure part beside it — the
//! number and frame of a window's stream and when a new one starts.
//! Everything about openh264 lives here.

use nova_remote_protocol::surface::Rect;
use openh264::encoder::{
    BitRate, EncoderConfig, FrameRate, IntraFramePeriod, Profile, RateControlMode, UsageType, VuiConfig,
};
use openh264::formats::{BgraSliceU8, YUVBuffer};
use openh264::{OpenH264API, Timestamp};
use std::time::Duration;

/// The smallest side of a region that goes as H.264.
const MIN_SIDE: u32 = 64;
/// The larger side openh264 0.9.9 takes at most (`Encoder::reinit`).
const MAX_LONG: u32 = 3840;
/// The smaller side openh264 0.9.9 takes at most.
const MAX_SHORT: u32 = 2160;
/// The frames a second the encoder's rate control counts with.
const FRAME_RATE: f32 = 30.0;

/// The constant bitrate of a region, bits a second: 0.1 bit a pixel × w ×
/// h × 30. The encoder opens at it and never changes it.
pub fn bitrate(rect: Rect) -> u32 {
    u32::try_from(rect.area() * 3).unwrap_or(u32::MAX)
}

/// The even rectangle inside `rect` (YUV 4:2:0 wants even sides): the
/// start moved up to even, the length taken from the region's far edge
/// down to even, so it never ends past `rect`.
pub fn even(rect: Rect) -> Rect {
    let along = |start: u32, len: u32| {
        let end = u64::from(start) + u64::from(len);
        let start = u64::from(start) + u64::from(start % 2);
        let len = end.saturating_sub(start) & !1;
        (u32::try_from(start).unwrap_or(u32::MAX), u32::try_from(len).unwrap_or(0))
    };
    let (x, w) = along(rect.x, rect.w);
    let (y, h) = along(rect.y, rect.h);
    Rect::new(x, y, w, h)
}

/// Whether a region of this size goes as H.264: both sides at least 64,
/// the larger at most 3840 and the smaller at most 2160.
pub fn fits(rect: Rect) -> bool {
    let (long, short) = (rect.w.max(rect.h), rect.w.min(rect.h));
    short >= MIN_SIDE && long <= MAX_LONG && short <= MAX_SHORT
}

/// The stream of one window's region: its number, its last frame and its
/// key (even rectangle, `generation` of the window's memory). No codec.
#[derive(Debug, Default)]
pub struct Stream {
    key: Option<(Rect, u64)>,
    stream: u32,
    seq: u32,
    closed: bool,
}

/// The frame a commit encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub stream: u32,
    pub seq: u32,
    /// The even rectangle.
    pub rect: Rect,
    /// The first frame of a new stream: a new encoder, a key frame.
    pub new: bool,
}

impl Stream {
    /// The frame of the commit of detector rectangle `rect` on memory
    /// `generation`: the same stream while its key holds and it is not
    /// closed, else a new one numbered from the connection's `streams`.
    pub fn next(&mut self, rect: Rect, generation: u64, streams: &mut u32) -> Frame {
        let key = (even(rect), generation);
        let new = self.closed || self.key != Some(key);
        if new {
            self.key = Some(key);
            self.stream = *streams;
            *streams = streams.wrapping_add(1);
            self.seq = 0;
            self.closed = false;
        } else {
            self.seq = self.seq.wrapping_add(1);
        }
        Frame { stream: self.stream, seq: self.seq, rect: key.0, new }
    }

    /// The next frame is a new stream.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// `frame`, the last [`Stream::next`] gave, did not go (the encoder
    /// skipped it): the next frame takes its `seq`.
    pub fn skipped(&mut self, frame: Frame) {
        if !self.closed && (self.stream, self.seq) == (frame.stream, frame.seq) {
            self.seq = self.seq.wrapping_sub(1);
        }
    }
}

/// One frame out of the encoder, as VideoToolbox takes it.
#[derive(Debug)]
pub struct Encoded {
    /// The SPS, its NAL header first; empty but on the key frame.
    pub sps: Vec<u8>,
    /// The PPS, likewise.
    pub pps: Vec<u8>,
    /// The other NAL units, each after its 4-byte big-endian length.
    pub data: Vec<u8>,
}

impl Encoded {
    /// No frame: the encoder skipped it.
    pub fn is_empty(&self) -> bool {
        self.sps.is_empty() && self.pps.is_empty() && self.data.is_empty()
    }
}

/// openh264 for one stream of a `w`×`h` region.
pub struct Encoder {
    inner: openh264::encoder::Encoder,
    w: u32,
    h: u32,
    /// The region's rows, contiguous BGRA.
    rows: Vec<u8>,
    yuv: YUVBuffer,
    /// A key frame came out: until then each frame is asked as a key, so a
    /// skipped first frame leaves the stream still starting from one.
    keyed: bool,
}

impl Encoder {
    /// An encoder for a `w`×`h` region at its [`bitrate`]: Constrained
    /// Baseline, camera real time, constant bitrate, a key frame only
    /// first, BT.601 limited range written in the VUI, one thread.
    pub fn new(w: u32, h: u32) -> Result<Encoder, String> {
        let rect = Rect::new(0, 0, w, h);
        if !fits(rect) || !w.is_multiple_of(2) || !h.is_multiple_of(2) {
            return Err(format!("no H.264 encoder for a {w}×{h} region: sides even, 64..=3840 by 64..=2160"));
        }
        let config = EncoderConfig::new()
            .profile(Profile::Baseline)
            .usage_type(UsageType::CameraVideoRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate(rect)))
            .max_frame_rate(FrameRate::from_hz(FRAME_RATE))
            .skip_frames(false)
            .intra_frame_period(IntraFramePeriod::from_num_frames(0))
            .scene_change_detect(false)
            .num_threads(1)
            .vui(VuiConfig::bt601());
        let inner = openh264::encoder::Encoder::with_api_config(OpenH264API::from_source(), config)
            .map_err(|e| format!("openh264 encoder for {w}×{h}: {e}"))?;
        let (wu, hu) = (w as usize, h as usize);
        Ok(Encoder { inner, w, h, rows: vec![0; wu * hu * 4], yuv: YUVBuffer::new(wu, hu), keyed: false })
    }

    /// `rect` of the BGRA rows `pixels` (`stride` bytes a row) encoded with
    /// the time `at` of its commit.
    pub fn encode(&mut self, pixels: &[u8], stride: usize, rect: Rect, at: Duration) -> Result<Encoded, String> {
        if (rect.w, rect.h) != (self.w, self.h) {
            return Err(format!("{rect:?} is {}×{}, the encoder's region is {}×{}", rect.w, rect.h, self.w, self.h));
        }
        let row = self.w as usize * 4;
        let start = |y: u32| (y as usize).checked_mul(stride)?.checked_add((rect.x as usize).checked_mul(4)?);
        let last_end = rect.y.checked_add(rect.h - 1).and_then(start).and_then(|s| s.checked_add(row));
        let inside = (rect.x as usize).checked_mul(4).and_then(|x| x.checked_add(row)).is_some_and(|e| e <= stride);
        if !inside || last_end.is_none_or(|end| end > pixels.len()) {
            return Err(format!("{rect:?} is not in {} bytes of rows {stride} bytes apart", pixels.len()));
        }
        for (y, dst) in (rect.y..rect.y + rect.h).zip(self.rows.chunks_exact_mut(row)) {
            let s = start(y).ok_or_else(|| format!("row {y} of {rect:?} overflows"))?;
            dst.copy_from_slice(&pixels[s..s + row]);
        }
        self.yuv.read_bgra8(BgraSliceU8::new(&self.rows, (self.w as usize, self.h as usize)));
        let millis = u64::try_from(at.as_millis()).unwrap_or(u64::MAX).min(i64::MAX as u64);
        if !self.keyed {
            self.inner.force_intra_frame();
        }
        let stream = self
            .inner
            .encode_at(&self.yuv, Timestamp::from_millis(millis))
            .map_err(|e| format!("openh264 encoding {rect:?}: {e}"))?;
        let mut out = Encoded { sps: Vec::new(), pps: Vec::new(), data: Vec::new() };
        for layer in (0..stream.num_layers()).filter_map(|i| stream.layer(i)) {
            for nal in (0..layer.nal_count()).filter_map(|j| layer.nal_unit(j)) {
                let unit = nal.strip_prefix(&[0, 0, 0, 1]).or_else(|| nal.strip_prefix(&[0, 0, 1])).unwrap_or(nal);
                match unit.first().map(|b| b & 0x1f) {
                    None => {}
                    Some(7) => out.sps = unit.to_vec(),
                    Some(8) => out.pps = unit.to_vec(),
                    Some(_) => {
                        let len = u32::try_from(unit.len()).map_err(|_| format!("a NAL of {} bytes", unit.len()))?;
                        out.data.extend_from_slice(&len.to_be_bytes());
                        out.data.extend_from_slice(unit);
                    }
                }
            }
        }
        self.keyed |= !out.sps.is_empty();
        Ok(out)
    }
}

#[cfg(test)]
mod tests;
