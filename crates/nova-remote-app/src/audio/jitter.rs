// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The buffer between the network and the sound device: a lock-free ring
//! (`rtrb`, one writer, one reader). The network pushes chunks as they come
//! ([`Feed`]); the device's callback pulls as much as it plays ([`Play`]).
//!
//! The rules live in `pull`, the reader's side, because only the reader may
//! move the ring's head: (1) until 40 ms are gathered — after the start or
//! after running dry — it plays silence, so the sound does not stutter
//! chunk, gap, chunk; (2) above 80 ms the oldest goes, down to 40 ms, so a
//! burst after a stalled network does not leave the delay grown; (3) not
//! enough in the middle of playing: the tail is silence and it gathers again.
//!
//! `pull` neither allocates nor logs: it runs on the device's callback. The
//! counters are atomic, for the network side to read and log.

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Samples (i16, stereo interleaved) in `ms` milliseconds at `rate` samples a
/// second per channel.
fn samples(rate: u32, ms: usize) -> usize {
    rate as usize * 2 * ms / 1000
}

/// Samples the ring holds: 500 ms at `rate`.
pub fn cap(rate: u32) -> usize {
    samples(rate, 500)
}

/// Samples gathered before it plays: 40 ms at `rate`.
pub fn target(rate: u32) -> usize {
    samples(rate, 40)
}

/// Samples above which the oldest goes, down to [`target`]: 80 ms at `rate`.
pub fn max(rate: u32) -> usize {
    samples(rate, 80)
}

/// What went wrong on the way, counted for the log.
#[derive(Debug, Default)]
pub struct Stats {
    underruns: AtomicU64,
    rejected: AtomicU64,
    trimmed: AtomicU64,
}

impl Stats {
    /// Times the device asked for more than there was while playing.
    pub fn underruns(&self) -> u64 {
        self.underruns.load(Ordering::Relaxed)
    }

    /// Samples of chunks that did not fit in a full ring: the device is not
    /// taking the sound.
    pub fn rejected(&self) -> u64 {
        self.rejected.load(Ordering::Relaxed)
    }

    /// Samples thrown away as the oldest above 80 ms: the network brought a
    /// burst.
    pub fn trimmed(&self) -> u64 {
        self.trimmed.load(Ordering::Relaxed)
    }

    /// Samples thrown away for either reason.
    pub fn dropped(&self) -> u64 {
        self.rejected() + self.trimmed()
    }
}

/// The two halves of one ring.
pub struct Jitter;

impl Jitter {
    /// A ring for sound at `rate` samples a second per channel, stereo: the
    /// device's rate, which is the server's too.
    #[allow(clippy::new_ret_no_self)] // a ring is made as its two halves, the feed and the player
    pub fn new(rate: u32) -> (Feed, Play) {
        let (tx, rx) = RingBuffer::new(cap(rate));
        let stats = Arc::new(Stats::default());
        let (target, max) = (target(rate), max(rate));
        (Feed { tx, stats: stats.clone() }, Play { rx, playing: false, target, max, stats })
    }
}

/// The network's half: puts chunks in.
pub struct Feed {
    tx: Producer<i16>,
    stats: Arc<Stats>,
}

impl Feed {
    /// A chunk of s16 little-endian samples. A ring too full for it throws
    /// the chunk away at once: that happens only while the device stopped,
    /// and what is there is newer than nothing.
    pub fn push(&mut self, pcm: &[u8]) {
        let (pairs, _odd) = pcm.as_chunks::<2>();
        let samples = pairs.iter().map(|&b| i16::from_le_bytes(b));
        let n = pairs.len();
        match self.tx.write_chunk_uninit(n) {
            Ok(chunk) => {
                chunk.fill_from_iter(samples);
            }
            Err(_) => {
                self.stats.rejected.fetch_add(n as u64, Ordering::Relaxed);
            }
        }
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }
}

/// The device's half: takes samples out.
pub struct Play {
    rx: Consumer<i16>,
    /// Gathered 40 ms and playing, as opposed to gathering.
    playing: bool,
    /// [`target`] and [`max`] at the ring's rate, counted once.
    target: usize,
    max: usize,
    stats: Arc<Stats>,
}

impl Play {
    /// Fill the device's buffer of i16 samples.
    pub fn pull(&mut self, out: &mut [i16]) {
        self.fill(out, 0, |s| s);
    }

    /// Fill the device's buffer of f32 samples: i16 divided by 32768.
    pub fn pull_f32(&mut self, out: &mut [f32]) {
        self.fill(out, 0.0, |s| f32::from(s) / 32_768.0);
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    fn fill<T: Copy>(&mut self, out: &mut [T], silence: T, convert: impl Fn(i16) -> T) {
        if !self.playing {
            if self.rx.slots() < self.target {
                out.fill(silence);
                return;
            }
            self.playing = true;
        }
        // Asking for no more than `slots()` cannot fail: the chunks below
        // always come.
        let have = self.rx.slots();
        if have > self.max {
            let old = have - self.target;
            if let Ok(chunk) = self.rx.read_chunk(old) {
                chunk.commit_all();
                self.stats.trimmed.fetch_add(old as u64, Ordering::Relaxed);
            }
        }
        let n = self.rx.slots().min(out.len());
        if let Ok(chunk) = self.rx.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            for (o, &s) in out.iter_mut().zip(a.iter().chain(b)) {
                *o = convert(s);
            }
            chunk.commit_all();
        }
        if n < out.len() {
            out[n..].fill(silence);
            self.stats.underruns.fetch_add(1, Ordering::Relaxed);
            self.playing = false;
        }
    }
}
