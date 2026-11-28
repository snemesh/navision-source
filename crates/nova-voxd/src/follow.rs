// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a voice on the cleaned microphone follows the speakers'
//! loudness: what the echo canceller lets through of them rises and falls
//! with them, a little later (the room and the canceller's delay); the
//! user's own voice and other sounds of the room do not. A diagnostic for
//! the journal of the double-talk detector ([`crate::doubletalk`]): when
//! «the user's voice over the speakers» was taken, how closely the
//! microphone's loudness tracked the speakers' at the best delay — near 1,
//! it was most likely their echo; near 0 or below, something else.
//! Pure: two loudness envelopes in, a correlation and a delay out.

use std::time::{Duration, Instant};

/// Frames with less variety than this (dB) say nothing of following: a
/// flat line correlates with anything or nothing.
const FLAT: f32 = 1.0;

/// How the microphone followed the speakers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Follow {
    /// Pearson's correlation of the two loudness envelopes, −1…1.
    pub likeness: f32,
    /// The speakers' sound came this much before the microphone's.
    pub lag: Duration,
    /// Frames compared: the fewer, the more a match may be chance (the
    /// best of many delays over 15 frames reaches about 0.6 by chance;
    /// 0.9 and more is their echo).
    pub frames: usize,
}

/// `mic`: the microphone's loudness (dB) at its frames' moments, oldest
/// first; `far(at)`: the speakers' loudness at a moment, if recorded.
/// The best correlation over delays from zero to `lookback` in `step`s.
pub fn follow(mic: &[(Instant, f32)], far: impl Fn(Instant) -> Option<f32>, lookback: Duration, step: Duration) -> Option<Follow> {
    if mic.len() < 4 || step.is_zero() || spread(mic.iter().map(|(_, db)| *db)) < FLAT {
        return None;
    }
    let mut best: Option<Follow> = None;
    let mut lag = Duration::ZERO;
    while lag <= lookback {
        let pairs: Option<Vec<(f32, f32)>> = mic.iter().map(|(at, m)| Some((*m, far(at.checked_sub(lag)?)?))).collect();
        if let Some(pairs) = pairs.filter(|p| spread(p.iter().map(|(_, f)| *f)) >= FLAT) {
            let likeness = pearson(&pairs);
            if best.is_none_or(|b| likeness > b.likeness) {
                best = Some(Follow { likeness, lag, frames: pairs.len() });
            }
        }
        lag += step;
    }
    best
}

/// Highest less lowest.
fn spread(values: impl Iterator<Item = f32>) -> f32 {
    let (lo, hi) = values.fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    hi - lo
}

fn pearson(pairs: &[(f32, f32)]) -> f32 {
    let n = pairs.len() as f32;
    let (mx, my) = pairs.iter().fold((0.0, 0.0), |(a, b), (x, y)| (a + x, b + y));
    let (mx, my) = (mx / n, my / n);
    let (mut sxy, mut sxx, mut syy) = (0.0, 0.0, 0.0);
    for (x, y) in pairs {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    if sxx <= 0.0 || syy <= 0.0 {
        return 0.0;
    }
    sxy / (sxx * syy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    /// The speakers' loudness, a syllable every 160 ms.
    fn speakers(i: i64) -> f32 {
        if i.rem_euclid(10) < 5 { -12.0 } else { -30.0 }
    }

    fn envelope(t: Instant, from: i64, n: i64, db: impl Fn(i64) -> f32) -> Vec<(Instant, f32)> {
        (from..from + n).map(|i| (t + FRAME * i as u32, db(i))).collect()
    }

    #[test]
    fn an_echo_follows_the_speakers_a_little_later_and_a_voice_does_not() {
        let t = Instant::now();
        let far = |at: Instant| Some(speakers((at.duration_since(t).as_millis() / 16) as i64));
        // The canceller let them through 5 frames (80 ms) later, 4 dB quieter.
        let echo = envelope(t, 30, 24, |i| speakers(i - 5) - 4.0);
        let f = follow(&echo, far, Duration::from_millis(400), FRAME).unwrap();
        assert!(f.likeness > 0.95 && f.lag == Duration::from_millis(80), "{f:?}");
        // The user: syllables of their own pace.
        let voice = envelope(t, 30, 24, |i| if i.rem_euclid(7) < 4 { -20.0 } else { -35.0 });
        let f = follow(&voice, far, Duration::from_millis(400), FRAME).unwrap();
        assert!(f.likeness < 0.6, "{f:?}");
    }

    #[test]
    fn flat_or_missing_loudness_says_nothing() {
        let t = Instant::now();
        let far = |_: Instant| Some(-15.0);
        let voice = envelope(t, 30, 24, |i| if i % 3 == 0 { -20.0 } else { -30.0 });
        assert_eq!(follow(&voice, far, Duration::from_millis(400), FRAME), None, "the speakers flat");
        let steady = envelope(t, 30, 24, |_| -20.0);
        assert_eq!(follow(&steady, |at: Instant| Some(speakers((at.duration_since(t).as_millis() / 16) as i64)), Duration::from_millis(400), FRAME), None);
        assert_eq!(follow(&voice, |_: Instant| None, Duration::from_millis(400), FRAME), None, "nothing recorded");
    }
}
