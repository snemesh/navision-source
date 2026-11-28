// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sound's encoder: interleaved float samples in, AAC packets out
//! (FFmpeg's own encoder, on the processor: a few microseconds a frame).

use super::mix::{CHANNELS, RATE};
use crate::encode::av::{again, check, Frame, Packet};
use ffmpeg_sys_next as ff;
use std::{ffi::c_int, ptr};

/// Bits a second: clear speech and music, a small share of the video's.
const BIT_RATE: i64 = 160_000;

pub struct Aac {
    pub codec: *mut ff::AVCodecContext,
    /// Interleaved samples short of a whole frame.
    pending: Vec<f32>,
    /// Frames (samples a channel) encoded: the next frame's time.
    pts: i64,
    frame_size: usize,
}

// SAFETY: used from one thread at a time (the service's).
unsafe impl Send for Aac {}

impl Aac {
    pub fn new() -> Result<Self, String> {
        // SAFETY: FFmpeg's documented calls, each checked; the context is
        // freed on the error path (Drop).
        unsafe {
            let encoder = ff::avcodec_find_encoder(ff::AVCodecID::AV_CODEC_ID_AAC);
            if encoder.is_null() {
                return Err("FFmpeg has no AAC encoder".into());
            }
            let codec = ff::avcodec_alloc_context3(encoder);
            if codec.is_null() {
                return Err("no memory for the sound's encoder".into());
            }
            let mut aac = Self { codec, pending: Vec::new(), pts: 0, frame_size: 0 };
            (*codec).sample_fmt = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP;
            (*codec).sample_rate = RATE as c_int;
            #[cfg(ffmpeg_channel_layout)]
            ff::av_channel_layout_default(&mut (*codec).ch_layout, CHANNELS as c_int);
            #[cfg(not(ffmpeg_channel_layout))]
            {
                (*codec).channel_layout = ff::av_get_default_channel_layout(CHANNELS as c_int) as u64;
                (*codec).channels = CHANNELS as c_int;
            }
            (*codec).bit_rate = BIT_RATE;
            (*codec).time_base = ff::AVRational { num: 1, den: RATE as c_int };
            (*codec).flags |= ff::AV_CODEC_FLAG_GLOBAL_HEADER as c_int;
            check("opening the AAC encoder", ff::avcodec_open2(codec, encoder, ptr::null_mut()))?;
            aac.frame_size = ((*codec).frame_size as usize).max(1);
            Ok(aac)
        }
    }

    /// Interleaved `samples` → the packets that came of them, to `out`.
    pub fn push(&mut self, samples: &[f32], out: &mut dyn FnMut(&Packet) -> Result<(), String>) -> Result<(), String> {
        self.pending.extend_from_slice(samples);
        let whole = self.frame_size * CHANNELS;
        let mut at = 0;
        while self.pending.len() - at >= whole {
            self.send(at, self.frame_size)?;
            at += whole;
            self.drain(out)?;
        }
        self.pending.drain(..at);
        Ok(())
    }

    /// The rest, a short last frame, and what the encoder holds.
    pub fn finish(&mut self, out: &mut dyn FnMut(&Packet) -> Result<(), String>) -> Result<(), String> {
        let left = self.pending.len() / CHANNELS;
        if left > 0 {
            self.send(0, left)?;
            self.pending.clear();
        }
        // SAFETY: a null frame flushes the encoder.
        check("ending the sound", unsafe { ff::avcodec_send_frame(self.codec, ptr::null()) })?;
        self.drain(out)
    }

    /// Encode `n` frames of the pending samples from `at`, as planes.
    fn send(&mut self, at: usize, n: usize) -> Result<(), String> {
        let frame = Frame::new()?;
        // SAFETY: the frame's buffers are made for `n` samples of each
        // channel, and only those are written.
        unsafe {
            let f = frame.0;
            (*f).nb_samples = n as c_int;
            (*f).format = ff::AVSampleFormat::AV_SAMPLE_FMT_FLTP as c_int;
            (*f).sample_rate = RATE as c_int;
            #[cfg(ffmpeg_channel_layout)]
            check("the sound's layout", ff::av_channel_layout_copy(&mut (*f).ch_layout, &(*self.codec).ch_layout))?;
            #[cfg(not(ffmpeg_channel_layout))]
            {
                (*f).channel_layout = (*self.codec).channel_layout;
                (*f).channels = (*self.codec).channels;
            }
            check("a frame of sound", ff::av_frame_get_buffer(f, 0))?;
            for ch in 0..CHANNELS {
                let plane = std::slice::from_raw_parts_mut((*f).data[ch].cast::<f32>(), n);
                for (i, s) in plane.iter_mut().enumerate() {
                    *s = self.pending[at + i * CHANNELS + ch];
                }
            }
            (*f).pts = self.pts;
            self.pts += n as i64;
            check("encoding sound", ff::avcodec_send_frame(self.codec, f))?;
        }
        Ok(())
    }

    fn drain(&mut self, out: &mut dyn FnMut(&Packet) -> Result<(), String>) -> Result<(), String> {
        let packet = Packet::new()?;
        loop {
            // SAFETY: the codec is open and the packet live.
            let code = unsafe { ff::avcodec_receive_packet(self.codec, packet.0) };
            if again(code) {
                return Ok(());
            }
            check("taking a packet of sound", code)?;
            out(&packet)?;
            // SAFETY: the packet is reused for the next one.
            unsafe { ff::av_packet_unref(packet.0) };
        }
    }
}

impl Drop for Aac {
    fn drop(&mut self) {
        // SAFETY: frees the context once and nulls it.
        unsafe { ff::avcodec_free_context(&mut self.codec) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_of_sound_comes_out_as_packets() {
        let mut aac = Aac::new().unwrap();
        let mut packets = 0;
        let mut out = |p: &Packet| {
            // SAFETY: a filled packet.
            assert!(unsafe { (*p.0).size } > 0);
            packets += 1;
            Ok(())
        };
        let tone: Vec<f32> = (0..RATE as usize).flat_map(|i| [((i as f32) / 20.0).sin() * 0.3; CHANNELS]).collect();
        aac.push(&tone[..1000], &mut out).unwrap();
        aac.push(&tone[1000..], &mut out).unwrap();
        aac.finish(&mut out).unwrap();
        // 48 000 samples in frames of 1024, and the encoder's priming.
        assert!((47..=50).contains(&packets), "{packets} packets");
        assert_eq!(aac.pts, RATE as i64);
    }
}
