// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the user's voice begins and ends on a conversation's microphone,
//! from its own audio and before any engine hears it: a voice activity
//! detector ([`Vad`]) scores each 16 ms frame, and [`Activity`] turns the
//! scores into a voice that began or ended. A voice in silence holds the
//! conversation's next answer; over the speakers it may be what the echo
//! canceller left of them, and [`crate::doubletalk`] tells the user's from
//! it on the same frames. The detector is [`Earshot`]: a small network in
//! pure Rust, 16 kHz frames of 256 samples, thousands of times faster than
//! real time.

use crate::stt::RATE;

/// Samples in a frame the detector scores: 16 ms at [`RATE`].
pub const FRAME: usize = 256;
const _: () = assert!(RATE == 16_000, "the detector hears 16 kHz");

/// A frame's score at or above this is voice.
const VOICED: f32 = 0.5;
/// Voice begins when this many of the last [`WINDOW`] frames are voiced:
/// about 200 ms of speech, so a click, a breath or a cough is not a voice.
const BEGIN: usize = 12;
/// The frames looked back at: 256 ms.
const WINDOW: usize = 16;
/// Voice ends after this many unvoiced frames in a row: 400 ms, the gap
/// between words is shorter.
const END: usize = 25;

/// Scores a frame of [`FRAME`] samples: 0 no voice, 1 voice.
pub trait Vad: Send {
    fn score(&mut self, frame: &[i16]) -> f32;
}

/// [`Vad`] by `earshot`.
pub struct Earshot(Box<earshot::Detector>);

impl Default for Earshot {
    fn default() -> Self {
        Earshot(earshot::Detector::default_boxed())
    }
}

impl Vad for Earshot {
    fn score(&mut self, frame: &[i16]) -> f32 {
        self.0.predict_i16(frame)
    }
}

/// The voice on the microphone, from its s16le audio.
pub struct Activity<V = Earshot> {
    vad: V,
    /// Samples short of a whole frame, from the last audio.
    rest: Vec<i16>,
    /// The last [`WINDOW`] frames, voiced or not (a ring by `at`).
    recent: [bool; WINDOW],
    at: usize,
    /// Unvoiced frames in a row since the last voiced one.
    quiet: usize,
    voice: bool,
}

impl Default for Activity<Earshot> {
    fn default() -> Self {
        Activity::new(Earshot::default())
    }
}

impl<V: Vad> Activity<V> {
    pub fn new(vad: V) -> Self {
        Activity { vad, rest: Vec::with_capacity(FRAME), recent: [false; WINDOW], at: 0, quiet: 0, voice: false }
    }

    /// Takes whole s16le samples; `Some(voice)` when the voice began or ended in them.
    pub fn feed(&mut self, pcm: &[u8]) -> Option<bool> {
        self.feed_each(pcm, |_, _| {})
    }

    /// [`Self::feed`], telling `each` every whole frame and whether it was
    /// voiced (the double-talk detector judges the same frames).
    pub fn feed_each(&mut self, pcm: &[u8], mut each: impl FnMut(&[i16], bool)) -> Option<bool> {
        let was = self.voice;
        for sample in pcm.as_chunks::<2>().0 {
            self.rest.push(i16::from_le_bytes(*sample));
            if self.rest.len() == FRAME {
                let voiced = self.vad.score(&self.rest) >= VOICED;
                each(&self.rest, voiced);
                self.rest.clear();
                self.frame(voiced);
            }
        }
        (self.voice != was).then_some(self.voice)
    }

    fn frame(&mut self, voiced: bool) {
        self.recent[self.at] = voiced;
        self.at = (self.at + 1) % WINDOW;
        self.quiet = if voiced { 0 } else { self.quiet + 1 };
        if !self.voice && self.recent.iter().filter(|v| **v).count() >= BEGIN {
            self.voice = true;
        } else if self.voice && self.quiet >= END {
            self.voice = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Voice where the frame's first sample is loud.
    struct Loud;
    impl Vad for Loud {
        fn score(&mut self, frame: &[i16]) -> f32 {
            if frame[0].unsigned_abs() > 1000 { 1.0 } else { 0.0 }
        }
    }

    fn frames(sample: i16, n: usize) -> Vec<u8> {
        sample.to_le_bytes().repeat(FRAME * n)
    }

    #[test]
    fn about_200_ms_of_voice_begins_it_and_400_ms_of_quiet_ends_it() {
        let mut a = Activity::new(Loud);
        assert_eq!(a.feed(&frames(0, 50)), None, "silence");
        assert_eq!(a.feed(&frames(5000, BEGIN - 1)), None, "too short yet");
        assert_eq!(a.feed(&frames(5000, 1)), Some(true));
        assert_eq!(a.feed(&frames(0, END - 1)), None, "a gap between words");
        assert_eq!(a.feed(&frames(5000, 2)), None);
        assert_eq!(a.feed(&frames(0, END)), Some(false));
    }

    #[test]
    fn a_click_or_a_cough_is_no_voice() {
        let mut a = Activity::new(Loud);
        for _ in 0..20 {
            assert_eq!(a.feed(&[frames(5000, 3), frames(0, 5)].concat()), None);
        }
    }

    #[test]
    fn frames_are_whole_however_the_audio_comes() {
        let mut a = Activity::new(Loud);
        let voice = frames(5000, BEGIN);
        let mut began = Vec::new();
        for piece in voice.chunks(2 * 100) {
            began.extend(a.feed(piece));
        }
        assert_eq!(began, [true]);
    }

    #[test]
    fn earshot_hears_no_voice_in_silence() {
        let mut a = Activity::default();
        assert_eq!(a.feed(&frames(0, 100)), None);
    }

    /// A 48 kHz mono s16 WAV of alsa-utils as 16 kHz s16le (every third
    /// sample of three averaged), with a second of silence after it.
    fn alsa(name: &str) -> Option<Vec<u8>> {
        let wav = std::fs::read(format!("/usr/share/sounds/alsa/{name}.wav")).ok()?;
        let data = wav.windows(4).position(|w| w == b"data")? + 8;
        let samples: Vec<i16> = wav[data..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s)).collect();
        let mut pcm: Vec<u8> = samples.as_chunks::<3>().0.iter().flat_map(|t| ((t.iter().map(|s| i32::from(*s)).sum::<i32>() / 3) as i16).to_le_bytes()).collect();
        pcm.extend(frames(0, 62));
        Some(pcm)
    }

    #[test]
    fn earshot_hears_a_voice_and_not_noise() {
        // Skipped where alsa-utils is not installed.
        let (Some(voice), Some(noise)) = (alsa("Front_Center"), alsa("Noise")) else { return };
        let mut a = Activity::default();
        let heard: Vec<bool> = voice.chunks(3200).flat_map(|c| a.feed(c)).collect();
        assert_eq!(heard, [true, false], "«Front center» begins and ends a voice");
        let mut a = Activity::default();
        assert!(noise.chunks(3200).all(|c| a.feed(c).is_none()), "white noise is no voice");
    }
}
