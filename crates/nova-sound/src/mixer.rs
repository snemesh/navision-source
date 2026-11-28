// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sounds that overlap play together: the [`Mixer`] holds the ones still
//! sounding and gives out their sum, a block at a time, as 16-bit samples.

use std::sync::Arc;

/// Sounds sounding at once; past it the oldest gives way. A fast run along
/// the Dock overlaps four or five ticks at most.
const VOICES: usize = 12;

struct Voice {
    pcm: Arc<[f32]>,
    at: usize,
    gain: f32,
}

#[derive(Default)]
pub struct Mixer {
    voices: Vec<Voice>,
}

impl Mixer {
    /// Start `pcm` at the next block, scaled by `gain`.
    pub fn add(&mut self, pcm: Arc<[f32]>, gain: f32) {
        if self.voices.len() == VOICES {
            self.voices.remove(0);
        }
        self.voices.push(Voice { pcm, at: 0, gain });
    }

    /// Whether anything still sounds.
    pub fn busy(&self) -> bool {
        !self.voices.is_empty()
    }

    /// The next `n` samples of the sum (silence once nothing sounds),
    /// little-endian s16 bytes.
    pub fn pull(&mut self, n: usize) -> Vec<u8> {
        let mut sum = vec![0.0f32; n];
        for v in &mut self.voices {
            let take = (v.pcm.len() - v.at).min(n);
            for (s, x) in sum.iter_mut().zip(&v.pcm[v.at..v.at + take]) {
                *s += x * v.gain;
            }
            v.at += take;
        }
        self.voices.retain(|v| v.at < v.pcm.len());
        sum.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples(bytes: &[u8]) -> Vec<i16> {
        bytes.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect()
    }

    #[test]
    fn overlapping_sounds_add_up_and_end() {
        let mut m = Mixer::default();
        m.add(Arc::from(vec![0.25f32; 3]), 1.0);
        assert_eq!(samples(&m.pull(2)), [8191, 8191]);
        m.add(Arc::from(vec![0.5f32; 2]), 0.5);
        assert_eq!(samples(&m.pull(2)), [16383, 8191], "the second starts at the next block");
        assert!(!m.busy());
        assert_eq!(samples(&m.pull(2)), [0, 0]);
    }

    #[test]
    fn the_sum_clips_instead_of_wrapping_and_old_voices_give_way() {
        let mut m = Mixer::default();
        for _ in 0..VOICES + 3 {
            m.add(Arc::from(vec![0.3f32; 4]), 1.0);
        }
        assert_eq!(m.voices.len(), VOICES);
        assert_eq!(samples(&m.pull(1)), [32767]);
    }
}
