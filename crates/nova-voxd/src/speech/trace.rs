// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A piece's path to the speakers, for the journal: when it was asked, when
//! its voice began to make sound and how fast, how long it waited in the
//! queue, the moments the player ran dry (it had played all it was given
//! and the next sound was not made yet: heard as a stutter), its pauses,
//! and how much later than its sound the player finished (a graph that
//! stalls under load plays slower than the sound). One line when the piece
//! ends however it ends ([`Trace`]'s drop) and one per dry moment, the
//! first [`DRY_LOGGED`] of them: the journal grows by a few lines a piece,
//! never by a clock. Counts and times only — never the words or the sound.
//! Each line carries the processor's pressure and load at that moment, to
//! set a stutter against what the machine was doing.

use super::{tape::length, Pcm};
use nova_voice::Provider;
use std::time::Duration;
use tokio::time::Instant;

/// A player starved for less than this is not heard: the player's own
/// buffer ([`super::tape::PLAYER_LAG`]) covers a late sample by about so much.
pub const DRY_MIN: Duration = Duration::from_millis(40);
/// Dry moments of one piece logged each on its own line; the rest only count
/// in its summary (a voice that starves all through says so once, not a
/// hundred times).
const DRY_LOGGED: u32 = 5;

/// What the queue knows of a piece when it starts playing.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub provider: Provider,
    /// The client asked for it.
    pub asked: Instant,
    /// Its voice began making its sound (the queue makes the next pieces ahead).
    pub making: Option<Instant>,
}

/// One piece's record.
#[derive(Debug)]
pub struct Trace {
    id: u64,
    timing: Timing,
    pcm: Option<Pcm>,
    /// Chunks of sound that came, the first and the last one's moment, bytes in all.
    chunks: u32,
    first_chunk: Option<Instant>,
    last_chunk: Option<Instant>,
    made: u64,
    /// Its first sound went to a player.
    first_sound: Option<Instant>,
    dry: u32,
    dry_total: Duration,
    dry_longest: Duration,
    pauses: u32,
    /// The player finished this much later than its sound (heard to its end).
    late: Option<Duration>,
    pub outcome: Outcome,
    /// Why it failed, when it did: the voice's or the player's reason.
    pub error: Option<String>,
}

/// How a piece ended, for its summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Heard to its end.
    Heard,
    /// It failed (the voice or the player).
    Failed,
    /// Hushed, cut off by a conversation, or its client went away.
    Cut,
}

impl Trace {
    pub fn new(id: u64, timing: Timing) -> Self {
        let none = Duration::ZERO;
        Trace {
            id,
            timing,
            pcm: None,
            chunks: 0,
            first_chunk: None,
            last_chunk: None,
            made: 0,
            first_sound: None,
            dry: 0,
            dry_total: none,
            dry_longest: none,
            pauses: 0,
            late: None,
            outcome: Outcome::Cut,
            error: None,
        }
    }

    /// `n` bytes of `pcm` sound came at `now`.
    pub fn made(&mut self, pcm: Pcm, n: usize, now: Instant) {
        self.pcm = Some(pcm);
        self.chunks += 1;
        self.made += n as u64;
        self.first_chunk.get_or_insert(now);
        self.last_chunk = Some(now);
    }

    /// The first sound went to a player.
    pub fn sounds(&mut self, now: Instant) {
        self.first_sound.get_or_insert(now);
    }

    pub fn paused(&mut self) {
        self.pauses += 1;
    }

    /// The player had played all it was given `gap` before more came, at
    /// `at` into the piece's sound. Returns whether it was heard ([`DRY_MIN`]).
    pub fn dry(&mut self, gap: Duration, at: Duration) -> bool {
        if gap < DRY_MIN {
            return false;
        }
        self.dry += 1;
        self.dry_total += gap;
        self.dry_longest = self.dry_longest.max(gap);
        if self.dry <= DRY_LOGGED {
            let made = self.pcm.map_or(Duration::ZERO, |pcm| length(pcm, self.made));
            let (cpu_some_avg10, load1) = load();
            tracing::info!(
                id = self.id, provider = ?self.timing.provider, n = self.dry, gap_ms = gap.as_millis(), at_ms = at.as_millis(),
                made_ms = made.as_millis(), cpu_some_avg10, load1,
                "speech: the player ran dry, the next sound was not made yet (heard as a stutter)"
            );
        }
        true
    }

    /// Dry moments heard so far, and their time in all.
    #[cfg(test)]
    pub fn dried(&self) -> (u32, Duration) {
        (self.dry, self.dry_total)
    }

    /// Heard to its end: the player finished `late` after its last sound should have been heard.
    pub fn finished(&mut self, late: Duration) {
        self.late = Some(late);
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        let ms = |d: Option<Duration>| d.map(|d| d.as_millis() as u64);
        let since = |a: Option<Instant>, b: Option<Instant>| a.zip(b).map(|(a, b)| b.saturating_duration_since(a));
        let now = Instant::now();
        let sound = self.pcm.map(|pcm| length(pcm, self.made));
        let making = since(self.first_chunk, self.last_chunk);
        // How much faster than heard the voice made its sound: under 1, it could not keep up.
        let pace = sound.zip(making).filter(|(_, m)| *m >= Duration::from_millis(200)).map(|(s, m)| s.as_secs_f32() / m.as_secs_f32());
        let (cpu_some_avg10, load1) = load();
        tracing::info!(
            id = self.id,
            outcome = ?self.outcome,
            error = self.error.as_deref(),
            provider = ?self.timing.provider,
            sound_ms = ms(sound),
            wall_ms = ms(since(self.first_sound, Some(now))),
            queue_ms = ms(since(Some(self.timing.asked), self.first_sound)),
            first_audio_ms = ms(since(self.timing.making, self.first_chunk)),
            making_ms = ms(making),
            pace,
            chunks = self.chunks,
            dry = self.dry,
            dry_ms = self.dry_total.as_millis() as u64,
            dry_longest_ms = self.dry_longest.as_millis() as u64,
            pauses = self.pauses,
            player_late_ms = ms(self.late),
            cpu_some_avg10,
            load1,
            "speech: a piece ended"
        );
    }
}

/// The processor's pressure (`/proc/pressure/cpu`, the share of the last
/// 10 s some task waited for a processor, %) and the run queue over a
/// minute (`/proc/loadavg`): two small reads, only when a line is written.
fn load() -> (Option<f32>, Option<f32>) {
    let psi = std::fs::read_to_string("/proc/pressure/cpu").ok().and_then(|t| pressure(&t));
    let load = std::fs::read_to_string("/proc/loadavg").ok().and_then(|t| t.split_whitespace().next()?.parse().ok());
    (psi, load)
}

/// `some avg10=…` of a PSI file.
fn pressure(text: &str) -> Option<f32> {
    let line = text.lines().find(|l| l.starts_with("some "))?;
    line.split_whitespace().find_map(|f| f.strip_prefix("avg10="))?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PCM: Pcm = Pcm { rate: 24_000, channels: 1 };

    #[test]
    fn the_pressure_is_read_from_its_some_line() {
        let text = "some avg10=12.50 avg60=3.10 avg300=1.00 total=123\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
        assert_eq!(pressure(text), Some(12.5));
        assert_eq!(pressure("full avg10=1.00\n"), None);
        assert_eq!(pressure(""), None);
    }

    #[test]
    fn short_starvation_is_not_a_stutter_and_dry_moments_add_up() {
        let t = Instant::now();
        let mut trace = Trace::new(7, Timing { provider: Provider::Soniox, asked: t, making: Some(t) });
        trace.made(PCM, 48_000, t);
        assert!(!trace.dry(Duration::from_millis(10), Duration::from_secs(1)), "covered by the player's buffer");
        for gap in [100, 300, 50] {
            assert!(trace.dry(Duration::from_millis(gap), Duration::from_secs(1)));
        }
        assert_eq!((trace.dry, trace.dry_total, trace.dry_longest), (3, Duration::from_millis(450), Duration::from_millis(300)));
        // More than are logged one by one still count.
        for _ in 0..10 {
            trace.dry(Duration::from_millis(60), Duration::from_secs(2));
        }
        assert_eq!(trace.dry, 13);
        assert_eq!(trace.outcome, Outcome::Cut, "until told otherwise, a piece dropped was cut off");
    }
}
