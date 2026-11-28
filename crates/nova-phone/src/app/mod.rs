// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Application documents of the phone contract (released profile 1 and its additive extensions): intents,
//! challenges, proofs, answers, cursors and streams as signed typed values, voice frames, and the client adapter.
//! No keys, transport, authority or service here. Keys and roles
//! are the trust layer's ([`crate::trust`]): the device's request key signs `Intent` and `Proof`, its decision key
//! only `DecisionProof` and `ActionProof`, the owner's response key everything the owner says.
mod types;
use crate::wire;
mod codec;
mod crypto;
mod validate;
mod decide;
mod manage;
mod activity;
mod voices;
pub mod client;
pub mod media;
pub mod voice;
pub mod voice_direct;
pub use types::*;
pub use crate::sig::{digest, normalize_p256, Algorithm};
pub use crate::trust::{key_id, PublicKey, Role};
pub use crypto::{verify, preimage};
pub use decide::{Answer, Card, CardKind, MAX_REPLIES};
pub use activity::Dated;
pub use manage::{ArchivedTask, Mode, TaskRow, WorkReason, Working, MAX_TITLE};
pub use voices::{Spoken, VoiceGender, VoiceRow, MAX_VOICES, MAX_VOICE_LANGUAGES, MAX_VOICE_NAME, MAX_VOICE_NOTE};
pub use codec::{decode, encode};
pub use validate::{validate_answer, validate_cursor, StreamVerifier};
pub type Id = [u8;32];
pub use crate::wire::{Result, MAX_FRAME, MAX_TEXT, MAX_TOKEN};
pub const PROFILE: u16 = 1;
/// Every signed preimage starts with this: the released profile 1 (a later profile changes the name).
pub const MAGIC: &[u8] = b"NAVISION-CONNECT-APP-1\0";
