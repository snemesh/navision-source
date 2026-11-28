// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Device side of pairing as one automaton: an offer is used for exactly one signed intent, the first nonce stays
//! for good, and anything in doubt needs a new offer.
//!
//! Why an automaton and not only the functions of `pairing` (review 570, second pass): «one guess per offer» is a
//! property of the sequence. A relay that holds one fixed code at the authority may feed the phone a nonce, read its
//! code and make it try again; every retry with a new signature or a new nonce is one more comparison against that
//! fixed code. So here:
//!
//! - [`Draft::new`] marks the offer used in the device's durable memory ([`Burnt`]) before anything is signed; a
//!   second draft of that offer is refused in this run and after a restart;
//! - [`Draft::sign`] takes the draft by value: one intent, one signature. The signed bytes never change;
//! - [`Attempt::commit`] and the reveal of [`Attempt::nonce`] give the same bytes on every call (a resend, never a
//!   new signature);
//! - the first nonce is kept: the same one again repeats the answer, another one is refused;
//! - every error ends the attempt ([`PairError::Ended`] after it): what is left is a new offer;
//! - an [`Attempt`] cannot be stored or restored. After a restart, a failed signature or a failed durable write
//!   the offer is spent and the person scans a new one;
//! - the mark of a used offer is never dropped (review 572, high 1): an offer is unsigned, so its `expires` cannot
//!   be trusted to say when the authority forgot it — the same id with a later end would start a second attempt;
//! - nothing secret is printable: `Debug` of a draft or an attempt shows neither the intent, its secret nonce nor
//!   the signed bytes (review 572, medium 2) — the reveal exists only as the answer to the nonce.
use super::*;

/// Why a step of the device's pairing failed: a closed list for the client's boundary. Each ends what it happened
/// to — the draft (nothing spent only for `Input`, `Expired` and `Offer`, which fail before the mark) or the
/// attempt — and the person scans a new offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairError {
    /// Not an offer of ours, or damaged.
    Offer,
    /// The offer has ended (by the device's clock; the computer is the judge of its own).
    Expired,
    /// The offer was already used by this device.
    Used,
    /// The mark of the used offer could not be stored.
    Store,
    /// The device's name, keys or nonce cannot make a valid intent. Nothing was spent.
    Input,
    /// The link key's signature does not verify (or is not a raw 64-byte one).
    Signature,
    /// Not the nonce of this attempt, or a second, different one.
    Nonce,
    /// Not the root's receipt of this pairing and these keys, a second, different one, or one before the nonce.
    Receipt,
    /// The attempt already failed once: nothing more comes from it.
    Ended,
}

/// Why the mark of a used offer was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BurnError {
    /// Already marked.
    Used,
    /// Cannot be stored durably.
    Store,
}

type Step<T> = std::result::Result<T, PairError>;

/// The device's durable memory of offers it has used. An adapter (the phone's keychain or file store) implements it.
pub trait Burnt {
    /// Marks the offer's one-use id as used, for ever: a test-and-set that returns only after the mark is durable
    /// and that no other process of the app can race. Marks are never dropped or rolled back (32 bytes per pairing
    /// ever made). Both errors mean «scan a new offer».
    fn burn(&mut self, offer: Id) -> std::result::Result<(), BurnError>;
}

/// The public halves of the device's three keys, each in its own slot (uncompressed SEC1 P-256).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub link: Vec<u8>,
    pub request: Vec<u8>,
    /// Absent on a device that cannot ask for the person at every signature.
    pub decision: Option<Vec<u8>>,
}

/// An intent that waits for its one signature. The offer is already spent.
pub struct Draft { offer: Offer, intent: PairIntent, key: Id }

/// The first bytes of an offer's one-use id: enough to tell two apart in a log, nothing more.
fn short(id: &Id) -> String { id[..4].iter().map(|b| format!("{b:02x}")).collect() }

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Draft {{ offer: {}… }}", short(&self.offer.offer)) }
}

impl Draft {
    /// `nonce` is the device's fresh secret of this attempt (32 unpredictable bytes); `now` in Unix seconds.
    pub fn new(offer: Offer, keys: Keys, name: String, nonce: Id, now: u64, burnt: &mut dyn Burnt) -> Step<Self> {
        let intent = PairIntent {
            offer: offer.digest().map_err(|_| PairError::Offer)?,
            declaration: offer.declaration,
            name,
            link: keys.link,
            request: keys.request,
            decision: keys.decision,
            nonce,
        };
        if now >= offer.expires { return Err(PairError::Expired); }
        let key = key_id(Role::Link, &intent.link);
        // Proves the intent is a valid document before the offer is spent on it.
        preimage(&Body::PairIntent(intent.clone()), key).map_err(|_| PairError::Input)?;
        burnt.burn(offer.offer).map_err(|e| match e { BurnError::Used => PairError::Used, BurnError::Store => PairError::Store })?;
        Ok(Self { offer, intent, key })
    }

    /// What the link key signs.
    pub fn preimage(&self) -> Result<Vec<u8>> { preimage(&Body::PairIntent(self.intent.clone()), self.key) }

    /// Takes the link key's raw r‖s signature (normalised to low `s` here). A signature that does not verify
    /// loses the draft, and with it the offer.
    pub fn sign(self, signature: &[u8]) -> Step<Attempt> {
        let bad = |_| PairError::Signature;
        let signed = Signed { key: self.key, body: Body::PairIntent(self.intent.clone()), signature: normalize_p256(signature).map_err(bad)? };
        verify(&signed, &PublicKey { role: Role::Link, public: self.intent.link.clone() }).map_err(bad)?;
        let signed = encode(&signed).map_err(bad)?;
        let commit = Commit { offer: self.intent.offer, commitment: commitment(&signed) };
        Ok(Attempt { offer: self.offer, intent: self.intent, signed, commit, nonce: None, paired: None, ended: false })
    }
}

/// What the device shows and sends once it holds the authority's nonce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reveal<'a> {
    /// The six digits the person compares with the computer's protected window.
    pub code: u32,
    /// The signed intent: the same bytes the commitment hides.
    pub signed_intent: &'a [u8],
}

/// One confirmation the device still has to sign: the key of `role` signs `preimage`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmation { pub role: Role, pub preimage: Vec<u8> }

/// The pairing record the device keeps: the pinned root, the declaration it paired under and the root's receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paired {
    pub root: [u8; 32],
    pub declaration: Id,
    pub receipt: Receipt,
    /// The signed receipt as received: verifiable again under `root`.
    pub signed_receipt: Vec<u8>,
    /// What the confirmations name.
    pub receipt_digest: Id,
    /// One per registered key. Key confirmation, never a grant.
    pub confirmations: Vec<Confirmation>,
}

impl Paired {
    /// The signed confirmation of `role` from that key's raw signature.
    /// It is not verified here (the device holds no reason to doubt its own key); the authority verifies it.
    pub fn confirmation(&self, role: Role, signature: &[u8]) -> Step<Vec<u8>> {
        let (body, key) = confirmation(role, &self.receipt).ok_or(PairError::Input)?;
        let signature = normalize_p256(signature).map_err(|_| PairError::Signature)?;
        encode(&Signed { key, body: body(self.receipt_digest), signature }).map_err(|_| PairError::Signature)
    }
}

type Purpose = fn(Id) -> Body;

fn confirmation(role: Role, receipt: &Receipt) -> Option<(Purpose, Id)> {
    match role {
        Role::Link => Some((|receipt| Body::PairConfirm { receipt }, receipt.link)),
        Role::Device => Some((|receipt| Body::RequestKey { receipt }, receipt.request)),
        Role::Decision => receipt.decision.map(|key| (((|receipt| Body::DecisionKey { receipt }) as Purpose), key)),
        _ => None,
    }
}

/// The one attempt of an offer. Lives in memory only.
pub struct Attempt {
    offer: Offer,
    intent: PairIntent,
    signed: Vec<u8>,
    commit: Commit,
    nonce: Option<(Nonce, Id)>,
    paired: Option<Paired>,
    ended: bool,
}

impl std::fmt::Debug for Attempt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stage = match (self.ended, &self.nonce, &self.paired) {
            (true, ..) => "ended",
            (_, None, _) => "committed",
            (_, Some(_), None) => "revealed",
            _ => "paired",
        };
        write!(f, "Attempt {{ offer: {}…, {stage} }}", short(&self.offer.offer))
    }
}

impl Attempt {
    /// Runs one step; an error ends the attempt for good.
    fn step<T>(&mut self, run: impl FnOnce(&mut Self) -> Step<T>) -> Step<T> {
        if self.ended { return Err(PairError::Ended); }
        let out = run(self);
        self.ended = out.is_err();
        out
    }

    /// The first message. The same value on every call: a lost message is sent again as it was.
    pub fn commit(&self) -> &Commit { &self.commit }

    /// Takes the authority's nonce and gives the code and the reveal. The first nonce stays: the same one again
    /// gives the same answer (even after the offer's end: it is a resend); another one ends the attempt.
    pub fn nonce(&mut self, nonce: &Nonce, now: u64) -> Step<Reveal<'_>> {
        let transcript = self.step(|this| this.take_nonce(nonce, now))?;
        Ok(Reveal { code: code(&transcript), signed_intent: &self.signed })
    }

    fn take_nonce(&mut self, nonce: &Nonce, now: u64) -> Step<Id> {
        Ok(match &self.nonce {
            Some((first, transcript)) => {
                if first != nonce { return Err(PairError::Nonce); }
                *transcript
            }
            None => {
                if now >= self.offer.expires { return Err(PairError::Expired); }
                if nonce.commitment != self.commit.commitment || nonce.nonce == [0; 32] { return Err(PairError::Nonce); }
                let transcript = transcript(&self.offer, nonce, &self.signed).map_err(|_| PairError::Nonce)?;
                self.nonce = Some((nonce.clone(), transcript));
                transcript
            }
        })
    }

    /// Takes the root's signed receipt of this pairing. The first accepted receipt stays, as the nonce does; another
    /// one, or one before the nonce, ends the attempt.
    pub fn receipt(&mut self, signed_receipt: &[u8]) -> Step<&Paired> {
        self.step(|this| this.take_receipt(signed_receipt))?;
        Ok(self.paired.as_ref().expect("set by take_receipt"))
    }

    fn take_receipt(&mut self, signed_receipt: &[u8]) -> Step<()> {
        let bad = |_| PairError::Receipt;
        let (_, transcript) = self.nonce.as_ref().ok_or(PairError::Receipt)?;
        if let Some(paired) = &self.paired {
            if paired.signed_receipt != signed_receipt { return Err(PairError::Receipt); }
        } else {
            let (receipt, receipt_digest) = check_receipt(&self.offer, transcript, &self.intent, signed_receipt).map_err(bad)?;
            let confirmations = [Role::Link, Role::Device, Role::Decision].into_iter()
                .filter_map(|role| confirmation(role, &receipt).map(|(body, key)| (role, body(receipt_digest), key)))
                .map(|(role, body, key)| Ok(Confirmation { role, preimage: preimage(&body, key).map_err(bad)? }))
                .collect::<Step<_>>()?;
            self.paired = Some(Paired {
                root: self.offer.root,
                declaration: self.offer.declaration,
                receipt,
                signed_receipt: signed_receipt.to_vec(),
                receipt_digest,
                confirmations,
            });
        }
        Ok(())
    }
}
