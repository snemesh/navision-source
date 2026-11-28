// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the owner's admission needs from the outside: the root authority's registry, the response key, time and
//! randomness. Each is one narrow trait; the adapters (authority feed, key store, system clock) come with P4/P5.
use nova_phone::app::{Binding, Document, Id, PublicKey, Signed};

/// One live registration as the root authority states it NOW (plan D-C): never a cached file of the user's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Registration {
    pub binding: Binding,
    /// The device's request key (`Role::Device`).
    pub request: PublicKey,
    /// The device's decision key (`Role::Decision`), only if it is registered AND proved its possession.
    pub decision: Option<PublicKey>,
    /// Revision of the grants below; a frame naming another revision is stale.
    pub grant: u64,
    pub projects: Vec<String>,
    pub say: bool,
    pub decide: bool,
}

/// One consistent reading of the registry for one binding: taken under ONE hold of the view, so a revoke can never
/// land between reading the registration and reading the declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub registration: Registration,
    /// Digest of the signed declaration in force.
    pub declaration: Id,
    /// The view's revision at this reading: a release token names it, and a send under the token is refused once
    /// the view cut this binding after it (`gate.rs`).
    pub revision: u64,
}

/// The owner's fresh view of the registry and of the declaration it runs under.
pub(crate) trait Registry {
    /// The live registration of exactly this (computer, device, key epoch) with the declaration in force. `None` for
    /// an unknown, revoked or superseded one, for one whose cutoff is still owed, and whenever the view is not known
    /// to be fresh (gap, lost authority): admission then refuses everything.
    fn entry(&self, binding: &Binding) -> Option<Entry>;
}

/// The response key (`Role::Owner`) endorsed by the declaration: signs exactly the given document.
pub(crate) trait Respond {
    fn sign(&self, document: Document) -> Result<Signed, &'static str>;
}

/// Seconds that only grow while this owner runs (deadlines of challenges; never wall time from the peer).
pub(crate) trait Clock {
    fn now(&self) -> u64;
}

/// Unpredictable 32-byte values (challenge ids, server nonces).
pub(crate) trait Fresh {
    fn fresh(&mut self) -> Id;
}
