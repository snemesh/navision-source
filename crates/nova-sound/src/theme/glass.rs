// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Стекло» set: glassy ticks of pitched partials under the pointer,
//! soft chimes for what comes and goes.

use crate::synth::{room, Filter, Noise, Tone};
use crate::Sound;

/// `sound` in this set (see [`super::render`]): a hover's pitch nudged by
/// the icon, so a run along the Dock is not one note.
pub(super) fn render(sound: Sound, variant: u32) -> Vec<f32> {
    let mut out = Vec::new();
    let o = &mut out;
    match sound {
        Sound::Hover => {
            let f = 2350.0 * detune(variant);
            Tone::new(f, 0.055, 0.007).glide(f * 0.97, 0.004).attack(0.0004).add(o, 0.0);
            Tone::new(f * 2.71, 0.02, 0.0035).add(o, 0.0);
            Noise { amp: 0.03, attack: 0.0002, tau: 0.0012, filter: Filter::Band(5200.0, 5200.0, 0.9), seed: 11 }.add(o, 0.0);
        }
        Sound::Press => {
            Tone::new(1150.0, 0.09, 0.014).glide(880.0, 0.012).add(o, 0.0);
            Tone::new(2900.0, 0.035, 0.005).add(o, 0.0);
            Tone::new(180.0, 0.05, 0.02).attack(0.001).add(o, 0.0);
            Noise { amp: 0.06, attack: 0.0002, tau: 0.002, filter: Filter::LowPass(3500.0), seed: 23 }.add(o, 0.0);
        }
        Sound::SwitchOn => {
            tick(o, 1400.0, 0.0);
            tick(o, 2100.0, 0.045);
        }
        Sound::SwitchOff => {
            tick(o, 2100.0, 0.0);
            tick(o, 1400.0, 0.045);
        }
        Sound::Desk => {
            let (from, to) = if variant % 2 == 1 { (2600.0, 700.0) } else { (700.0, 2600.0) };
            Noise { amp: 0.09, attack: 0.09, tau: 0.07, filter: Filter::Band(from, to, 1.2), seed: 37 }.add(o, 0.0);
            Tone::new(1900.0, 0.035, 0.012).add(o, 0.12);
            Tone::new(1900.0 * 2.71, 0.01, 0.004).add(o, 0.12);
        }
        Sound::Open => {
            chime(o, 1318.5, 0.06, 0.0);
            chime(o, 1975.5, 0.05, 0.05);
            room(o, 0.25);
        }
        Sound::Close => {
            Tone::new(880.0, 0.08, 0.035).glide(520.0, 0.05).attack(0.001).add(o, 0.0);
            Noise { amp: 0.02, attack: 0.0002, tau: 0.002, filter: Filter::Band(3000.0, 3000.0, 1.0), seed: 41 }.add(o, 0.0);
        }
        Sound::Panel => {
            Tone::new(620.0, 0.07, 0.03).glide(880.0, 0.02).attack(0.002).add(o, 0.0);
            Tone::new(1760.0, 0.015, 0.015).add(o, 0.0);
        }
        Sound::Bar => {
            chime(o, 1568.0, 0.035, 0.0);
            chime(o, 2349.3, 0.03, 0.028);
            chime(o, 3136.0, 0.025, 0.056);
            Noise { amp: 0.012, attack: 0.01, tau: 0.08, filter: Filter::HighPass(6000.0), seed: 53 }.add(o, 0.0);
            room(o, 0.3);
        }
        Sound::Shot => {
            for (at, k) in [(0.0, 1.0), (0.07, 0.7)] {
                Noise { amp: 0.09 * k, attack: 0.0003, tau: 0.004, filter: Filter::Band(2500.0, 2500.0, 0.8), seed: 61 }.add(o, at);
                Tone::new(150.0, 0.07 * k, 0.015).attack(0.001).add(o, at);
            }
        }
        Sound::Notice => {
            bell(o, 880.0, 0.07, 0.0);
            bell(o, 1318.5, 0.07, 0.09);
            room(o, 0.3);
        }
        Sound::Denied => {
            for at in [0.0, 0.09] {
                Tone::new(330.0, 0.09, 0.03).glide(300.0, 0.02).attack(0.002).add(o, at);
            }
        }
        Sound::Scroll => {
            // A tick of the hover's glass, a little under it.
            let f = 2800.0 * detune(variant);
            Tone::new(f, 0.022, 0.003).add(o, 0.0);
            Noise { amp: 0.012, attack: 0.0002, tau: 0.001, filter: Filter::Band(5200.0, 5200.0, 0.9), seed: 75 }.add(o, 0.0);
        }
        Sound::Output => {
            // The system types: the glass key a fifth up, lighter.
            let f = 1140.0 * detune(variant);
            Noise { amp: 0.1, attack: 0.0003, tau: 0.0025, filter: Filter::LowPass(f * 3.0), seed: 73 }.add(o, 0.0);
            Tone::new(f, 0.055, 0.005).glide(f * 0.92, 0.004).add(o, 0.0);
        }
        Sound::Key => {
            // A soft key: a muted knock, lower for the wide keys (variant 1).
            let f = if variant % 2 == 1 { 520.0 } else { 760.0 * detune(variant / 2) };
            Noise { amp: 0.13, attack: 0.0003, tau: 0.003, filter: Filter::LowPass(f * 3.0), seed: 71 }.add(o, 0.0);
            Tone::new(f, 0.07, 0.006).glide(f * 0.9, 0.004).add(o, 0.0);
        }
    }
    out
}

/// A pitch factor within ±3 % picked by `variant` (modulo 16); neighbours
/// lie seven steps apart, so the icons next to each other differ.
pub(super) fn detune(variant: u32) -> f32 {
    let step = (variant % 16) * 7 % 16;
    1.0 + (step as f32 - 7.5) / 7.5 * 0.03
}

/// One click of a switch: a short tick at `f` with a breath of noise.
fn tick(o: &mut Vec<f32>, f: f32, at: f32) {
    Tone::new(f, 0.07, 0.009).glide(f * 0.96, 0.005).add(o, at);
    Noise { amp: 0.03, attack: 0.0002, tau: 0.001, filter: Filter::Band(f * 2.0, f * 2.0, 1.0), seed: 17 }.add(o, at);
}

/// A small glass chime: a note with faint harmonics.
fn chime(o: &mut Vec<f32>, f: f32, amp: f32, at: f32) {
    Tone::new(f, amp, 0.11).attack(0.002).add(o, at);
    Tone::new(f * 2.0, amp * 0.18, 0.05).attack(0.002).add(o, at);
    Tone::new(f * 3.01, amp * 0.06, 0.03).attack(0.002).add(o, at);
}

/// A soft bell: a longer note with a bell's inharmonic partials.
fn bell(o: &mut Vec<f32>, f: f32, amp: f32, at: f32) {
    Tone::new(f, amp, 0.35).attack(0.003).add(o, at);
    Tone::new(f * 2.0, amp * 0.2, 0.2).attack(0.003).add(o, at);
    Tone::new(f * 3.0, amp * 0.08, 0.12).attack(0.003).add(o, at);
    Tone::new(f * 4.2, amp * 0.05, 0.06).attack(0.003).add(o, at);
}
