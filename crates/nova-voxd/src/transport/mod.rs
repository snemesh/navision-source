// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the voice's sound comes from and goes to: a [`Transport`] gives
//! the microphone, the player of speech and the echo canceller. The rest
//! of the service — Soniox, the speech queue, the conversation's phrases —
//! sees only raw 16-bit audio and does not know where it travels.
//!
//! [`local::Local`] is this machine's PipeWire: `pw-record`, `pw-play` and
//! PipeWire's echo-cancel module (what NovaOS always did).
//!
//! A remote transport (LiveKit, later: the user talks from a phone or the
//! MacBook) plugs in here as another adapter, and nothing else changes:
//! its microphone is a bridge program that joins the room and writes the
//! participant's audio as raw s16le 16 kHz mono to stdout, its player a
//! bridge that reads raw audio from stdin and publishes it as a track (the
//! [`Player`] trait already takes a program), and its canceller reports
//! the echo as cancelled by the far end (WebRTC clients cancel their own)
//! instead of starting PipeWire's. The bridges are processes of their own,
//! like `pw-record`, so a stuck network cannot stall the service.

pub mod local;

use crate::{duck::OnAir, echo::Canceller, echo::SpeechTarget, speech::play::Player};
use std::sync::Arc;

pub trait Transport: Send + Sync {
    /// A program that records the microphone — or `source`, the echo
    /// canceller's cleaned microphone — and writes raw s16le 16 kHz mono to
    /// its stdout. SIGTERM ends it after it has written what it holds.
    fn microphone(&self, source: Option<&str>) -> tokio::process::Command;
    /// A program that records a voice sample for cloning from the default
    /// microphone: raw s16le mono at [`crate::sample::RATE`] on its stdout.
    fn sample(&self) -> tokio::process::Command;
    /// A program that plays the sound file `path` (a sample to listen to)
    /// and exits when it has been heard.
    fn play_file(&self, path: &str) -> tokio::process::Command;
    /// What plays speech: into the default output, or into the canceller's
    /// sink while `target` names one.
    fn player(&self, target: SpeechTarget) -> Arc<dyn Player>;
    /// What takes the speakers out of the microphone in a conversation.
    fn canceller(&self) -> Arc<dyn Canceller>;
    /// What lowers the other programs' sound while speech is heard (a
    /// remote transport plays elsewhere and lowers nothing here).
    fn on_air(&self) -> Arc<dyn OnAir>;
    /// A program that records what the speakers play — the same the echo
    /// canceller takes out of the microphone — and writes raw s16le 16 kHz
    /// mono to its stdout, for a conversation's double-talk detector
    /// ([`crate::far`]); `None` when there are no speakers here to record
    /// (a remote transport: the far end cancels its own echo).
    fn speakers(&self) -> Option<tokio::process::Command> {
        None
    }
    /// A program that watches which output the speakers are: it prints
    /// `pw-metadata -m`'s lines (`update: … key:'default.audio.sink' …`) as
    /// the default output changes and sleeps otherwise, for the double-talk
    /// detector to learn a new one afresh ([`crate::output`]); `None`: the
    /// speakers' output never changes under a conversation.
    fn default_output(&self) -> Option<tokio::process::Command> {
        None
    }
    /// A program that records the microphone only while it is a Bluetooth
    /// headset's (raw audio on its stdout, read and dropped) and exits at
    /// once otherwise: held for a moment after a conversation so the
    /// headset keeps its profile ([`crate::linger`]). `None`: nothing to hold.
    fn held_microphone(&self) -> Option<tokio::process::Command> {
        None
    }
}
