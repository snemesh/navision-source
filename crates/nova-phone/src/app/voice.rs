// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Voice of the phone (plan R8, docs/phone/b2-voice-port.md): one connection is one lease of the session's talk.
//! The lease is claimed by the signed intent `Intent::Talk` (a fresh challenge and proof, as every intent); after
//! the owner admits it, both sides exchange the unsigned frames below inside the same pinned TLS channel the proof
//! is bound to (its exporter): real-time audio is not signed frame by frame, and nothing here needs a signature the
//! channel does not already give. The connection's end is the lease's end; a lease is never resumed.
//!
//! Each frame body is `VOICE_MAGIC ‖ profile ‖ tag ‖ fields`, inside the transport's 4-byte length frame.
use super::{Id, Result, MAX_TEXT, PROFILE};
use super::voice_direct::{named, phrase, piece, DirectRefusal, Hints, Key, KeyRefusal, Outcome, PieceKind, Purpose, Region, Turn};
use crate::wire::{token_get, token_put, Wire, R, W};

pub const VOICE_MAGIC: &[u8] = b"NAVISION-CONNECT-VOICE-1\0";
/// Ingress: 16 kHz mono s16le, 20 ms frames (what recognition consumes).
pub const INGRESS_RATE: u32 = 16_000;
pub const INGRESS_FRAME_SAMPLES: u32 = 320;
/// Egress: 24 kHz mono s16le (the owner's synthesis rate).
pub const EGRESS_RATE: u32 = 24_000;
/// At most 10 ingress frames (200 ms) in one `Audio`.
pub const MAX_AUDIO: usize = 10 * 2 * INGRESS_FRAME_SAMPLES as usize;
/// At most half a second of egress in one `Speech` chunk.
pub const MAX_SPEECH: usize = EGRESS_RATE as usize;
/// The largest voice frame body.
pub const MAX_VOICE_FRAME: usize = VOICE_MAGIC.len() + 64 + MAX_TEXT + MAX_SPEECH;

/// How audio is carried. 1: raw s16le; another tag (Opus) is a later, additive decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec { Pcm16 }

/// Why the owner ended the lease. `Revoked` and `Cutoff` are not promised: a cut may close the channel first.
/// `Full`: a direct lease took as many phrases as one lease keeps ids of (`voice_direct`); a new lease goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LostReason { Released, Replaced, Revoked, Cutoff, Full }

/// Phone → owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Up {
    /// Microphone audio from `seq` on, consecutive 20 ms frames.
    Audio { seq: u32, codec: Codec, payload: Vec<u8> },
    /// Frames before `seq` were lost on the phone: the owner ends the current utterance there.
    Discontinuity { seq: u32 },
    /// The phone's player confirmed whole chunks of `utterance` up to and including `through`.
    Played { utterance: u32, through: u32 },
    /// The person interrupted `utterance`; `confirmed` chunks were heard; `rest`: drop what follows it too.
    Cut { utterance: u32, confirmed: u32, rest: bool },
    Release,
    /// Direct mode ([`super::voice_direct`]): the first frame after `Lease`; this lease carries words, never audio.
    Direct,
    /// One final phrase of the phone's recognition (up to its `<end>`), named by the phone.
    Phrase { turn: Turn, text: String },
    /// A temporary key for `purpose`; `request` goes up within the lease and comes back with the key or refusal.
    Key { request: u32, purpose: Purpose },
    /// The person interrupted `turn`: before its reply nothing of the turn is spoken; after it, `started` says whether
    /// its playback had begun (what was heard of it is not promised: the owner counts it all unheard).
    CutTurn { turn: Turn, started: bool },
    /// Direct mode with streamed replies: as [`Up::Direct`], and each turn's spoken text comes as it exists
    /// ([`Down::Taken`], [`Down::Piece`], then the terminal [`Down::Reply`] with `Outcome::Streamed`). An owner of before
    /// it fails to decode it and ends the connection: the phone may then open a lease with `Direct`.
    DirectStream,
    /// Direct mode: read aloud the agent's words of journal entry `entry` of the lease's session (the speaker button
    /// under a reply, 23.11), named `turn` as a phrase is. Its one terminal is a [`Down::Reply`] as a phrase's whole
    /// reply (`Outcome::Speak`, keyed as such), in a streamed lease too. The phone names an entry, never words: the
    /// owner reads them from its own journal. An owner of before fails to decode it and ends the connection.
    Read { turn: Turn, entry: u64 },
}

/// Owner → phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Down {
    /// The lease: its id, the ingress window (unacknowledged `Audio` frames allowed), the formats.
    Lease { lease: Id, window: u16, ingress_rate: u32, egress_rate: u32, codec: Codec },
    /// Ingress up to and including `through` is taken: the window moves.
    Ack { through: u32 },
    /// What recognition heard; `done`: the utterance is final and went to the session.
    Heard { text: String, done: bool },
    /// A quick phrase of the session while its agent thinks (the existing `Message::Quick`).
    Quick { text: String },
    /// The text the next chunks of `utterance` speak, before them.
    Says { utterance: u32, text: String },
    /// Synthesized audio of `utterance`, chunk `chunk` (contiguous from 0), starting at `sample` of it.
    Speech { utterance: u32, chunk: u32, sample: u64, codec: Codec, payload: Vec<u8> },
    /// `utterance` has no more chunks.
    Spoken { utterance: u32 },
    LeaseLost { reason: LostReason },
    /// The lease is direct: the region of the owner's Soniox project and the recognition hints.
    Direct { region: Region, hints: Hints },
    /// Not direct; the lease ends with it (it never falls back to audio).
    DirectRefused { reason: DirectRefusal },
    /// The one terminal result of `turn`.
    Reply { turn: Turn, outcome: Outcome },
    /// The temporary key of `request`; `expires_at`: Unix seconds by the owner's clock.
    Key { request: u32, key: Key, expires_at: u64 },
    KeyRefused { request: u32, reason: KeyRefusal },
    /// A streamed lease only: the Hub took `turn`'s phrase (its journal has it); its spoken text will come as
    /// `utterance`, spoken with this voice (as `Outcome::Speak` names it). A TTS key for `(turn, utterance)` may be asked
    /// from now on, before any of the text exists, and again until the turn's terminal `Reply` if its stream ended.
    Taken { turn: Turn, utterance: u32, model: String, voice: String, language: String },
    /// A streamed lease only: piece `index` of `turn`'s spoken text (numbered in a row from 0 within the turn, in the
    /// order it is spoken), sent as soon as it exists; the turn's terminal `Reply` says how many there were.
    Piece { turn: Turn, index: u32, kind: PieceKind, text: String },
}

fn require(ok: bool, why: &'static str) -> Result<()> { if ok { Ok(()) } else { Err(why) } }

impl Wire for Codec {
    fn put(&self, w: &mut W) -> Result<()> { match self { Self::Pcm16 => 1u8.put(w) } }
    fn get(r: &mut R<'_>) -> Result<Self> { match u8::get(r)? { 1 => Ok(Self::Pcm16), _ => Err("voice codec") } }
}

impl Wire for LostReason {
    fn put(&self, w: &mut W) -> Result<()> {
        match self { Self::Released => 1u8, Self::Replaced => 2, Self::Revoked => 3, Self::Cutoff => 4, Self::Full => 5 }.put(w)
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? {
            1 => Self::Released, 2 => Self::Replaced, 3 => Self::Revoked, 4 => Self::Cutoff, 5 => Self::Full,
            _ => return Err("lost reason"),
        })
    }
}

/// Whole s16 samples, within `limit` bytes, not empty.
fn pcm(payload: &[u8], limit: usize) -> Result<()> { require(!payload.is_empty() && payload.len() <= limit && payload.len().is_multiple_of(2), "voice audio") }

impl Wire for Up {
    fn put(&self, w: &mut W) -> Result<()> {
        match self {
            Self::Audio { seq, codec, payload } => { pcm(payload, MAX_AUDIO)?; 1u8.put(w)?; seq.put(w)?; codec.put(w)?; token_put(payload, w, MAX_AUDIO) }
            Self::Discontinuity { seq } => { 2u8.put(w)?; seq.put(w) }
            Self::Played { utterance, through } => { 3u8.put(w)?; utterance.put(w)?; through.put(w) }
            Self::Cut { utterance, confirmed, rest } => { 4u8.put(w)?; utterance.put(w)?; confirmed.put(w)?; rest.put(w) }
            Self::Release => 5u8.put(w),
            Self::Direct => 6u8.put(w),
            Self::Phrase { turn, text } => { phrase(text)?; 7u8.put(w)?; turn.put(w)?; text.put(w) }
            Self::Key { request, purpose } => { 8u8.put(w)?; request.put(w)?; purpose.put(w) }
            Self::CutTurn { turn, started } => { 9u8.put(w)?; turn.put(w)?; started.put(w) }
            Self::DirectStream => 10u8.put(w),
            Self::Read { turn, entry } => { require(*entry > 0, "voice read entry")?; 11u8.put(w)?; turn.put(w)?; entry.put(w) }
        }
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? {
            1 => {
                let (seq, codec, payload) = (u32::get(r)?, Codec::get(r)?, token_get(r, MAX_AUDIO)?);
                pcm(&payload, MAX_AUDIO)?;
                Self::Audio { seq, codec, payload }
            }
            2 => Self::Discontinuity { seq: u32::get(r)? },
            3 => Self::Played { utterance: u32::get(r)?, through: u32::get(r)? },
            4 => Self::Cut { utterance: u32::get(r)?, confirmed: u32::get(r)?, rest: bool::get(r)? },
            5 => Self::Release,
            6 => Self::Direct,
            7 => { let (turn, text) = (Wire::get(r)?, String::get(r)?); phrase(&text)?; Self::Phrase { turn, text } }
            8 => Self::Key { request: u32::get(r)?, purpose: Wire::get(r)? },
            9 => Self::CutTurn { turn: Wire::get(r)?, started: bool::get(r)? },
            10 => Self::DirectStream,
            11 => { let (turn, entry) = (Wire::get(r)?, u64::get(r)?); require(entry > 0, "voice read entry")?; Self::Read { turn, entry } }
            _ => return Err("voice frame"),
        })
    }
}

impl Wire for Down {
    fn put(&self, w: &mut W) -> Result<()> {
        match self {
            Self::Lease { lease, window, ingress_rate, egress_rate, codec } => {
                require(*window > 0, "voice window")?;
                1u8.put(w)?; lease.put(w)?; window.put(w)?; ingress_rate.put(w)?; egress_rate.put(w)?; codec.put(w)
            }
            Self::Ack { through } => { 2u8.put(w)?; through.put(w) }
            Self::Heard { text, done } => { 3u8.put(w)?; text.put(w)?; done.put(w) }
            Self::Quick { text } => { 4u8.put(w)?; text.put(w) }
            Self::Says { utterance, text } => { 5u8.put(w)?; utterance.put(w)?; text.put(w) }
            Self::Speech { utterance, chunk, sample, codec, payload } => {
                pcm(payload, MAX_SPEECH)?;
                6u8.put(w)?; utterance.put(w)?; chunk.put(w)?; sample.put(w)?; codec.put(w)?; token_put(payload, w, MAX_SPEECH)
            }
            Self::Spoken { utterance } => { 7u8.put(w)?; utterance.put(w) }
            Self::LeaseLost { reason } => { 8u8.put(w)?; reason.put(w) }
            Self::Direct { region, hints } => { 9u8.put(w)?; region.put(w)?; hints.put(w) }
            Self::DirectRefused { reason } => { 10u8.put(w)?; reason.put(w) }
            Self::Reply { turn, outcome } => { 11u8.put(w)?; turn.put(w)?; outcome.put(w) }
            Self::Key { request, key, expires_at } => { 12u8.put(w)?; request.put(w)?; key.put(w)?; expires_at.put(w) }
            Self::KeyRefused { request, reason } => { 13u8.put(w)?; request.put(w)?; reason.put(w) }
            Self::Taken { turn, utterance, model, voice, language } => {
                named(model, voice, language)?;
                14u8.put(w)?; turn.put(w)?; utterance.put(w)?; model.put(w)?; voice.put(w)?; language.put(w)
            }
            Self::Piece { turn, index, kind, text } => { piece(text)?; 15u8.put(w)?; turn.put(w)?; index.put(w)?; kind.put(w)?; text.put(w) }
        }
    }
    fn get(r: &mut R<'_>) -> Result<Self> {
        Ok(match u8::get(r)? {
            1 => {
                let (lease, window) = (Wire::get(r)?, u16::get(r)?);
                let v = Self::Lease { lease, window, ingress_rate: u32::get(r)?, egress_rate: u32::get(r)?, codec: Codec::get(r)? };
                if let Self::Lease { window: 0, .. } = v { return Err("voice window"); }
                v
            }
            2 => Self::Ack { through: u32::get(r)? },
            3 => Self::Heard { text: String::get(r)?, done: bool::get(r)? },
            4 => Self::Quick { text: String::get(r)? },
            5 => Self::Says { utterance: u32::get(r)?, text: String::get(r)? },
            6 => {
                let (utterance, chunk, sample, codec, payload) = (u32::get(r)?, u32::get(r)?, u64::get(r)?, Codec::get(r)?, token_get(r, MAX_SPEECH)?);
                pcm(&payload, MAX_SPEECH)?;
                Self::Speech { utterance, chunk, sample, codec, payload }
            }
            7 => Self::Spoken { utterance: u32::get(r)? },
            8 => Self::LeaseLost { reason: LostReason::get(r)? },
            9 => Self::Direct { region: Wire::get(r)?, hints: Wire::get(r)? },
            10 => Self::DirectRefused { reason: Wire::get(r)? },
            11 => Self::Reply { turn: Wire::get(r)?, outcome: Wire::get(r)? },
            12 => Self::Key { request: u32::get(r)?, key: Wire::get(r)?, expires_at: u64::get(r)? },
            13 => Self::KeyRefused { request: u32::get(r)?, reason: Wire::get(r)? },
            14 => {
                let (turn, utterance, model, voice, language) = (Wire::get(r)?, u32::get(r)?, String::get(r)?, String::get(r)?, String::get(r)?);
                named(&model, &voice, &language)?;
                Self::Taken { turn, utterance, model, voice, language }
            }
            15 => {
                let (turn, index, kind, text) = (Wire::get(r)?, u32::get(r)?, Wire::get(r)?, String::get(r)?);
                piece(&text)?;
                Self::Piece { turn, index, kind, text }
            }
            _ => return Err("voice frame"),
        })
    }
}

fn encode_frame<T: Wire>(value: &T) -> Result<Vec<u8>> {
    let mut w = W(VOICE_MAGIC.to_vec());
    PROFILE.put(&mut w)?;
    value.put(&mut w)?;
    require(w.0.len() <= MAX_VOICE_FRAME, "voice frame budget")?;
    Ok(w.0)
}

fn decode_frame<T: Wire>(bytes: &[u8]) -> Result<T> {
    require(bytes.len() <= MAX_VOICE_FRAME, "voice frame budget")?;
    let mut r = R { bytes, at: 0 };
    require(r.raw(VOICE_MAGIC.len())? == VOICE_MAGIC && u16::get(&mut r)? == PROFILE, "voice magic/profile")?;
    let value = T::get(&mut r)?;
    require(r.at == bytes.len(), "trailing bytes")?;
    Ok(value)
}

impl Up {
    pub fn encode(&self) -> Result<Vec<u8>> { encode_frame(self) }
    pub fn decode(bytes: &[u8]) -> Result<Self> { decode_frame(bytes) }
}

impl Down {
    pub fn encode(&self) -> Result<Vec<u8>> { encode_frame(self) }
    pub fn decode(bytes: &[u8]) -> Result<Self> { decode_frame(bytes) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_round_trips_and_strays_are_refused() {
        let ups = [Up::Audio { seq: 7, codec: Codec::Pcm16, payload: vec![1; 640] }, Up::Discontinuity { seq: 9 }, Up::Played { utterance: 1, through: 3 },
            Up::Cut { utterance: 1, confirmed: 2, rest: true }, Up::Release, Up::DirectStream];
        for u in ups { assert_eq!(Up::decode(&u.encode().unwrap()).unwrap(), u); }
        let downs = [Down::Lease { lease: [3; 32], window: 25, ingress_rate: INGRESS_RATE, egress_rate: EGRESS_RATE, codec: Codec::Pcm16 },
            Down::Ack { through: 4 }, Down::Heard { text: "привет".into(), done: true }, Down::Quick { text: "секунду".into() },
            Down::Says { utterance: 1, text: "Готово.".into() }, Down::Speech { utterance: 1, chunk: 0, sample: 0, codec: Codec::Pcm16, payload: vec![0; 4800] },
            Down::Spoken { utterance: 1 }, Down::LeaseLost { reason: LostReason::Replaced },
            Down::Taken { turn: [1; 32], utterance: 0, model: String::new(), voice: "Andrei".into(), language: String::new() },
            Down::Piece { turn: [1; 32], index: 0, kind: PieceKind::Quick, text: "Секунду.".into() }];
        for d in downs { assert_eq!(Down::decode(&d.encode().unwrap()).unwrap(), d); }
        assert!(Up::Audio { seq: 0, codec: Codec::Pcm16, payload: vec![0; 3] }.encode().is_err(), "half a sample");
        assert!(Up::Audio { seq: 0, codec: Codec::Pcm16, payload: vec![0; MAX_AUDIO + 2] }.encode().is_err());
        assert!(Up::Audio { seq: 0, codec: Codec::Pcm16, payload: vec![] }.encode().is_err());
        let release = Up::Release.encode().unwrap();
        let mut wrong = release.clone();
        wrong[0] ^= 1;
        assert!(Up::decode(&wrong).is_err(), "magic");
        assert!(Up::decode(&[release.clone(), vec![0]].concat()).is_err(), "trailing");
        assert!(Down::decode(&release).is_err() || Down::decode(&release).ok() != Some(Down::LeaseLost { reason: LostReason::Released }));
        assert!(Down::Lease { lease: [0; 32], window: 0, ingress_rate: 1, egress_rate: 1, codec: Codec::Pcm16 }.encode().is_err());
        assert!(Down::Piece { turn: [1; 32], index: 0, kind: PieceKind::Words, text: " ".into() }.encode().is_err(), "an empty piece");
        let long = "я".repeat(super::super::voice_direct::MAX_REPLY);
        assert!(Down::Piece { turn: [1; 32], index: 0, kind: PieceKind::Words, text: long }.encode().is_err(), "past the reply's bound");
        assert!(Down::Taken { turn: [1; 32], utterance: 0, model: String::new(), voice: String::new(), language: String::new() }.encode().is_err(), "voiceless");
    }
}
