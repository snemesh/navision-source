// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Мягкий» set. A click here is a short burst of band-passed noise
//! around 1 to 1.5 kHz with no pitch to ring (4 to 8 ms, decaying in about
//! 2 ms), and every
//! one a little different, as a real switch is; under it a faint low body.
//! What comes and goes is a quiet puff of air. Made to the measure of the
//! soft clicks of a launch video NovaOS's look follows, synthesized here.

use crate::synth::{Filter, Noise, Tone};
use crate::Sound;

/// `sound` in this set (see [`super::render`]): `variant` picks the noise
/// of a tick and nudges its band, so no two neighbours sound the same.
pub(super) fn render(sound: Sound, variant: u32) -> Vec<f32> {
    let mut out = Vec::new();
    let o = &mut out;
    let v = variant;
    match sound {
        Sound::Hover => tick(o, 1400.0 * nudge(v), 0.05, 0.0018, v, 0.0),
        Sound::Press => {
            tick(o, 1000.0, 0.11, 0.0022, v + 100, 0.0);
            // Let go: the same tick, about 7 dB quieter as heard (measured
            // on PipeWire: 0.05 here was 14 dB under the press).
            tick(o, 1200.0, 0.1, 0.0018, v + 200, 0.1);
        }
        Sound::SwitchOn => {
            tick(o, 1400.0, 0.08, 0.002, 300, 0.0);
            tick(o, 2100.0, 0.07, 0.0018, 301, 0.04);
        }
        Sound::SwitchOff => {
            tick(o, 2100.0, 0.045, 0.0018, 302, 0.0);
            tick(o, 1400.0, 0.05, 0.002, 303, 0.04);
        }
        Sound::Key => {
            // Space, Enter and the like (odd) knock lower.
            let f = if v % 2 == 1 { 800.0 } else { 1300.0 * nudge(v / 2) };
            tick(o, f, 0.07, 0.0016, v + 400, 0.0);
            // Typing is heard under the system's volume and Settings' own:
            // every key at one level, as loud as a hover — a burst of noise
            // peaks anywhere from 0.026 to 0.096 by its seed.
            level(o, if v % 2 == 1 { KEY_WIDE_PEAK } else { KEY_PEAK });
        }
        Sound::Output => {
            // The system types: the same soft key a few tones up and a
            // little lighter, so it is told from the user's own keys.
            tick(o, 2000.0 * nudge(v), 0.06, 0.0014, v + 600, 0.0);
            level(o, OUTPUT_PEAK);
        }
        Sound::Scroll => {
            // Under a hover: many in a row, under the text one reads.
            tick(o, 1700.0 * nudge(v), 0.03, 0.0012, v + 700, 0.0);
            level(o, SCROLL_PEAK);
        }
        Sound::Desk => {
            let (from, to) = if v % 2 == 1 { (2400.0, 800.0) } else { (800.0, 2400.0) };
            puff(o, from, to, 0.06, 0.1, 0.09, 37);
            tick(o, 1600.0, 0.03, 0.0018, 500, 0.16);
        }
        Sound::Open => {
            puff(o, 900.0, 2000.0, 0.05, 0.04, 0.05, 41);
            tick(o, 1800.0, 0.04, 0.0018, 501, 0.05);
        }
        Sound::Close => {
            tick(o, 1500.0, 0.05, 0.002, 502, 0.0);
            puff(o, 1800.0, 700.0, 0.045, 0.01, 0.045, 43);
        }
        Sound::Panel => {
            tick(o, 1500.0, 0.07, 0.002, 503, 0.0);
            puff(o, 1200.0, 2200.0, 0.025, 0.02, 0.03, 47);
        }
        Sound::Bar => {
            tick(o, 1700.0, 0.06, 0.0018, 504, 0.0);
            tick(o, 2300.0, 0.05, 0.0018, 505, 0.035);
            puff(o, 1500.0, 3000.0, 0.02, 0.03, 0.05, 53);
        }
        Sound::Shot => {
            for (at, k, seed) in [(0.0, 1.0, 506), (0.07, 0.7, 507)] {
                tick(o, 1100.0, 0.1 * k, 0.003, seed, at);
            }
        }
        Sound::Notice => {
            // A notice has to be noticed: two soft wooden notes.
            for (at, f) in [(0.0, 784.0), (0.11, 1046.5)] {
                Tone::new(f, 0.06, 0.06).attack(0.002).add(o, at);
                Tone::new(f * 3.9, 0.008, 0.01).attack(0.002).add(o, at);
                tick(o, f * 2.0, 0.025, 0.0015, 508, at);
            }
        }
        Sound::Denied => {
            for (at, seed) in [(0.0, 509), (0.09, 510)] {
                tick(o, 450.0, 0.1, 0.004, seed, at);
            }
        }
    }
    out
}

/// A key's peak, and a wide key's (Space, Enter): just over a hover's
/// 0.044, under a press's 0.105.
pub(super) const KEY_PEAK: f32 = 0.07;
pub(super) const KEY_WIDE_PEAK: f32 = 0.06;
/// The system's typing: a little under the user's keys, many in a row.
pub(super) const OUTPUT_PEAK: f32 = 0.055;
/// A notch of the wheel: well under a hover.
pub(super) const SCROLL_PEAK: f32 = 0.024;

/// `o` scaled to peak at `peak`.
pub(super) fn level(o: &mut [f32], peak: f32) {
    let now = o.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    if now > 0.0 {
        o.iter_mut().for_each(|x| *x *= peak / now);
    }
}

/// A band's centre factor within ±10 % picked by `variant` (modulo 16),
/// neighbours seven steps apart.
fn nudge(variant: u32) -> f32 {
    let step = (variant % 16) * 7 % 16;
    1.0 + (step as f32 - 7.5) / 7.5 * 0.1
}

/// White noise through a band keeps about a third of its peak in the few
/// milliseconds of a tick: the levels below are what is heard.
const TICK_GAIN: f32 = 3.5;
/// The same for a puff's narrower, sliding band over its longer life.
const PUFF_GAIN: f32 = 2.5;

/// One soft click at `f` Hz, peaking near `amp`: noise in a wide band, its
/// own for each `seed`, on a body of low noise 10 dB under it.
fn tick(o: &mut Vec<f32>, f: f32, amp: f32, tau: f32, seed: u32, at: f32) {
    let amp = amp * TICK_GAIN;
    let seed = seed.wrapping_mul(2_654_435_761).wrapping_add(17);
    Noise { amp, attack: 0.0004, tau, filter: Filter::Band(f, f, 1.0), seed }.add(o, at);
    Noise { amp: amp * 0.32, attack: 0.0006, tau: tau * 1.3, filter: Filter::Band(650.0, 650.0, 1.0), seed: seed ^ 0x5bd1 }.add(o, at);
}

/// A puff of air whose band slides from `from` to `to` Hz.
fn puff(o: &mut Vec<f32>, from: f32, to: f32, amp: f32, attack: f32, tau: f32, seed: u32) {
    Noise { amp: amp * PUFF_GAIN, attack, tau, filter: Filter::Band(from, to, 1.0), seed }.add(o, 0.0);
}
