// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reveal pacing: a model's bursty deltas become an even stream of births.
//!
//! A real stream arrives in bursts (#1694: 360–495 ms pauses, then ~10 deltas
//! at once, up to 110 characters in one 60 Hz frame). Birth times are spread
//! at the stream's smoothed rate behind a bounded lag, as Vercel AI SDK's
//! `smoothStream` paces chunks, but with catch-up instead of a fixed delay:
//! <https://ai-sdk.dev/docs/reference/ai-sdk-core/smooth-stream>.
//! Only paint times move: transcript, layout, selection and storage take the
//! whole text at arrival, and every queued unit is born by `arrival + LAG`.
use std::{ops::Range, time::{Duration, Instant}};
use unicode_segmentation::UnicodeSegmentation;

/// Longest a unit waits behind its arrival. Half of the measured burst pauses
/// (360–495 ms): a burst's text spreads into the pause before it instead of
/// landing in one frame, while the reveal never trails the model by more
/// than ~1/4 s (one short word at the measured 240 characters/s rate).
pub(super) const LAG: Duration = Duration::from_millis(250);
/// Memory of the rate estimate: about one burst cycle of the measured stream,
/// so one pause does not stall the reveal and one burst does not race it.
const RATE_MEMORY_S: f32 = 1.0;
/// Births per appearance duration. Each live birth is one more clipped draw
/// (and, for Fog, one blur) of its run: this bounds them by the duration,
/// like the ~16 deltas a 650 ms tail of the replay's 40 ms stream held.
const STEPS_PER_DURATION: u32 = 16;
/// Steps no finer than a 60 Hz frame (finer ones paint nothing new) and no
/// coarser than the model's own median delta interval (~50 ms).
const STEP_MIN: Duration = Duration::from_micros(16_667);
const STEP_MAX: Duration = Duration::from_millis(50);

#[derive(Clone, Default)]
pub(super) struct Pace {
    /// Where the last scheduled unit is born: the next one is not earlier.
    frontier: Option<Instant>,
    /// Exponentially decayed count of arrived units (rate × memory).
    mass: f32,
    last: Option<Instant>,
    /// Birth times are rounded down to this grid, so adjacent units and
    /// adjacent deltas share births.
    epoch: Option<Instant>,
}

pub(super) fn step(duration: Duration) -> Duration {
    (duration / STEPS_PER_DURATION).clamp(STEP_MIN, STEP_MAX)
}

impl Pace {
    /// Units per second the stream brought lately, `n` just arrived included.
    /// The decayed count is divided by the memory it actually had, so the
    /// first deltas are not mistaken for a slow stream. The first one is
    /// taken to have been written over one LAG: spread over it, not dumped.
    fn rate(&mut self, n: usize, now: Instant) -> f32 {
        let dt = self.last.map_or(0.0, |l| nova_anim::clock::between(l, now));
        self.mass = self.mass * (-dt / RATE_MEMORY_S).exp() + n as f32;
        self.last = Some(now);
        let lived = nova_anim::clock::between(*self.epoch.get_or_insert(now), now) + LAG.as_secs_f32();
        self.mass / (RATE_MEMORY_S * (1.0 - (-lived / RATE_MEMORY_S).exp()))
    }

    /// Births for `fresh` ranges of `text` arriving at `now`, with `queued`
    /// births not yet started (removed by the caller) planned again in front
    /// of them: `(bytes, at, queued)` per grapheme run, in order, contiguous
    /// equal times merged. Re-planning the queue with each delta lets a burst
    /// behind a full queue still spread instead of piling up at `now + LAG`;
    /// a queued unit only moves earlier, so each unit is born within LAG of
    /// its own arrival and never before an earlier one.
    pub fn schedule(&mut self, text: &str, queued: &[(Range<usize>, Instant)], fresh: &[Range<usize>], now: Instant,
        step: Duration) -> Vec<(Range<usize>, Instant, bool)> {
        let split = |r: &Range<usize>| text[r.clone()].grapheme_indices(true)
            .map(move |(at, g)| r.start + at..r.start + at + g.len()).collect::<Vec<_>>();
        let mut units: Vec<(Range<usize>, Option<Instant>)> = queued.iter()
            .flat_map(|(r, at)| split(r).into_iter().map(move |u| (u, Some(*at)))).collect();
        let fresh_units: usize = fresh.iter().map(|r| split(r).len()).sum();
        units.extend(fresh.iter().flat_map(|r| split(r).into_iter().map(|u| (u, None))));
        let mut out: Vec<(Range<usize>, Instant, bool)> = Vec::new();
        if units.is_empty() { return out; }
        let rate = if fresh_units > 0 { self.rate(fresh_units, now) } else { self.mass / RATE_MEMORY_S };
        let start = if queued.is_empty() { self.frontier.filter(|f| *f > now).unwrap_or(now) } else { now };
        // Catch up: a backlog of the whole LAG is revealed three times faster
        // than the stream, so the reveal returns to the model instead of
        // settling a fixed delay behind it (smoothStream's fixed pace would).
        let backlog = self.frontier.map_or(0.0, |f| nova_anim::clock::between(now, f)) / LAG.as_secs_f32();
        let speed = rate * (1.0 + 2.0 * backlog.min(1.0));
        let wanted = if speed > 0.0 { Duration::from_secs_f32(units.len() as f32 / speed) } else { LAG };
        let end = (start + wanted).min(now + LAG).max(start);
        let epoch = self.epoch.unwrap_or(now);
        let grid = step.as_nanos().max(1);
        let n = units.len() as u32;
        for (i, (unit, was)) in units.into_iter().enumerate() {
            let at = start + (end - start) * i as u32 / n;
            let at = was.map_or(at, |w| at.min(w));
            // Up to the grid: never before arrival (it would skip the fade's
            // start), and deltas of one burst that land in one cell share it
            // and are planned again together, instead of each starting `now`.
            let at = epoch + Duration::from_nanos((at - epoch).as_nanos().div_ceil(grid) as u64 * grid as u64);
            match out.last_mut() {
                Some(last) if last.1 == at && last.2 == was.is_some() && last.0.end == unit.start => last.0.end = unit.end,
                _ => out.push((unit, at, was.is_some())),
            }
        }
        self.frontier = Some(end);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration { Duration::from_millis(n) }

    #[test]
    fn a_burst_is_spread_but_never_trails_its_arrival_by_more_than_the_lag() {
        let now = Instant::now();
        let mut pace = Pace::default();
        let text = "x".repeat(110);
        let births = pace.schedule(&text, &[], std::slice::from_ref(&(0..110)), now, step(ms(650)));
        assert!(births.len() > 4, "110 characters are not born in one frame: {}", births.len());
        assert!(births[0].1 <= now + step(ms(650)), "the first unit waits at most one step");
        assert!(births.iter().all(|b| b.1 >= now && b.1 <= now + LAG));
        assert_eq!(births.iter().map(|b| b.0.len()).sum::<usize>(), 110, "every unit is scheduled");
        assert!(births.windows(2).all(|w| w[0].0.end == w[1].0.start && w[0].1 < w[1].1));
    }

    #[test]
    fn a_steady_stream_is_born_continuously_and_keeps_order_across_deltas() {
        let now = Instant::now();
        let mut pace = Pace::default();
        let mut text = String::new();
        let mut last = now;
        for k in 0..40u32 {
            let at = now + ms(50) * k;
            let from = text.len();
            text.push_str("слово ");
            for (range, born, _) in pace.schedule(&text, &[], std::slice::from_ref(&(from..text.len())), at, step(ms(650))) {
                assert!(born >= last && born >= at && born <= at + LAG, "delta {k}: {range:?}");
                last = born;
            }
        }
        // In the steady state the reveal returns to the model: no lasting backlog.
        let behind = pace.frontier.unwrap() - (now + ms(50) * 39);
        assert!(behind <= ms(60), "{behind:?} behind");
    }

    #[test]
    fn graphemes_are_never_split() {
        let now = Instant::now();
        let mut pace = Pace::default();
        let text = "👩‍💻e\u{301}ок";
        for (range, _, _) in pace.schedule(text, &[], std::slice::from_ref(&(0..text.len())), now, step(ms(650))) {
            assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
            assert!(text[range].graphemes(true).count() >= 1);
        }
    }

    #[test]
    fn steps_are_bounded_by_the_frame_and_the_model_interval() {
        assert_eq!(step(ms(100)), STEP_MIN);
        assert_eq!(step(ms(650)), Duration::from_micros(40_625));
        assert_eq!(step(ms(1500)), STEP_MAX);
    }
}
