// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sound that travels over the protocol itself instead of the machine's
//! microphone and speakers: a session may hear audio its client sends
//! ([`Source::Client`]: `audio` frames, `discontinuity`), and a speech may
//! be given to its client as it is made ([`Sink::Client`]: `chunk`s of
//! samples and `spans` of its text) instead of being played here. The
//! iPhone's «Пульт» talks this way through `nova-agentd`: the same engines,
//! the same voice of NovaOS, sound on the phone.
//!
//! The formats are fixed, so neither side guesses:
//!
//! - **In**: s16le mono at [`IN_RATE`] (what every recognizer takes), frames
//!   of [`FRAME_SAMPLES`] (20 ms) at most, numbered by `seq` that only grows.
//!   A frame missing from the numbering, or a `discontinuity`, ends the
//!   phrase being heard: the service never splices sound across a gap. The
//!   service keeps at most [`IN_WINDOW`] frames it has not taken yet; one
//!   more ends the session with an error — a client sends in real time.
//! - **Out**: s16le mono at [`OUT_RATE`], chunks of [`OUT_CHUNK_SAMPLES`]
//!   (100 ms; the last one shorter), numbered from 0 without gaps, each
//!   with its offset in samples from the speech's start. [`Span`]s say by
//!   which sample how many characters of the speech's text have sounded.

use base64::Engine as _;
use serde::{Deserialize, Serialize};

/// Samples a second of the audio a session hears from its client.
pub const IN_RATE: u32 = 16_000;
/// The longest frame a client sends: 20 ms of [`IN_RATE`].
pub const FRAME_SAMPLES: usize = 320;
/// Its bytes (s16le).
pub const FRAME_BYTES: usize = FRAME_SAMPLES * 2;
/// Frames the service holds that its session has not taken yet: a second
/// of sound. The session takes each frame as it comes (an engine still
/// connecting keeps them in its own bounded buffer), so only a session
/// stuck on its engine fills this; the next frame then ends the session
/// with an error instead of a queue that grows.
pub const IN_WINDOW: usize = 50;
/// Samples a second of speech given to the client.
pub const OUT_RATE: u32 = 24_000;
/// Samples of a whole chunk of speech: 100 ms of [`OUT_RATE`].
pub const OUT_CHUNK_SAMPLES: usize = 2_400;

/// Where a session's sound comes from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// This machine's microphone, with all that a conversation does to it
    /// (the echo canceller, the double-talk detector, dozing).
    #[default]
    Microphone,
    /// `audio` requests of the client; no microphone is opened, and
    /// `echo` and `wake` do not apply (the far end cancels its own echo).
    Client,
}

/// Where a speech's sound goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sink {
    /// Played here, in the queue by priority, the others lowered.
    #[default]
    Speakers,
    /// To the client as `chunk` events: nothing plays here, nothing is
    /// lowered, the speakers' queue does not wait for it.
    Client,
}

/// The default [`Source`] or [`Sink`] (the machine's own) is not written:
/// an older service reads the line as it always did.
pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Raw s16le samples; base64 on the wire.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Samples(pub Vec<u8>);

impl Samples {
    /// How many whole samples.
    pub fn len(&self) -> usize {
        self.0.len() / 2
    }

    pub fn is_empty(&self) -> bool {
        self.0.len() < 2
    }
}

/// Sound is never written out: its length only.
impl std::fmt::Debug for Samples {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Samples({} bytes)", self.0.len())
    }
}

impl Serialize for Samples {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Samples {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str>>::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(text.as_bytes()).map(Samples).map_err(serde::de::Error::custom)
    }
}

/// A piece of speech given to the client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    /// 0, 1, 2… without gaps within a speech.
    pub chunk: u32,
    /// Its first sample, counted from the speech's start.
    pub offset: u64,
    pub pcm: Samples,
}

/// The first `chars` characters of a speech's text (all it was given,
/// `append`ed too, from its start) have sounded by sample `sample` of its
/// sound. Spans of a speech only grow in both. A voice that says where each
/// character sounds gives one at each word's end (`exact`); another, one at
/// the end of each piece of text it read whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub chars: u32,
    pub sample: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_go_as_base64_and_are_never_printed() {
        let s = Samples(vec![1, 0, 255, 127]);
        assert_eq!(serde_json::to_string(&s).unwrap(), "\"AQD/fw==\"");
        assert_eq!(serde_json::from_str::<Samples>("\"AQD/fw==\"").unwrap(), s);
        assert_eq!(format!("{s:?}"), "Samples(4 bytes)");
        assert_eq!(s.len(), 2);
        assert!(serde_json::from_str::<Samples>("\"not base64!\"").is_err());
    }

    #[test]
    fn the_formats_agree() {
        assert_eq!(FRAME_SAMPLES as u32 * 1000 / IN_RATE, 20);
        assert_eq!(OUT_CHUNK_SAMPLES as u32 * 1000 / OUT_RATE, 100);
        assert!(is_default(&Source::Microphone) && is_default(&Sink::Speakers) && !is_default(&Sink::Client));
    }
}
