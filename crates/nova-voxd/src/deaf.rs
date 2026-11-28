// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A microphone that is on and gives no sound: the capture program writes
//! nothing for seconds (the graph stalled, the source went away) or only
//! digital zeros (a muted or suspended source; a real room, even a quiet
//! one, is never exactly zero). The user sees a dictation that hears
//! nothing; the journal says why, once a session for each kind. Checked
//! at what already wakes the session — a read of the microphone or its
//! keepalive — never by a timer of its own.

use tokio::time::{Duration, Instant};

/// Reads come every ~100 ms (`pw-record --latency=100ms`); none for this
/// long is not a loaded machine's hiccup but a capture that stopped.
const GAP: Duration = Duration::from_secs(2);
/// Only zeros for this long: no microphone is that quiet.
const ZEROS: Duration = Duration::from_secs(10);

/// What is wrong with the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deafness {
    /// Nothing came for at least [`GAP`].
    Nothing(Duration),
    /// Only zeros for at least [`ZEROS`].
    Zeros(Duration),
}

/// One session's watch over its microphone.
pub struct Deaf {
    last_read: Instant,
    /// Since when only zeros came.
    zeros_since: Option<Instant>,
    told_gap: bool,
    told_zeros: bool,
}

impl Deaf {
    pub fn new(now: Instant) -> Self {
        Deaf { last_read: now, zeros_since: None, told_gap: false, told_zeros: false }
    }

    /// The microphone gave `pcm` at `now`.
    pub fn read(&mut self, pcm: &[u8], now: Instant) -> Option<Deafness> {
        let told = self.gap(now);
        self.last_read = now;
        if pcm.iter().any(|b| *b != 0) {
            self.zeros_since = None;
            return told;
        }
        let since = *self.zeros_since.get_or_insert(now);
        let long = now.saturating_duration_since(since);
        if long >= ZEROS && !self.told_zeros {
            self.told_zeros = true;
            tracing::warn!(zeros_ms = long.as_millis() as u64, "vox: the microphone gives only silence; is its source muted or suspended?");
            return Some(Deafness::Zeros(long));
        }
        told
    }

    /// Something else woke the session at `now` (its keepalive).
    pub fn tick(&mut self, now: Instant) -> Option<Deafness> {
        self.gap(now)
    }

    fn gap(&mut self, now: Instant) -> Option<Deafness> {
        let gap = now.saturating_duration_since(self.last_read);
        if gap < GAP || self.told_gap {
            return None;
        }
        self.told_gap = true;
        tracing::warn!(gap_ms = gap.as_millis() as u64, "vox: the microphone gave nothing for a while; did its source go away?");
        Some(Deafness::Nothing(gap))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_microphone_that_gives_nothing_or_only_zeros_is_told_once() {
        let mut deaf = Deaf::new(Instant::now());
        let sound = [1u8, 0, 2, 0];
        // Sound every 100 ms: all is well.
        for _ in 0..30 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert_eq!(deaf.read(&sound, Instant::now()), None);
            assert_eq!(deaf.tick(Instant::now()), None);
        }
        // Nothing for three seconds: the keepalive sees it, once.
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(deaf.tick(Instant::now()), Some(Deafness::Nothing(Duration::from_secs(3))));
        assert_eq!(deaf.read(&sound, Instant::now()), None, "said once");
        // Zeros for eleven seconds: once.
        let mut told = Vec::new();
        for _ in 0..110 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            told.extend(deaf.read(&[0; 4], Instant::now()));
        }
        assert_eq!(told, [Deafness::Zeros(Duration::from_secs(10))]);
        // A quiet room with a little noise is not zeros.
        let mut deaf = Deaf::new(Instant::now());
        for i in 0..200 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let pcm = if i % 50 == 0 { [1u8, 0, 0, 0] } else { [0; 4] };
            assert_eq!(deaf.read(&pcm, Instant::now()), None);
        }
    }
}
