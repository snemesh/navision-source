// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How much of a piece's text is due to the recognizer now: what its sound
//! has reached, a little ahead ([`LEAD`]). Soniox places agent text where
//! in the audio it arrives, so it must follow the sound, not the speed the
//! text was written or the audio made: the place is how long the piece has
//! played, never more than the audio given to the player, at the voice's
//! pace in characters a second ([`Pace::rate`], learnt from the pieces heard).

use std::time::Duration;

/// How far ahead of the sound the text goes: Soniox asks for 0.5–1 s.
pub const LEAD: Duration = Duration::from_millis(700);
/// Characters a second the voice is taken to say before a piece was heard
/// to its end: about what the voices of NovaOS say in Russian.
const FIRST_RATE: f32 = 14.0;
/// The pace a heard piece may teach: anything outside is a piece too short
/// to tell (a word) or audio that is not speech.
const RATES: std::ops::RangeInclusive<f32> = 6.0..=30.0;
/// The most characters in one message: Soniox rejects a longer one (and
/// ends the stream) at a limit it does not name.
pub const MESSAGE: usize = 200;

/// The voice's pace, learnt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    pub rate: f32,
}

impl Default for Pace {
    fn default() -> Self {
        Pace { rate: FIRST_RATE }
    }
}

impl Pace {
    /// A piece of `chars` characters was heard to its end in `heard`.
    pub fn learn(&mut self, chars: usize, heard: Duration) {
        let rate = chars as f32 / heard.as_secs_f32().max(0.001);
        if RATES.contains(&rate) && chars >= 20 {
            self.rate = 0.7 * self.rate + 0.3 * rate;
        }
    }

    /// Characters of a piece heard by `place` in its sound, [`LEAD`] ahead.
    pub fn chars_by(&self, place: Duration) -> usize {
        ((place + LEAD).as_secs_f32() * self.rate) as usize
    }
}

/// Where the sound of a piece is: how long it has played (`since` its
/// first sound), never more than the audio given to the player.
pub fn place(since: Duration, audio: Duration) -> Duration {
    since.min(audio)
}

/// The text after the first `sent` characters of `script` and up to `upto`,
/// in messages of at most [`MESSAGE`] characters; `sent` moves past it.
pub fn take(script: &str, sent: &mut usize, upto: usize) -> Vec<String> {
    let chars: Vec<char> = script.chars().collect();
    let upto = upto.min(chars.len());
    if upto <= *sent {
        return Vec::new();
    }
    let out = chars[*sent..upto].chunks(MESSAGE).map(|c| c.iter().collect()).collect();
    *sent = upto;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_follows_the_sound_a_little_ahead() {
        let pace = Pace::default();
        assert_eq!(pace.chars_by(Duration::ZERO), 9, "0.7 s ahead at the first sound");
        assert_eq!(pace.chars_by(Duration::from_secs(1)), 23);
        // The audio made so far caps the place: the voice may lag behind.
        assert_eq!(place(Duration::from_secs(3), Duration::from_secs(1)), Duration::from_secs(1));
        assert_eq!(place(Duration::from_secs(1), Duration::from_secs(9)), Duration::from_secs(1));
    }

    #[test]
    fn text_goes_once_in_order_and_in_short_messages() {
        let script = "Привет, это проверка. ".repeat(20);
        let mut sent = 0;
        assert_eq!(take(&script, &mut sent, 7), ["Привет,"]);
        assert!(take(&script, &mut sent, 7).is_empty(), "nothing twice");
        assert!(take(&script, &mut sent, 3).is_empty(), "never back");
        let rest = take(&script, &mut sent, usize::MAX);
        assert!(rest.iter().all(|m| m.chars().count() <= MESSAGE) && rest.len() == 3);
        assert_eq!(format!("Привет,{}", rest.concat()), script);
    }

    #[test]
    fn the_pace_is_learnt_from_whole_pieces_only() {
        let mut pace = Pace::default();
        pace.learn(5, Duration::from_millis(100));
        assert_eq!(pace, Pace::default(), "a word tells nothing");
        pace.learn(400, Duration::from_secs(1));
        assert_eq!(pace, Pace::default(), "40 a second is no speech");
        pace.learn(200, Duration::from_secs(10));
        assert!((pace.rate - (0.7 * 14.0 + 0.3 * 20.0)).abs() < 1e-4);
    }
}
