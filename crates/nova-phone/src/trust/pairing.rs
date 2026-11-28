// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Pairing and declaration checks of both sides as pure functions: the comparison code, the transcript the person
//! approves, what the device accepts from the root and what the authority accepts from the device.
//!
//! Order on the wire: the device scans [`Offer`], sends [`Commit`] (its signed [`PairIntent`] hashed), gets [`Nonce`],
//! reveals the intent; both sides show [`code`]; the person at the computer compares and grants; the root signs
//! [`Receipt`]; the device answers with `PairConfirm`, `RequestKey` and, if it has one, `DecisionKey`.
//!
//! Why a relay cannot make two different pairings show one code (review 570, high 1): the code depends on the
//! revealed intent through a hash the commitment does not give away, and the intent carries the device's secret
//! 32-byte nonce. Whoever hands the device a nonce does it before the reveal, so it cannot know the device's code
//! in advance; whoever commits to the authority does it before the authority's nonce, so it cannot steer that code.
//! One guess per offer is all that is left: 10⁻⁶. The device's nonce MUST be fresh and unpredictable.
//! That holds only if the device makes one commitment per offer (review 570, second pass): it MUST bind one signed
//! intent, signature bytes included, to an offer, resend those bytes unchanged, keep the first nonce it took for good
//! and ask for a new offer after any error or uncertain recovery. Otherwise a relay with one fixed code at the
//! authority gets a fresh comparison per retry. The functions here are one try; the sequence is `device` (this
//! crate) and `nova-phone-authd`.
use super::*;

fn require(ok: bool) -> Result<()> { if ok { Ok(()) } else { Err("pairing mismatch") } }

fn tagged(domain: &[u8], parts: &[&[u8]]) -> Id {
    let mut raw = domain.to_vec();
    for p in parts { raw.extend_from_slice(p); }
    digest(&raw)
}

/// What the device sends first: its signed intent, hidden.
pub fn commitment(signed_intent: &[u8]) -> Id { tagged(b"NAVISION-CONNECT-PAIR-COMMIT\0", &[signed_intent]) }

/// The one value both sides and the registration name: the offer, the commitment, the authority's nonce and the
/// revealed intent itself — hashed apart from the commitment, so the transcript is unknown until the reveal.
pub fn transcript(offer: &Offer, nonce: &Nonce, signed_intent: &[u8]) -> Result<Id> {
    require(commitment(signed_intent) == nonce.commitment)?;
    let revealed = tagged(b"NAVISION-CONNECT-PAIR-REVEAL\0", &[signed_intent]);
    Ok(tagged(b"NAVISION-CONNECT-PAIR-TRANSCRIPT\0", &[&offer.digest()?, &nonce.commitment, &nonce.nonce, &revealed]))
}

/// The six digits the person compares between the phone and the computer's protected window.
pub fn code(transcript: &Id) -> u32 {
    let hash = tagged(b"NAVISION-CONNECT-PAIR-CODE\0", &[transcript]);
    (u64::from_be_bytes(hash[..8].try_into().unwrap()) % 1_000_000) as u32
}

/// A revealed intent the authority checked against its offer, the commitment and its own nonce.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub intent: PairIntent,
    pub transcript: Id,
    pub code: u32,
    pub link: PublicKey,
    pub request: PublicKey,
    pub decision: Option<PublicKey>,
}

/// Authority side. `now` in Unix seconds; an expired offer opens nothing.
pub fn open_intent(offer: &Offer, commit: &Commit, nonce: &Nonce, signed_intent: &[u8], now: u64) -> Result<Opened> {
    let offered = offer.digest()?;
    require(now < offer.expires && commit.offer == offered && nonce.commitment == commit.commitment && nonce.nonce != [0; 32])?;
    require(commitment(signed_intent) == commit.commitment)?;
    let signed = decode(signed_intent)?;
    let Body::PairIntent(intent) = &signed.body else { return Err("not a pair intent") };
    require(intent.offer == offered && intent.declaration == offer.declaration)?;
    let link = PublicKey { role: Role::Link, public: intent.link.clone() };
    verify(&signed, &link)?;
    let transcript = transcript(offer, nonce, signed_intent)?;
    Ok(Opened {
        transcript,
        code: code(&transcript),
        request: PublicKey { role: Role::Device, public: intent.request.clone() },
        decision: intent.decision.clone().map(|public| PublicKey { role: Role::Decision, public }),
        link,
        intent: intent.clone(),
    })
}

/// Device side: the receipt is the scanned root's, about this pairing and exactly these keys in these roles.
/// Returns it with its digest, which the confirmations name.
pub fn check_receipt(offer: &Offer, transcript: &Id, intent: &PairIntent, receipt: &[u8]) -> Result<(Receipt, Id)> {
    let root = PublicKey { role: Role::Root, public: offer.root.to_vec() };
    let signed = decode(receipt)?;
    verify(&signed, &root)?;
    let Body::Receipt(r) = &signed.body else { return Err("not a receipt") };
    require(r.computer == root.id() && r.declaration == offer.declaration && r.transcript == *transcript)?;
    require(r.link == key_id(Role::Link, &intent.link) && r.request == key_id(Role::Device, &intent.request))?;
    require(r.decision == intent.decision.as_ref().map(|d| key_id(Role::Decision, d)))?;
    Ok((r.clone(), signed.digest()?))
}

/// Authority side: one confirmation of `receipt` by the key registered in the role that purpose belongs to.
pub fn check_confirm(receipt: &Id, key: &PublicKey, signed: &[u8]) -> Result<Role> {
    let signed = decode(signed)?;
    verify(&signed, key)?;
    match &signed.body {
        Body::PairConfirm { receipt: r } | Body::RequestKey { receipt: r } | Body::DecisionKey { receipt: r } if r == receipt => Ok(key.role),
        _ => Err("not a confirmation of this receipt"),
    }
}

/// Authority side, when a known device registers again: the kind of a key is never lowered. A device that had a
/// decision key keeps having one, and no key moves into another role (a request key cannot become the decision key).
pub fn check_rebind(previous: &Opened, next: &Opened) -> Result<()> {
    if previous.decision.is_some() && next.decision.is_none() { return Err("rebind drops the decision key"); }
    let keys = |o: &Opened| [Some(o.link.clone()), Some(o.request.clone()), o.decision.clone()];
    for old in keys(previous).iter().flatten() {
        for new in keys(next).iter().flatten() {
            if old.public == new.public && old.role != new.role { return Err("rebind moves a key into another role"); }
        }
    }
    Ok(())
}

/// Which keys of ONE registration proved themselves: it owns that registration's keys and receipt, so
/// confirmations of two registrations can never add up. Nothing is served before `active`; nothing is decided
/// before `decides`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Possession { opened: Opened, receipt: Id, link: bool, request: bool, decision: bool }

impl Possession {
    /// For the registration whose signed receipt has this digest.
    pub fn new(opened: Opened, receipt: Id) -> Self { Self { opened, receipt, link: false, request: false, decision: false } }
    /// Takes one signed confirmation; the key is the one this registration holds in the purpose's role.
    pub fn confirm(&mut self, signed: &[u8]) -> Result<Role> {
        let role = decode(signed)?.body.role();
        let key = match role {
            Role::Link => &self.opened.link,
            Role::Device => &self.opened.request,
            Role::Decision => self.opened.decision.as_ref().ok_or("no decision key registered")?,
            _ => return Err("not a confirmation of this receipt"),
        };
        check_confirm(&self.receipt, key, signed)?;
        match role { Role::Link => self.link = true, Role::Device => self.request = true, _ => self.decision = true }
        Ok(role)
    }
    pub fn active(&self) -> bool { self.link && self.request }
    pub fn decides(&self) -> bool { self.active() && self.decision }
}

/// The newest declaration a device has accepted; it lives with the pairing record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen { pub generation: u64, pub digest: Id }

/// Device side: a declaration of the pinned root, not older than the newest seen. The same generation with
/// another digest is a fork — an attack signal, never an update.
pub fn accept_declaration(root: &[u8; 32], signed: &[u8], seen: Option<&Seen>) -> Result<(Declaration, Seen)> {
    let key = PublicKey { role: Role::Root, public: root.to_vec() };
    let signed = decode(signed)?;
    verify(&signed, &key)?;
    let Body::Declaration(d) = &signed.body else { return Err("not a declaration") };
    require(d.computer == key.id())?;
    let now = Seen { generation: d.generation, digest: signed.digest()? };
    match seen {
        Some(s) if now.generation < s.generation => Err("stale declaration"),
        Some(s) if now.generation == s.generation && now.digest != s.digest => Err("declaration fork"),
        _ => Ok((d.clone(), now)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_has_six_digits_and_follows_the_transcript() {
        let (a, b) = (code(&[1; 32]), code(&[2; 32]));
        assert!(a < 1_000_000 && b < 1_000_000 && a != b);
        assert_eq!(a, code(&[1; 32]));
    }
}
