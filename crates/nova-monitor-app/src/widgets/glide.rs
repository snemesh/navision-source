// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Readings glide to their new values instead of jumping: a ring's arc,
//! a bar, a needle and the number on them ease out over [`GLIDE`] after
//! each reading (once a second), and a bar leaves its peak behind for a
//! moment as a cap that settles after it. Frames come only while
//! something glides ([`Glide::moving`]); between readings all is still.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a change takes to settle. Why: long enough for the eye to
/// follow, well inside the second between readings.
pub const GLIDE: Duration = Duration::from_millis(400);
/// How far a peak cap settles at a reading, as a share of the bar's
/// height: a burst stays in sight for a few seconds.
const PEAK_FALL: f32 = 0.12;

/// What a value is: the widget, its part and which of them.
pub type Key = (usize, &'static str, usize);

#[derive(Debug, Clone, Copy)]
struct Track {
    from: f32,
    to: f32,
    peak_from: f32,
    peak_to: f32,
    since: Instant,
    /// The reading it last took: its peak settles once a reading.
    seen: Option<Instant>,
    /// The last frame that asked for it: those not asked go.
    frame: u64,
}

/// The values on the desk as they glide, by [`Key`].
#[derive(Debug, Default)]
pub struct Glide {
    tracks: HashMap<Key, Track>,
    /// When the last reading came: series slide in from it.
    reading: Option<Instant>,
    now: Option<Instant>,
    frame: u64,
    moving: bool,
}

/// Ease out (cubic) at `t` 0..=1.
fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

impl Glide {
    /// A frame begins at `now`.
    pub fn frame(&mut self, now: Instant) {
        self.now = Some(now);
        self.frame += 1;
        self.moving = false;
    }

    /// The frame ends: values no widget asked for are let go.
    pub fn done(&mut self) {
        let frame = self.frame;
        self.tracks.retain(|_, t| t.frame == frame);
    }

    /// A reading came at `at`.
    pub fn reading(&mut self, at: Instant) {
        self.reading = Some(at);
    }

    /// Whether anything drawn in this frame still glides.
    pub fn moving(&self) -> bool {
        self.moving
    }

    /// How far into its glide `since` is, 0..=1, eased.
    fn progress(&mut self, since: Instant) -> f32 {
        let now = self.now.unwrap_or(since);
        // The session's motion clock: slowed down with the rest of NovaOS's motion.
        let t = nova_anim::clock::between(since, now) / GLIDE.as_secs_f32();
        if t < 1.0 {
            self.moving = true;
        }
        ease(t)
    }

    /// Value `key` as shown now, gliding to `target` (from where it is
    /// shown when the target changes; at once the first time).
    pub fn value(&mut self, key: Key, target: f32) -> f32 {
        let now = self.now.unwrap_or_else(Instant::now);
        let frame = self.frame;
        let settled = now.checked_sub(GLIDE).unwrap_or(now);
        let reading = self.reading;
        let first = Track { from: target, to: target, peak_from: target, peak_to: target, since: settled, seen: reading, frame };
        let mut t = *self.tracks.entry(key).or_insert(first);
        let fresh = t.seen != reading;
        // A new target glides; at a new reading a peak above it settles too.
        if (target - t.to).abs() > 1e-4 || (fresh && t.peak_to > target + 1e-4) {
            let e = self.progress(t.since);
            let (shown, peak) = (t.from + (t.to - t.from) * e, t.peak_from + (t.peak_to - t.peak_from) * e);
            let peak_to = if fresh { target.max(peak - PEAK_FALL) } else { target.max(t.peak_to) };
            t = Track { from: shown, to: target, peak_from: peak, peak_to, since: now, seen: reading, frame };
        }
        t.seen = reading;
        t.frame = frame;
        self.tracks.insert(key, t);
        let e = self.progress(t.since);
        t.from + (t.to - t.from) * e
    }

    /// The peak cap of value `key` (asked with [`Glide::value`] in this
    /// frame), never under the value: where its last bursts reached.
    pub fn peak(&mut self, key: Key) -> Option<f32> {
        let t = *self.tracks.get(&key)?;
        let e = self.progress(t.since);
        Some(t.peak_from + (t.peak_to - t.peak_from) * e)
    }

    /// How far the last reading has slid in, 0..=1 (1: no reading yet, or
    /// settled): a series drawn `1 − slide` of a step to the right of its
    /// place moves in from the right.
    pub fn slide(&mut self) -> f32 {
        match self.reading {
            Some(at) => self.progress(at),
            None => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: Key = (0, "x", 0);

    #[test]
    fn a_value_glides_to_its_new_target_and_stops() {
        let t0 = Instant::now();
        let mut g = Glide::default();
        g.frame(t0);
        assert_eq!(g.value(K, 0.2), 0.2, "the first time: at once");
        assert!(!g.moving());
        g.frame(t0 + Duration::from_millis(10));
        let v = g.value(K, 0.8);
        assert!((v - 0.2).abs() < 0.01 && g.moving(), "just changed: still near the old value ({v})");
        g.frame(t0 + Duration::from_millis(210));
        let v = g.value(K, 0.8);
        assert!(v > 0.6 && v < 0.8 && g.moving(), "eased out: past halfway at half the time ({v})");
        g.frame(t0 + Duration::from_millis(500));
        assert_eq!(g.value(K, 0.8), 0.8);
        assert!(!g.moving(), "settled: no more frames");
    }

    #[test]
    fn a_peak_stays_above_a_falling_bar_and_settles_reading_by_reading() {
        let t0 = Instant::now();
        let mut g = Glide::default();
        g.frame(t0);
        g.value(K, 0.9);
        let mut at = t0;
        for (n, expect) in [(1, 0.78), (2, 0.66)] {
            at += Duration::from_secs(1);
            g.reading(at);
            g.frame(at);
            g.value(K, 0.1);
            g.frame(at + GLIDE);
            let v = g.value(K, 0.1);
            let p = g.peak(K).expect("asked this frame");
            assert!((v - 0.1).abs() < 1e-4 && (p - expect).abs() < 1e-4, "reading {n}: bar {v}, peak {p}");
        }
        at += Duration::from_secs(1);
        g.reading(at);
        g.frame(at);
        g.value(K, 0.95);
        g.frame(at + GLIDE);
        g.value(K, 0.95);
        assert!((g.peak(K).unwrap() - 0.95).abs() < 1e-4, "a new burst lifts it");
    }

    #[test]
    fn values_no_widget_asks_for_are_let_go() {
        let mut g = Glide::default();
        g.frame(Instant::now());
        g.value(K, 1.0);
        g.done();
        g.frame(Instant::now());
        g.done();
        assert!(g.tracks.is_empty());
    }

    #[test]
    fn a_reading_slides_in() {
        let t0 = Instant::now();
        let mut g = Glide::default();
        g.frame(t0);
        assert_eq!(g.slide(), 1.0, "nothing read: in place");
        g.reading(t0);
        assert!(g.slide() < 0.01 && g.moving());
        g.frame(t0 + GLIDE);
        assert_eq!(g.slide(), 1.0);
        assert!(!g.moving());
    }
}
