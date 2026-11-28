// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The «Лёгкий» set: the click of the videos of another desktop that NovaOS's
//! look follows, made here to its measure (no recording of it is used). Heard as one light
//! knock, not as a note, though most of it is at 1.8 kHz: a narrow band around
//! that, a body under it, a thin hiss of air over it, a rise of a millisecond
//! and a decay of about 2 ms. Every click's noise is its own. What the videos
//! do not let be heard under their music (the long sounds) is «Мягкий»'s.

use super::soft;
use crate::synth::{Filter, Noise};
use crate::Sound;

/// The band nearly every click of the videos peaks in.
const RING: f32 = 1800.0;
/// A click's rise and usual decay, in seconds.
const ATTACK: f32 = 0.001;
const TAU: f32 = 0.0021;

/// How a click's energy is shared, as parts of its ring.
struct Colour {
    /// The band most of it is in, Hz.
    ring: f32,
    /// Its decay, in seconds.
    tau: f32,
    /// The body, around [`BODY`] Hz, and how much of it.
    body: f32,
    /// The air over the ring.
    air: f32,
}

const BODY: f32 = 480.0;
/// A key's click has less air than one of the mouse.
const KEY: Colour = Colour { ring: RING, tau: 0.0019, body: 0.42, air: 0.05 };
const CLICK: Colour = Colour { ring: RING, tau: TAU, body: 0.25, air: 0.08 };
/// A button let go: little more than its body.
const RELEASE: Colour = Colour { ring: RING, tau: TAU, body: 1.6, air: 0.05 };

/// `sound` in this set (see [`super::render`]).
pub(super) fn render(sound: Sound, variant: u32) -> Vec<f32> {
    let mut out = Vec::new();
    let o = &mut out;
    let v = variant;
    match sound {
        Sound::Hover => click(o, &CLICK, 0.05, v, 0.0),
        Sound::Press => {
            click(o, &CLICK, 0.11, v + 100, 0.0);
            // About 7 dB under the press, as the videos' keys let go.
            click(o, &RELEASE, 0.05, v + 200, 0.11);
        }
        Sound::SwitchOn => {
            click(o, &CLICK, 0.08, 300, 0.0);
            click(o, &CLICK, 0.06, 301, 0.04);
        }
        Sound::SwitchOff => {
            click(o, &CLICK, 0.06, 302, 0.0);
            click(o, &KEY, 0.08, 303, 0.04);
        }
        Sound::Key => {
            // Space, Enter and the like (odd) knock with more body.
            let colour = if v % 2 == 1 { Colour { body: 0.9, ..KEY } } else { KEY };
            click(o, &colour, 0.07, v + 400, 0.0);
            soft::level(o, if v % 2 == 1 { soft::KEY_WIDE_PEAK } else { soft::KEY_PEAK });
        }
        Sound::Output => {
            // The system types: lighter and a few tones up, told from the
            // user's own keys.
            click(o, &Colour { ring: RING * 1.3, tau: 0.0015, ..KEY }, 0.04, v + 600, 0.0);
            soft::level(o, soft::OUTPUT_PEAK);
        }
        Sound::Scroll => {
            click(o, &Colour { tau: 0.0014, ..CLICK }, 0.03, v + 700, 0.0);
            soft::level(o, soft::SCROLL_PEAK);
        }
        Sound::Shot => {
            click(o, &CLICK, 0.1, 506, 0.0);
            click(o, &RELEASE, 0.05, 507, 0.07);
        }
        Sound::Denied => {
            click(o, &RELEASE, 0.08, 509, 0.0);
            click(o, &RELEASE, 0.08, 510, 0.09);
        }
        Sound::Desk | Sound::Open | Sound::Close | Sound::Panel | Sound::Bar | Sound::Notice => return soft::render(sound, v),
    }
    out
}

/// One click peaking near `amp`, its noise its own for `seed`.
fn click(o: &mut Vec<f32>, colour: &Colour, amp: f32, seed: u32, at: f32) {
    let seed = seed.wrapping_mul(2_654_435_761).wrapping_add(29);
    // A narrow band keeps little of white noise's peak.
    let ring = amp * RING_GAIN;
    let band = |f: f32, q: f32| Filter::Band(f, f, q);
    Noise { amp: ring, attack: ATTACK, tau: colour.tau, filter: band(colour.ring, 10.0), seed }.add(o, at);
    Noise { amp: ring * colour.body, attack: ATTACK, tau: colour.tau * 1.2, filter: band(BODY, 2.5), seed: seed ^ 0x5bd1 }.add(o, at);
    Noise { amp: ring * colour.air, attack: ATTACK, tau: colour.tau, filter: Filter::HighPass(7000.0), seed: seed ^ 0x2f6e }.add(o, at);
}

/// How much louder the noise goes in than a click comes out (measured).
const RING_GAIN: f32 = 8.5;

#[cfg(test)]
mod tests {
    use crate::theme::{render, Theme};
    use crate::Sound;

    #[test]
    fn a_click_is_over_in_milliseconds_and_each_has_its_own_noise() {
        let a = render(Theme::Light, Sound::Key, 0);
        let b = render(Theme::Light, Sound::Key, 2);
        assert_ne!(a, b, "two keys, two clicks");
        let peak = a.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let last = a.iter().rposition(|x| x.abs() > peak / 100.0).unwrap();
        assert!(last < crate::synth::at(0.012), "-40 dB within 12 ms: {last} samples");
    }

    #[test]
    fn the_long_sounds_are_the_soft_sets() {
        assert_eq!(render(Theme::Light, Sound::Notice, 0), render(Theme::Soft, Sound::Notice, 0));
    }
}
