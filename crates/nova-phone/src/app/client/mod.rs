// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Client-side adapter of the contract: one intent per fresh connection; every owner frame is verified
//! against the declared response key and the outstanding intent before it may change client state.
//!
//! Ports keep Swift/Apple and transport out: [`Signer`] is the device's keys (Secure Enclave on the phone),
//! [`Connection`] one already-established channel whose exporter the adapter derives locally (TLS 1.3, RFC 9266),
//! [`Fresh`] the randomness source. Nothing here holds a key, an endpoint or a fixture. The adapter never parses or trusts an exporter,
//! cursor, boot or grant value that only the peer asserted.
mod pages;
mod timeline;
mod decide;
mod mode;
mod task;
mod companion;
mod voices;
pub mod media;
pub mod voice;
pub use pages::{walk, Items, Walk};
pub use timeline::{Timeline, Ended};
pub use decide::{decide, Decided, Offered};
pub use mode::{mode, set_mode, Current};
pub use task::{act, Acted, Action};
pub use companion::companion;
pub use voices::{voices, Voices};
use super::*;

/// Device signing port. Implementations sign exactly the given typed document with the key of the role its purpose
/// names and refuse any other pairing of key and purpose; they decide nothing else.
pub trait Signer {
    /// The request key: `Intent` and `Proof`.
    fn sign(&self, document: Document) -> Result<Signed>;
    /// The decision key: `DecisionProof` only. The adapter has already checked that the document names exactly this
    /// card and this answer; on the phone this call is the prompt to the person, and what it shows is `card` and
    /// `answer` as given here — not a state of the interface.
    fn decide(&self, document: Document, card: &Card, answer: &Answer) -> Result<Signed>;
    /// The decision key over an approved intent (`ActionProof`: [`Intent::approved`] — a mode switch, an archive), as
    /// the adapter of contract 052103264 asked for it. This adapter never calls it: a mode switch and an archive are
    /// proven by the request key, as every other action, and the phone asks the person nothing the desktop does not
    /// (docs/phone/b2-manage.md §3). It stays so that a signer written for that contract still builds; its default
    /// refuses.
    fn approve(&self, document: Document, intent: &Intent) -> Result<Signed> {
        let _ = (document, intent);
        Err("this signer approves no actions")
    }
}
/// Fresh unpredictable 32-byte values (attempt ids, client nonces).
pub trait Fresh { fn fresh(&mut self) -> Id; }
/// One fresh, already-authenticated channel carrying exactly one intent.
pub trait Connection {
    /// The channel binding the CLIENT derived itself for this connection.
    fn exporter(&self) -> Id;
    fn send(&mut self, frame: &Signed) -> std::io::Result<()>;
    fn receive(&mut self) -> std::io::Result<Signed>;
    /// Orderly end: our close and the owner's, with no trailing application data.
    fn end(&mut self) -> std::io::Result<()>;
}

/// The device's pinned trust: its own binding and current grant revision, the accepted declaration and the working
/// keys that declaration endorses. Built only by [`Device::pinned`], so the response key an answer is verified with
/// is always the one of the declaration the exchange names (review 570, medium 2).
#[derive(Clone, Debug)]
pub struct Device { binding: Binding, declaration: Id, grant: u64, owner: PublicKey, transport: Id }

impl Device {
    /// From a signed declaration of the root pinned at pairing: it must be that root's, for this computer and this
    /// application profile, and not older than the newest seen. Returns the new high-water mark to keep with the
    /// pairing record.
    pub fn pinned(binding: Binding, grant: u64, root: &[u8; 32], declaration: &[u8], seen: Option<&crate::trust::Seen>)
        -> Result<(Self, crate::trust::Seen)> {
        let (d, now) = crate::trust::accept_declaration(root, declaration, seen)?;
        if d.computer != binding.computer || d.application != PROFILE { return Err("declaration of another computer/profile"); }
        let owner = PublicKey { role: Role::Owner, public: d.response.to_vec() };
        Ok((Self { binding, declaration: now.digest, grant, owner, transport: d.transport }, now))
    }
    pub fn binding(&self) -> &Binding { &self.binding }
    pub fn grant(&self) -> u64 { self.grant }
    /// Digest of the accepted declaration: what every context of this device names.
    pub fn declaration(&self) -> Id { self.declaration }
    /// The response key (`Role::Owner`) of that declaration.
    pub fn owner(&self) -> &PublicKey { &self.owner }
    /// SHA-256 of the TLS SubjectPublicKeyInfo the transport must present.
    pub fn transport(&self) -> Id { self.transport }
}

#[derive(Debug)]
pub enum Error {
    /// Transport failed. `after_proof`: the owner may have acted (Say outcome unknown: retry the SAME message id).
    Transport { after_proof: bool, error: std::io::Error },
    /// The owner (or something in between) sent a frame that fails verification; nothing was applied.
    Rejected(&'static str),
}
impl From<&'static str> for Error { fn from(e: &'static str) -> Self { Error::Rejected(e) } }
pub type Done<T> = std::result::Result<T, Error>;
fn io(after_proof: bool) -> impl Fn(std::io::Error) -> Error { move |error| Error::Transport { after_proof, error } }

/// The verified challenge round: what every later frame on this connection must be bound to.
pub(super) struct Bound { pub context: Context, pub proof: Id }

/// Intent → owner Challenge (verified) → device Proof. Returns the binding all answers must carry.
/// `decision`: the card and answer of a `Decide` intent, shown to the person by the decision key's signer.
pub(super) fn prove(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, intent: &Intent,
    decision: Option<(&Card, &Answer)>) -> Done<Bound> {
    let local = conn.exporter();
    let context = Context { binding: device.binding.clone(), declaration: device.declaration, grant: device.grant,
        attempt: fresh.fresh(), channel: local, boot: [0; 32],
        client_nonce: fresh.fresh(), server_nonce: [0; 32], challenge: [0; 32], deadline: 0 };
    let request = signer.sign(Document { context: context.clone(), payload: Payload::Intent(intent.clone()) })?;
    conn.send(&request).map_err(io(false))?;
    let challenge = conn.receive().map_err(io(false))?;
    verify(&challenge, &device.owner)?;
    let c = &challenge.document.context;
    if c.channel != local || c.binding != context.binding || c.declaration != context.declaration || c.grant != context.grant || c.attempt != context.attempt
        || c.client_nonce != context.client_nonce {
        return Err(Error::Rejected("challenge context substitution"));
    }
    if challenge.document.payload != (Payload::Challenge { intent: request.digest()? }) { return Err(Error::Rejected("challenge intent")); }
    let challenged = challenge.digest()?;
    // A decision is proven by the decision key over the challenge, the card and the exact answer; everything else by the request key.
    let proof = match (intent, decision) {
        (Intent::Decide { card, answer, .. }, Some((shown, chosen))) => {
            // What the person is shown is what the proof names: the same card, the same answer.
            if shown.digest()? != *card || chosen != answer { return Err(Error::Rejected("decision shown differs from the intent")); }
            let payload = Payload::DecisionProof { challenge: challenged, card: *card, answer: answer.digest(card)? };
            signer.decide(Document { context: c.clone(), payload }, shown, chosen)?
        }
        (Intent::Decide { .. }, None) | (_, Some(_)) => return Err(Error::Rejected("a decision is proven through decide()")),
        _ => signer.sign(Document { context: c.clone(), payload: Payload::Proof { challenge: challenged } })?,
    };
    conn.send(&proof).map_err(io(true))?;
    Ok(Bound { context: c.clone(), proof: proof.digest()? })
}

/// One non-stream operation on one fresh connection: a verified Result or Receipt, then an orderly end.
pub fn call(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, intent: &Intent) -> Done<Signed> {
    if matches!(intent, Intent::Decide { .. }) { return Err(Error::Rejected("a decision is proven through decide()")); }
    if intent.approved() { return Err(Error::Rejected("an approved intent goes through set_mode() or act()")); }
    answered(device, signer, fresh, conn, intent, None)
}

pub(super) fn answered(device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, intent: &Intent,
    decision: Option<(&Card, &Answer)>) -> Done<Signed> {
    if matches!(intent, Intent::Watch { .. } | Intent::WatchActivity { .. }) { return Err(Error::Rejected("Watch is a stream: use Timeline::watch")); }
    if matches!(intent, Intent::Talk { .. }) { return Err(Error::Rejected("Talk is a lease: use voice::claim")); }
    let bound = prove(device, signer, fresh, conn, intent, decision)?;
    let answer = conn.receive().map_err(io(true))?;
    // The adapter has no owner clock: cursor expiry is the owner's to enforce (now = 0 here).
    validate_answer(&answer, &device.owner, &bound.context, bound.proof, intent, 0)?;
    conn.end().map_err(io(true))?;
    Ok(answer)
}
