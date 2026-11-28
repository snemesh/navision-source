// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Vox as NovaOS sees it: dictation and speech. Recording, the providers'
//! connections, reading text aloud and the keyring run in the `nova-voxd`
//! service, a process of its own, so that a crash or a stall there cannot
//! take the desktop down and its clients link no async runtime, TLS or
//! networking. This crate is what both sides share: the protocol ([`wire`]),
//! the providers and what each offers ([`provider`]), the engines that
//! hear speech ([`stt`]), the client's end of
//! the protocol ([`link`]), sound over the protocol itself ([`audio`]) and that end on a thread of its own for a window
//! without an event loop to watch a pipe ([`remote`]).

pub mod audio;
pub mod dictionary;
pub mod link;
pub mod provider;
pub mod remote;
pub mod settings;
pub mod stt;
pub mod voices;
pub mod wire;

pub use dictionary::Dictionary;
pub use link::{Link, Watch};
pub use nova_child::Program;
pub use provider::{Caps, Provider};
pub use remote::{Heard, Order, Remote};
pub use stt::{SttCaps, SttEngine};
pub use audio::{Chunk, Samples, Sink, Source, Span};
pub use wire::{CloneStatus, ClonedVoice, Duck, Echo, EchoStatus, Event, KeyJob, KeyOf, Priority, Secret, SessionOptions, Voice, VoiceInfo};
