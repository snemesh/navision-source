// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Input latency in the statistics, from the kernel's stamp of an event
//! ([`crate::input::clock::stamp_of`]) — or, for the agent's hands, from
//! when their step was due, so the checks that drive the hands measure the
//! same way ([`crate::agent::hands`]): how long the loop took to read it,
//! how long until it went out to the clients (the flush after the dispatch
//! that read it), and how long pointer motions took to the vblank of the
//! frame that drew the cursor: the first of a frame's motions (the longest
//! any of them waited) and the last (how fresh the cursor on screen is).
//! Each as avg / p95 / max over the
//! period, and how many events each wake of the loop read (a 1000 Hz mouse
//! wakes it about every millisecond).

use std::{fmt, time::{Duration, Instant}};

/// Buckets of [`Latency`]: each [`STEP`] times wider than the one before,
/// from [`FIRST_US`]; the last takes everything beyond. 10 µs × 1.1^120 is
/// about 1 s: latencies past that are not pacing, and their max is exact.
const BUCKETS: usize = 120;
const FIRST_US: f64 = 10.0;
/// A p95 read from the buckets is within 10 % of the true one.
const STEP: f64 = 1.1;

/// Latencies of one kind in a period: their sum, max and a log histogram
/// for the 95th percentile — a fixed 480 bytes however many events come.
#[derive(Debug, Clone)]
pub struct Latency {
    count: u32,
    total: Duration,
    max: Duration,
    buckets: [u32; BUCKETS],
}

impl Default for Latency {
    fn default() -> Self {
        Self { count: 0, total: Duration::ZERO, max: Duration::ZERO, buckets: [0; BUCKETS] }
    }
}

impl Latency {
    pub fn add(&mut self, d: Duration) {
        self.count += 1;
        self.total += d;
        self.max = self.max.max(d);
        self.buckets[bucket(d)] += 1;
    }

    /// avg, p95 and max in ms; `None` without samples.
    pub fn summary(&self) -> Option<LatencyReport> {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let p95 = self.quantile(0.95)?;
        Some(LatencyReport { count: self.count, avg_ms: ms(self.total) / self.count as f64, p95_ms: ms(p95), max_ms: ms(self.max) })
    }

    /// The `q` quantile (0..1) within a bucket's width; `None` without samples.
    pub fn quantile(&self, q: f64) -> Option<Duration> {
        if self.count == 0 {
            return None;
        }
        let rank = (self.count as f64 * q).ceil().max(1.0) as u32;
        let mut seen = 0;
        let i = self.buckets.iter().position(|&n| {
            seen += n;
            seen >= rank
        });
        // The bucket's upper edge, never past the largest sample.
        Some(i.map_or(self.max, |i| upper_edge(i).min(self.max)))
    }
}

fn bucket(d: Duration) -> usize {
    let us = d.as_secs_f64() * 1e6;
    if us <= FIRST_US {
        return 0;
    }
    ((us / FIRST_US).ln() / STEP.ln()).ceil().min((BUCKETS - 1) as f64) as usize
}

fn upper_edge(i: usize) -> Duration {
    if i == BUCKETS - 1 {
        return Duration::MAX;
    }
    Duration::from_secs_f64(FIRST_US * STEP.powi(i as i32) / 1e6)
}

/// One kind's line: how many, avg / p95 / max in ms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LatencyReport {
    pub count: u32,
    pub avg_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

impl fmt::Display for LatencyReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} avg {:.2} p95 {:.2} max {:.2} ms", self.count, self.avg_ms, self.p95_ms, self.max_ms)
    }
}

/// The input counters of one period.
#[derive(Debug, Clone, Default)]
pub struct InputStats {
    /// From the kernel's stamp to the loop reading the event.
    read: Latency,
    /// From the stamp of the first event not yet sent to the flush that sent it.
    to_client: Latency,
    /// From the stamp of a frame's first pointer motion to its vblank.
    to_flip: Latency,
    /// From the stamp of its last one.
    last_to_flip: Latency,
    /// The first event read and not yet flushed to the clients.
    unsent: Option<Instant>,
    events: u32,
    /// Wakes of the loop that read input.
    wakes: u32,
    /// The current wake read input already.
    in_wake: bool,
}

impl InputStats {
    /// An event the kernel stamped `at` was read `now`.
    pub fn read(&mut self, at: Instant, now: Instant) {
        self.read.add(now.saturating_duration_since(at));
        self.unsent = Some(self.unsent.map_or(at, |u| u.min(at)));
        self.events += 1;
        if !std::mem::take(&mut self.in_wake) {
            self.wakes += 1;
        }
        self.in_wake = true;
    }

    /// What was read went out to the clients `now`; the wake is over.
    pub fn flushed(&mut self, now: Instant) {
        if let Some(at) = self.unsent.take() {
            self.to_client.add(now.saturating_duration_since(at));
        }
        self.in_wake = false;
    }

    /// A frame of pointer motions stamped `first` to `last` came on screen
    /// at the vblank `shown`.
    pub fn shown(&mut self, first: Instant, last: Instant, shown: Instant) {
        self.to_flip.add(shown.saturating_duration_since(first));
        self.last_to_flip.add(shown.saturating_duration_since(last));
    }

    pub fn take(&mut self) -> InputReport {
        let report = InputReport {
            events: self.events,
            wakes: self.wakes,
            read: self.read.summary(),
            to_client: self.to_client.summary(),
            to_flip: self.to_flip.summary(),
            last_to_flip: self.last_to_flip.summary(),
        };
        // An event read and not yet sent belongs to the next period.
        *self = Self { unsent: self.unsent, in_wake: self.in_wake, ..Self::default() };
        report
    }
}

/// The input part of a logged period.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct InputReport {
    pub events: u32,
    pub wakes: u32,
    pub read: Option<LatencyReport>,
    pub to_client: Option<LatencyReport>,
    pub to_flip: Option<LatencyReport>,
    pub last_to_flip: Option<LatencyReport>,
}

impl fmt::Display for InputReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let part = |l: &Option<LatencyReport>| l.map_or("none".to_owned(), |l| l.to_string());
        write!(
            f,
            "input {} events in {} wakes, read {}, to client {}, pointer to flip: first {}, last {}",
            self.events,
            self.wakes,
            part(&self.read),
            part(&self.to_client),
            part(&self.to_flip),
            part(&self.last_to_flip)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{InputStats, Latency};
    use std::time::{Duration, Instant};

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn p95_is_read_from_the_buckets_within_their_width() {
        let mut l = Latency::default();
        for i in 1..=100 {
            l.add(Duration::from_micros(100 * i));
        }
        let r = l.summary().unwrap();
        assert_eq!(r.count, 100);
        assert!((r.avg_ms - 5.05).abs() < 1e-9 && (r.max_ms - 10.0).abs() < 1e-9, "{r:?}");
        // The true p95 is 9.5 ms; the bucket's edge is at most 10 % above.
        assert!(r.p95_ms >= 9.5 && r.p95_ms <= 9.5 * 1.1, "{r:?}");
        assert!(Latency::default().summary().is_none());
    }

    #[test]
    fn a_latency_past_the_last_bucket_reads_as_the_max() {
        let mut l = Latency::default();
        l.add(Duration::from_secs(5));
        assert_eq!(l.summary().unwrap().p95_ms, 5000.0);
        l.add(Duration::ZERO);
        assert_eq!(l.summary().unwrap().max_ms, 5000.0);
    }

    #[test]
    fn events_go_to_the_client_from_the_first_unsent_one() {
        let t0 = Instant::now();
        let mut s = InputStats::default();
        // A wake reads three motions of a 1000 Hz mouse, then flushes.
        s.read(t0, t0 + MS / 4);
        s.read(t0 + MS / 8, t0 + MS / 4);
        s.read(t0 + MS / 5, t0 + MS / 4);
        s.flushed(t0 + MS / 2);
        // The next wake: one event, flushed at once.
        s.read(t0 + MS, t0 + MS + MS / 10);
        s.flushed(t0 + MS + MS / 5);
        // A flush with nothing read sends nothing.
        s.flushed(t0 + 2 * MS);
        s.shown(t0, t0 + 7 * MS, t0 + 8 * MS);
        let r = s.take();
        assert_eq!((r.events, r.wakes), (4, 2));
        let to_client = r.to_client.unwrap();
        assert_eq!(to_client.count, 2);
        assert!((to_client.max_ms - 0.5).abs() < 1e-9, "{to_client:?}");
        assert!((r.to_flip.unwrap().max_ms - 8.0).abs() < 1e-9);
        assert!((r.last_to_flip.unwrap().max_ms - 1.0).abs() < 1e-9);
        assert_eq!(s.take().to_client, None);
    }

    #[test]
    fn an_event_not_yet_sent_carries_into_the_next_period() {
        let t0 = Instant::now();
        let mut s = InputStats::default();
        s.read(t0, t0);
        let _ = s.take();
        s.flushed(t0 + 3 * MS);
        assert!((s.take().to_client.unwrap().avg_ms - 3.0).abs() < 1e-9);
    }
}
