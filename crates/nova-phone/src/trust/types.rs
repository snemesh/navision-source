// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Values of the trust layer. Every signed domain is its own typed body; unsigned pairing steps are plain records.
use super::{Algorithm, Id};
use crate::wire::{Wire, W};

/// Whose key it is. The role is part of the key id and of every preimage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The computer's identity, held by the root authority. Signs declarations and registrations, nothing per request.
    Root,
    /// The owner adapter's response key, endorsed by a declaration.
    Owner,
    /// The device's pairing key.
    Link,
    /// The device's request key: intents and their proofs.
    Device,
    /// The device's human-decision key: on the phone every signature asks for the person (Face ID).
    Decision,
}

impl Role {
    pub fn algorithm(self) -> Algorithm {
        match self { Self::Root | Self::Owner => Algorithm::Ed25519, _ => Algorithm::P256 }
    }
}

/// `SHA-256(domain ‖ role ‖ algorithm ‖ public)`: one public key in two roles has two ids.
pub fn key_id(role: Role, public: &[u8]) -> Id {
    let mut w = W(b"NAVISION-CONNECT-KEY-ID\0".to_vec());
    // Fixed-width fields into a fresh buffer: cannot exceed the frame budget.
    role.put(&mut w).and_then(|()| role.algorithm().put(&mut w)).expect("two bytes");
    w.0.extend_from_slice(public);
    super::digest(&w.0)
}

/// A key the verifier already trusts in exactly one role.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey { pub role: Role, pub public: Vec<u8> }

impl PublicKey {
    pub fn id(&self) -> Id { key_id(self.role, &self.public) }
}

/// The working keys that speak for the computer, endorsed by its root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declaration {
    /// Key id of the root key that signs it.
    pub computer: Id,
    /// Monotonic; one generation has exactly one digest.
    pub generation: u64,
    /// The application profile served under these keys.
    pub application: u16,
    /// SHA-256 of the TLS certificate's SubjectPublicKeyInfo (DER).
    pub transport: Id,
    /// Ed25519 response key (`Role::Owner`).
    pub response: [u8; 32],
}

/// What the computer shows as a QR code. Unsigned: the screen the person scans is the trust anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    /// Root public key (Ed25519).
    pub root: [u8; 32],
    /// Digest of the signed declaration in force.
    pub declaration: Id,
    /// Random, one use.
    pub offer: Id,
    /// Unix seconds.
    pub expires: u64,
}

/// The device's first message: it fixes its keys before it learns the computer's nonce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit { pub offer: Id, pub commitment: Id }

/// The authority's answer to a commitment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nonce { pub commitment: Id, pub nonce: Id }

/// The device's keys and name, revealed after the nonce. Signed by the link key it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairIntent {
    /// Digest of the scanned offer.
    pub offer: Id,
    pub declaration: Id,
    /// Shown to the person at the computer.
    pub name: String,
    /// P-256, uncompressed SEC1 (65 bytes), each in its own slot; the three are different keys.
    pub link: Vec<u8>,
    pub request: Vec<u8>,
    /// Absent on a device that cannot ask for the person at every signature: it then never decides.
    pub decision: Option<Vec<u8>>,
    /// The device's salt of the commitment.
    pub nonce: Id,
}

/// What the person at the computer granted. A broader grant is a new registration, never an edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grants {
    pub revision: u64,
    /// Sorted, unique.
    pub projects: Vec<String>,
    pub say: bool,
    /// Human decisions; needs a registered decision key.
    pub decide: bool,
}

/// The root's registration of one device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    pub computer: Id,
    pub device: Id,
    /// Random per registration.
    pub epoch: Id,
    pub declaration: Id,
    /// [`super::transcript`] of the pairing the person approved.
    pub transcript: Id,
    /// Key ids in their roles.
    pub link: Id,
    pub request: Id,
    pub decision: Option<Id>,
    pub grants: Grants,
    /// Unix seconds.
    pub issued: u64,
}

/// A signed domain. The tag is the purpose; its role is fixed by [`Body::role`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    Declaration(Declaration),
    PairIntent(PairIntent),
    Receipt(Receipt),
    /// The device saw this receipt and keeps the pairing. Key confirmation, never a grant.
    PairConfirm { receipt: Id },
    /// The request key exists and is the device's.
    RequestKey { receipt: Id },
    /// The decision key exists and answered to the person once.
    DecisionKey { receipt: Id },
}

impl Body {
    pub fn role(&self) -> Role {
        match self {
            Self::Declaration(_) | Self::Receipt(_) => Role::Root,
            Self::PairIntent(_) | Self::PairConfirm { .. } => Role::Link,
            Self::RequestKey { .. } => Role::Device,
            Self::DecisionKey { .. } => Role::Decision,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    pub key: Id,
    pub body: Body,
    /// Raw 64 bytes: Ed25519, or P-256 r‖s with low `s`.
    pub signature: Vec<u8>,
}
