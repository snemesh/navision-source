// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the pairing automaton needs from the outside: the root key, the registry and randomness. One narrow trait
//! each; the root-owned adapters come with the service. Each trait states what the automaton relies on and does
//! not check (review 572, item 4): an adapter that breaks it breaks the automaton's promises.
use nova_phone::trust::{Body, Id, Opened, Receipt, Result, Signed};

/// The computer's identity key (Ed25519, `Role::Root`). The automaton verifies that what `sign` returns is exactly
/// the body it gave, under `public`.
///
/// Adapter duties: `public` is the same for the life of the process (an offer names it); `sign` signs a `Receipt`
/// or a `Declaration` and refuses every other body — the root key never signs per-request frames (plan D-B); it
/// logs no signed bytes and signs nothing on the side.
pub trait RootKey {
    fn public(&self) -> [u8; 32];
    fn sign(&self, body: Body) -> Result<Signed>;
}

/// Unpredictable 32-byte values: offer ids, nonces, device ids, registration epochs.
///
/// Adapter duties: a CSPRNG seeded by the kernel (`getrandom`), values that do not repeat across restarts; `Err`
/// when the source is unavailable, never a weaker fallback. The automaton refuses an all-zero value.
pub trait Fresh {
    fn fresh(&mut self) -> Result<Id>;
}

/// The live registration of a device that pairs again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub device: Id,
    /// Revision of its grants; the next registration carries the next one.
    pub revision: u64,
    pub keys: Opened,
}

/// One consistent reading of the registry: all three fields are from the same moment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    /// Grows with every change of keys, grants, activations or the declaration; never repeats a value (no ABA).
    pub state: u64,
    /// Digest of the signed declaration in force.
    pub declaration: Id,
    /// The live registration whose link key was asked about, if the device is known.
    pub known: Option<Known>,
}

/// One registration as the root signed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Registration {
    pub receipt: Receipt,
    pub signed_receipt: Vec<u8>,
    /// Digest of the signed receipt: what the device's confirmations name.
    pub digest: Id,
    pub keys: Opened,
    /// Unix seconds. A registration not activated (`confirmed`) by then is dead: never served, and dropped by
    /// [`Registry::expire`]. Stored with it, so a restart or a write of unknown outcome cannot leave it alive.
    pub until: u64,
}

/// The root-owned registry (`/var/lib/novaos/phone`). The owner adapter in `nova-agentd` reads it through the feed
/// of plan D-C, never through this trait.
///
/// Adapter duties: every change is serialized under one lock shared by every process that writes the registry
/// (the root service is the only writer); each write is durable before it returns.
pub trait Registry {
    /// One consistent snapshot; `link` names the key id of the device's link key to look up.
    fn view(&self, link: Option<&Id>) -> View;
    /// Compare-and-set: stores the registration only if the state is still `expected`, in the same critical
    /// section as the comparison, and returns after the write is durable. `Err` when the state moved («the registry
    /// changed»), when the store failed, or when the outcome is unknown — in that case the record may exist, and
    /// its `until` kills it. A stored registration serves nothing until `confirmed`.
    fn register(&mut self, registration: &Registration, expected: u64) -> Result<()>;
    /// The link and request keys of `receipt` proved themselves; `decides` once the decision key did too.
    /// Idempotent. Refused (and nothing changes) for a registration that is unknown, replaced, revoked or past its
    /// `until`: a late confirmation never activates anything.
    fn confirmed(&mut self, receipt: &Id, decides: bool) -> Result<()>;
    /// The registration with this receipt digest and what the registry stored of it (`None` waiting, `Some(decides)`),
    /// if it still holds it: for a decision key that confirms after the process that signed it ended (review 587
    /// item 4).
    fn held(&self, receipt: &Id) -> Option<(Registration, Option<bool>)>;
    /// The registration will never be activated: drop it now if it is not active. Best effort; `expire` is the
    /// guarantee.
    fn abandon(&mut self, receipt: &Id);
    /// Drops every registration that was not activated by its `until`. The automaton calls it at start.
    fn expire(&mut self, now: u64);
}
