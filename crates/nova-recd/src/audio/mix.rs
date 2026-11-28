// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The sources of a video's sound made one: each source's samples queue,
//! and what every source has is summed. A source that falls behind the
//! clock (a monitor of an output that went quiet, a microphone that
//! stalled) is filled with silence, so the sound keeps to the picture.

use std::collections::VecDeque;

/// Samples a second.
pub const RATE: u32 = 48_000;
/// Interleaved channels.
pub const CHANNELS: usize = 2;
/// How far behind the clock a source may be before silence fills it:
/// PipeWire hands samples over a quantum at a time, and pw-record's
/// latency on top; more than this and the source is not coming.
const LAG_FRAMES: u64 = RATE as u64 / 4;

pub struct Mix {
    /// Interleaved samples of each source not mixed yet.
    queues: Vec<VecDeque<i16>>,
    /// Samples each source gave (silence included) since the start.
    given: Vec<u64>,
}

impl Mix {
    pub fn new(sources: usize) -> Self {
        Self { queues: vec![VecDeque::new(); sources], given: vec![0; sources] }
    }

    /// Samples of source `i`, interleaved.
    pub fn push(&mut self, i: usize, samples: &[i16]) {
        self.queues[i].extend(samples);
        self.given[i] += samples.len() as u64;
    }

    /// Forget what came so far: the sound starts now.
    pub fn restart(&mut self) {
        for (q, g) in self.queues.iter_mut().zip(&mut self.given) {
            q.clear();
            *g = 0;
        }
    }

    /// `due` frames should have come by now: a source further behind than
    /// the lag gets silence up to it.
    pub fn keep_up(&mut self, due: u64) {
        let lag = LAG_FRAMES * CHANNELS as u64;
        let due = due * CHANNELS as u64;
        for (q, g) in self.queues.iter_mut().zip(&mut self.given) {
            if *g + lag < due {
                let missing = (due - lag - *g) / CHANNELS as u64 * CHANNELS as u64;
                q.extend(std::iter::repeat_n(0, missing as usize));
                *g += missing;
            }
        }
    }

    /// What every source has, summed, as interleaved floats.
    pub fn take(&mut self) -> Vec<f32> {
        let n = self.queues.iter().map(|q| q.len() / CHANNELS * CHANNELS).min().unwrap_or(0);
        self.mix(n)
    }

    /// At the end: what any source has, the others' silence beside it.
    pub fn take_all(&mut self) -> Vec<f32> {
        let n = self.queues.iter().map(|q| q.len() / CHANNELS * CHANNELS).max().unwrap_or(0);
        for q in &mut self.queues {
            q.resize(n.max(q.len()), 0);
        }
        self.mix(n)
    }

    fn mix(&mut self, n: usize) -> Vec<f32> {
        let mut out = vec![0f32; n];
        for q in &mut self.queues {
            for (o, s) in out.iter_mut().zip(q.drain(..n)) {
                *o += s as f32 / 32768.0;
            }
        }
        for o in &mut out {
            *o = o.clamp(-1.0, 1.0);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_every_source_has_is_summed() {
        let mut m = Mix::new(2);
        m.push(0, &[16384, -16384, 16384, 16384]);
        m.push(1, &[16384, 0]);
        assert_eq!(m.take(), [1.0, -0.5], "only the frame both have");
        m.push(1, &[32767, 32767]);
        assert_eq!(m.take(), [1.0, 1.0], "a sum past full is clipped");
        assert!(m.take().is_empty());
    }

    #[test]
    fn a_source_that_falls_behind_is_filled_with_silence() {
        let mut m = Mix::new(2);
        let second = RATE as u64;
        m.push(0, &vec![8192; second as usize * CHANNELS]);
        m.keep_up(second);
        let mixed = m.take();
        assert_eq!(mixed.len(), (second - LAG_FRAMES) as usize * CHANNELS, "up to the lag behind the clock");
        assert!(mixed.iter().all(|&s| s == 0.25));
        m.push(1, &[0; 8]);
        assert_eq!(m.take().len(), 8, "it comes back where it was");
    }

    #[test]
    fn the_end_takes_everything_and_a_restart_forgets() {
        let mut m = Mix::new(2);
        m.push(0, &[100, 100, 100, 100]);
        assert!(m.take().is_empty());
        assert_eq!(m.take_all().len(), 4);
        m.push(1, &[1, 1]);
        m.restart();
        assert!(m.take_all().is_empty());
    }
}
