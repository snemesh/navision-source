// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Candidate trust layer of the phone contract: who the computer is, which working keys speak for it and how a
//! device's keys are registered. Pure values, encoding and checks; no keys, clock, storage or transport here.
//!
//! Not canonical until the release signal (docs/phone/b2-production-plan.md, P9): the magic says so.
//! Signed domains and the only role whose key may sign each (a signature never crosses roles):
//!
//! | Purpose | Role | Algorithm |
//! |---|---|---|
//! | `Declaration` (working keys of the computer) | `Root` | Ed25519 |
//! | `PairIntent`, `PairConfirm` | `Link` | P-256 |
//! | `Receipt` (registration) | `Root` | Ed25519 |
//! | `RequestKey` (possession of the request key) | `Device` | P-256 |
//! | `DecisionKey` (possession of the human-decision key) | `Decision` | P-256 |
//!
//! `Owner` (the response key a declaration endorses) signs application answers only; no purpose here accepts it.
mod codec;
mod device;
mod pairing;
mod types;

pub use crate::sig::{digest, normalize_p256, Algorithm, Id};
pub use crate::wire::Result;
pub use device::{Attempt, BurnError, Burnt, Confirmation, Draft, Keys, PairError, Paired, Reveal};
pub use codec::{decode, encode, preimage, verify};
pub use pairing::{accept_declaration, check_confirm, check_rebind, check_receipt, code, commitment, open_intent, transcript, Opened, Possession, Seen};
pub use types::*;

/// Every signed preimage starts with this: the released profile 1 (a later profile changes the name).
pub const MAGIC: &[u8] = b"NAVISION-CONNECT-TRUST-1\0";
pub const PROFILE: u16 = 1;
/// A signed trust document is small: the largest holds 128 project names.
pub const MAX_DOCUMENT: usize = 16 * 1024;
/// Largest frame body of a pairing connection, both ways (a signed trust document and its signature).
pub const MAX_PAIRING_FRAME: usize = MAX_DOCUMENT + 64;
/// Seconds an offer lives from its making (`Offer::expires` is set from it); the person's window falls inside.
pub const OFFER_SECONDS: u64 = 300;
/// Seconds after `Receipt::issued` within which the device's confirmations must reach the computer: `until =
/// issued + CONFIRM_SECONDS`. Before it a failed first Overview is «not confirmed yet»; after it the registration
/// is dead unless it was activated (b2-pairing-transport.md, review 587 item 6).
pub const CONFIRM_SECONDS: u64 = 120;
