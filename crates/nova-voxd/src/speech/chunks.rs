// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A speech's sound as the client takes it ([`nova_voice::audio`]): s16le
//! mono at [`OUT_RATE`] in chunks of [`OUT_CHUNK_SAMPLES`], numbered from 0
//! with their offsets. Whatever a voice makes — WAV or raw, any rate, mono
//! or stereo — is mixed down to one channel and brought to that rate
//! (linear, as [`crate::stt::resample`] does). Pure: no clock, no I/O.

use super::Pcm;
use crate::stt::resample::Resampler;
use nova_voice::audio::{Chunk, Samples, OUT_CHUNK_SAMPLES, OUT_RATE};

#[derive(Default)]
pub struct Chunker {
    /// The voice's format and the converter from it, once it is known.
    from: Option<(Pcm, Option<Resampler>)>,
    /// Samples at the out rate not yet in a whole chunk.
    rest: Vec<u8>,
    next: u32,
    /// Samples given in chunks so far.
    given: u64,
}

impl Chunker {
    /// Takes `bytes` of whole frames of `pcm`; the whole chunks they complete.
    pub fn push(&mut self, pcm: Pcm, bytes: &[u8]) -> Vec<Chunk> {
        let (_, resampler) = self.from.get_or_insert_with(|| (pcm, (pcm.rate != OUT_RATE).then(|| Resampler::new(pcm.rate, OUT_RATE))));
        let mono = mono(pcm.channels, bytes);
        match resampler {
            Some(r) => self.rest.extend(r.convert(&mono)),
            None => self.rest.extend(mono),
        }
        let mut out = Vec::new();
        while self.rest.len() >= OUT_CHUNK_SAMPLES * 2 {
            let pcm: Vec<u8> = self.rest.drain(..OUT_CHUNK_SAMPLES * 2).collect();
            out.push(self.chunk(pcm));
        }
        out
    }

    /// The sound ended: what is left, as a last shorter chunk.
    pub fn finish(&mut self) -> Option<Chunk> {
        let rest = std::mem::take(&mut self.rest);
        (rest.len() >= 2).then(|| self.chunk(rest))
    }

    /// Samples given in chunks so far: where the next chunk starts.
    pub fn given(&self) -> u64 {
        self.given
    }

    fn chunk(&mut self, pcm: Vec<u8>) -> Chunk {
        let chunk = Chunk { chunk: self.next, offset: self.given, pcm: Samples(pcm) };
        self.next += 1;
        self.given += chunk.pcm.len() as u64;
        chunk
    }
}

/// Whole frames of `channels` interleaved s16le samples as one channel: their mean.
fn mono(channels: u16, bytes: &[u8]) -> Vec<u8> {
    let channels = usize::from(channels.max(1));
    if channels == 1 {
        return bytes.to_vec();
    }
    bytes
        .chunks_exact(2 * channels)
        .flat_map(|frame| {
            let sum: i32 = frame.as_chunks::<2>().0.iter().map(|s| i32::from(i16::from_le_bytes(*s))).sum();
            ((sum / channels as i32) as i16).to_le_bytes()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: Pcm = Pcm { rate: OUT_RATE, channels: 1 };

    #[test]
    fn chunks_are_numbered_in_a_row_with_their_offsets() {
        let mut c = Chunker::default();
        assert!(c.push(OUT, &[0; 1000]).is_empty(), "not a whole chunk yet");
        let chunks = c.push(OUT, &vec![1; OUT_CHUNK_SAMPLES * 4]);
        assert_eq!(chunks.iter().map(|c| (c.chunk, c.offset)).collect::<Vec<_>>(), [(0, 0), (1, OUT_CHUNK_SAMPLES as u64)]);
        assert!(chunks.iter().all(|c| c.pcm.len() == OUT_CHUNK_SAMPLES));
        let last = c.finish().expect("the rest");
        assert_eq!((last.chunk, last.offset, last.pcm.len()), (2, 2 * OUT_CHUNK_SAMPLES as u64, 500));
        assert_eq!(c.given(), 2 * OUT_CHUNK_SAMPLES as u64 + 500);
        assert!(c.finish().is_none(), "nothing more");
    }

    #[test]
    fn another_rate_and_stereo_come_out_as_mono_at_the_out_rate() {
        let mut c = Chunker::default();
        // A second of 16 kHz stereo: left 100, right 300.
        let frame = [100i16.to_le_bytes(), 300i16.to_le_bytes()].concat();
        let second: Vec<u8> = frame.iter().copied().cycle().take(16_000 * 4).collect();
        let chunks = c.push(Pcm { rate: 16_000, channels: 2 }, &second);
        let samples: u64 = chunks.iter().map(|c| c.pcm.len() as u64).sum::<u64>() + c.finish().map_or(0, |c| c.pcm.len() as u64);
        assert!((OUT_RATE as u64 - 2..=OUT_RATE as u64).contains(&samples), "{samples}");
        let first = &chunks[1].pcm.0;
        assert_eq!(i16::from_le_bytes([first[0], first[1]]), 200, "the mean of both channels");
    }
}
