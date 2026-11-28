// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Audio at another rate for an engine that does not take [`super::RATE`]
//! (OpenAI's realtime transcription takes 24 kHz): linear interpolation
//! across chunk boundaries, s16le mono in and out. Speech recognition does
//! not need a better filter going up; nothing is lost going 16 → 24 kHz.

pub struct Resampler {
    from: u64,
    to: u64,
    /// The last sample of the previous chunk.
    prev: i16,
    /// The next output's place, in input samples × `to`, counted from `prev`.
    at: u64,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        // The first output is the first input sample (one step past `prev`).
        Self { from: from.into(), to: to.into(), prev: 0, at: to.into() }
    }

    /// `pcm` (whole samples) at the output rate.
    pub fn convert(&mut self, pcm: &[u8]) -> Vec<u8> {
        let input: Vec<i16> = pcm.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect();
        if input.is_empty() {
            return Vec::new();
        }
        let n = input.len() as u64;
        let sample = |i: u64| if i == 0 { self.prev } else { input[i as usize - 1] };
        let mut out = Vec::with_capacity((input.len() * self.to as usize / self.from as usize + 1) * 2);
        while self.at / self.to < n {
            let i = self.at / self.to;
            let (a, b) = (f32::from(sample(i)), f32::from(sample(i + 1)));
            let frac = (self.at % self.to) as f32 / self.to as f32;
            out.extend_from_slice(&((a + (b - a) * frac).round() as i16).to_le_bytes());
            self.at += self.from;
        }
        self.prev = input[input.len() - 1];
        self.at -= n * self.to;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    fn samples(pcm: &[u8]) -> Vec<i16> {
        pcm.as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect()
    }

    #[test]
    fn sixteen_to_twenty_four_keeps_time_and_shape() {
        let mut r = Resampler::new(16_000, 24_000);
        let ramp: Vec<i16> = (0..1600).map(|i| i * 10).collect();
        let out = samples(&r.convert(&pcm(&ramp)));
        // The last output waits for the next chunk's first sample.
        assert!((2399..=2400).contains(&out.len()), "100 ms stays 100 ms: {}", out.len());
        assert_eq!(&out[..4], &[0, 7, 13, 20], "a ramp stays a ramp");
        assert!(out.windows(2).all(|w| w[1] >= w[0]));
    }

    #[test]
    fn chunks_join_without_a_seam() {
        let ramp: Vec<i16> = (0..999).map(|i| i * 7).collect();
        let whole = samples(&Resampler::new(16_000, 24_000).convert(&pcm(&ramp)));
        let mut r = Resampler::new(16_000, 24_000);
        let mut pieces = Vec::new();
        for chunk in ramp.chunks(37) {
            pieces.extend(samples(&r.convert(&pcm(chunk))));
        }
        assert_eq!(pieces, whole);
        assert!(r.convert(&[]).is_empty());
    }
}
