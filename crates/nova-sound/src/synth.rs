// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the theme's sounds are made of: sine partials that glide and decay,
//! bursts of filtered noise, and a faint room around them. Everything is
//! computed, nothing is recorded, and the same recipe always gives the same
//! samples.

/// Samples per second of every sound.
pub const RATE: u32 = 48_000;

/// Below this a decaying part is silent and ends.
const FLOOR: f32 = 3e-4;

/// The sample index of `secs` seconds.
pub fn at(secs: f32) -> usize {
    (secs.max(0.0) * RATE as f32).round() as usize
}

/// How long a part with an exponential decay of `tau` s from `amp` lasts
/// until it falls under [`FLOOR`].
fn ring(amp: f32, tau: f32) -> f32 {
    tau * (amp.abs() / FLOOR).max(1.0).ln()
}

/// The envelope: a quarter sine up over `attack` s, then `e^(-t/tau)`.
fn envelope(t: f32, attack: f32, tau: f32) -> f32 {
    if t < attack {
        (t / attack * std::f32::consts::FRAC_PI_2).sin()
    } else {
        (-(t - attack) / tau).exp()
    }
}

/// A sine partial: its pitch glides from `freq` to `to` over `glide` s
/// (exponentially, as a struck thing settles), its loudness rises over
/// `attack` s and decays with the time constant `tau`.
#[derive(Debug, Clone, Copy)]
pub struct Tone {
    pub freq: f32,
    pub to: f32,
    pub glide: f32,
    pub amp: f32,
    pub attack: f32,
    pub tau: f32,
}

impl Tone {
    /// A steady partial at `freq`.
    pub const fn new(freq: f32, amp: f32, tau: f32) -> Self {
        Tone { freq, to: freq, glide: 0.0, amp, attack: 0.0005, tau }
    }

    pub const fn glide(self, to: f32, glide: f32) -> Self {
        Tone { to, glide, ..self }
    }

    pub const fn attack(self, attack: f32) -> Self {
        Tone { attack, ..self }
    }

    /// Add it into `out` from `start` s on, growing `out` as needed.
    pub fn add(&self, out: &mut Vec<f32>, start: f32) {
        let n = at(self.attack + ring(self.amp, self.tau));
        let from = at(start);
        grow(out, from + n);
        let mut phase = 0.0f32;
        for i in 0..n {
            let t = i as f32 / RATE as f32;
            let f = if self.glide > 0.0 && t < self.glide * 4.0 {
                self.to + (self.freq - self.to) * (-t / self.glide).exp()
            } else {
                self.to
            };
            phase += std::f32::consts::TAU * f / RATE as f32;
            out[from + i] += self.amp * envelope(t, self.attack, self.tau) * phase.sin();
        }
    }
}

/// What a burst of noise is filtered with.
#[derive(Debug, Clone, Copy)]
pub enum Filter {
    LowPass(f32),
    HighPass(f32),
    /// A band around a centre that slides from the first to the second
    /// frequency over the burst, with its width (Q).
    Band(f32, f32, f32),
}

/// A burst of filtered white noise, shaped like a [`Tone`]; `seed` picks
/// the noise, so one recipe always sounds the same.
#[derive(Debug, Clone, Copy)]
pub struct Noise {
    pub amp: f32,
    pub attack: f32,
    pub tau: f32,
    pub filter: Filter,
    pub seed: u32,
}

impl Noise {
    pub fn add(&self, out: &mut Vec<f32>, start: f32) {
        let n = at(self.attack + ring(self.amp, self.tau));
        let from = at(start);
        grow(out, from + n);
        let mut rng = Rng(self.seed | 1);
        let mut bq = Biquad::default();
        let span = n.max(1) as f32;
        for i in 0..n {
            // The sliding band is computed anew every 32 samples.
            if i % 32 == 0 {
                bq.set(match self.filter {
                    Filter::LowPass(f) => Coeffs::low_pass(f, 0.707),
                    Filter::HighPass(f) => Coeffs::high_pass(f, 0.707),
                    Filter::Band(a, b, q) => Coeffs::band(a * (b / a).powf(i as f32 / span), q),
                });
            }
            let t = i as f32 / RATE as f32;
            out[from + i] += self.amp * envelope(t, self.attack, self.tau) * bq.run(rng.white());
        }
    }
}

/// A faint room: two early reflections, so a chime does not end dry.
pub fn room(out: &mut Vec<f32>, amount: f32) {
    let taps = [(at(0.017), 0.6 * amount), (at(0.031), 0.35 * amount)];
    let len = out.len() + taps[1].0;
    grow(out, len);
    for i in (0..out.len()).rev() {
        for &(d, g) in &taps {
            if i >= d {
                out[i] += g * out[i - d];
            }
        }
    }
}

/// End the sound by `most` s at the latest, its last `fade` s faded to
/// zero, so none stops on a step or rings on unheard. A short sound fades
/// over its last fifth at most: the fade is for its tail, not for a second
/// click inside it.
pub fn finish(out: &mut Vec<f32>, fade: f32, most: f32) {
    out.truncate(at(most));
    while out.last().is_some_and(|s| s.abs() < FLOOR) {
        out.pop();
    }
    let n = at(fade).min(out.len() / 5);
    let len = out.len();
    for i in 0..n {
        out[len - n + i] *= 1.0 - (i + 1) as f32 / n as f32;
    }
}

fn grow(out: &mut Vec<f32>, len: usize) {
    if out.len() < len {
        out.resize(len, 0.0);
    }
}

/// xorshift32: noise that is the same on every machine.
struct Rng(u32);

impl Rng {
    fn white(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

/// The coefficients of a biquad, normalized (RBJ's audio EQ cookbook).
#[derive(Debug, Clone, Copy, Default)]
struct Coeffs {
    b: [f32; 3],
    a: [f32; 2],
}

impl Coeffs {
    fn of(f: f32, q: f32, b: impl Fn(f32, f32) -> [f32; 3]) -> Self {
        let w = std::f32::consts::TAU * f.clamp(20.0, RATE as f32 * 0.45) / RATE as f32;
        let alpha = w.sin() / (2.0 * q);
        let a0 = 1.0 + alpha;
        let [b0, b1, b2] = b(w.cos(), alpha);
        Coeffs { b: [b0 / a0, b1 / a0, b2 / a0], a: [-2.0 * w.cos() / a0, (1.0 - alpha) / a0] }
    }

    fn low_pass(f: f32, q: f32) -> Self {
        Self::of(f, q, |c, _| [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0])
    }

    fn high_pass(f: f32, q: f32) -> Self {
        Self::of(f, q, |c, _| [(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0])
    }

    /// A band pass whose peak stays at 0 dB.
    fn band(f: f32, q: f32) -> Self {
        Self::of(f, q, |_, alpha| [alpha, 0.0, -alpha])
    }
}

#[derive(Debug, Default)]
struct Biquad {
    c: Coeffs,
    x: [f32; 2],
    y: [f32; 2],
}

impl Biquad {
    fn set(&mut self, c: Coeffs) {
        self.c = c;
    }

    fn run(&mut self, x: f32) -> f32 {
        let Coeffs { b, a } = self.c;
        let y = b[0] * x + b[1] * self.x[0] + b[2] * self.x[1] - a[0] * self.y[0] - a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0, |m, x| m.max(x.abs()))
    }

    #[test]
    fn a_tone_rings_down_to_silence_and_starts_where_asked() {
        let mut out = Vec::new();
        Tone::new(1000.0, 0.5, 0.01).add(&mut out, 0.1);
        assert!(out[..at(0.1)].iter().all(|&s| s == 0.0));
        assert!((peak(&out) - 0.5).abs() < 0.02, "{}", peak(&out));
        assert!(out.len() < at(0.1 + 0.15), "a 10 ms decay is over well within 150 ms: {}", out.len());
        assert!(out.last().unwrap().abs() < 1e-3);
    }

    #[test]
    fn a_band_keeps_its_band_and_noise_is_the_same_each_time() {
        let burst = |f| {
            let mut out = Vec::new();
            Noise { amp: 0.3, attack: 0.0, tau: 0.05, filter: Filter::Band(f, f, 4.0), seed: 7 }.add(&mut out, 0.0);
            out
        };
        assert_eq!(burst(2000.0), burst(2000.0));
        // A narrow band leaves a fraction of white noise's energy.
        let energy: f32 = burst(2000.0).iter().map(|s| s * s).sum::<f32>() / burst(2000.0).len() as f32;
        assert!(energy > 0.0 && energy < 0.3 * 0.3 / 3.0 / 4.0, "{energy}");
    }

    #[test]
    fn the_end_is_faded_and_trimmed() {
        let mut out = vec![0.5; 1000];
        out.extend([0.0; 200]);
        finish(&mut out, 0.001, 1.0);
        assert_eq!(out.len(), 1000);
        finish(&mut out, 0.001, 0.01);
        assert_eq!(out.len(), at(0.01), "cut at the most");
        assert_eq!(*out.last().unwrap(), 0.0);
        let mut short = vec![0.5; 1000];
        finish(&mut short, 1.0, 1.0);
        assert_eq!(short[799], 0.5, "only the last fifth of a short sound fades");
        let mut empty = Vec::new();
        finish(&mut empty, 0.01, 1.0);
        assert!(empty.is_empty());
    }

    #[test]
    fn the_room_adds_its_echo_after_the_sound() {
        let mut out = vec![1.0];
        room(&mut out, 0.5);
        assert_eq!(out[0], 1.0);
        assert!((out[at(0.017)] - 0.3).abs() < 1e-6);
        assert_eq!(out.len(), 1 + at(0.031));
    }
}
