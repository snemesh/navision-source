// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Authority side of pairing as one automaton: an offer takes one commitment, a commitment gets one nonce, the
//! person is asked about one immutable object and that object is consumed once.
//!
//! Order: [`Pairings::offer`] (the QR) → [`Pairings::commit`] → [`Pairings::reveal`] (gives the [`Pending`] the
//! protected window shows) → [`Pairings::decide`] (the person's answer about exactly that object; signs the
//! receipt) → [`Pairings::confirm`] (the device's keys prove themselves).
//!
//! Rules that carry «one guess per offer» and «signed is what was shown» (reviews 569, 570 and 572):
//! - an offer lives in memory only: after a restart every offer is unknown and refused — the person shows a new one;
//! - a new offer takes the place of the earlier ones no device committed to: only the QR on the screen is taken;
//! - the first commitment of an offer stays; the same one again gets the same nonce, another one is refused;
//! - only the bytes the commitment hides open it, and they give the same `Pending` every time;
//! - `Pending` is built from one consistent view of the registry; an answer names its digest. «Yes» signs only if
//!   the offer has not expired, and the receipt is released only after the registry stored it by compare-and-set
//!   against the state the object was built under: a change between the question and the write signs nothing
//!   that anyone receives;
//! - every answer to a question that does not sign — «no», another digest, expiry, a changed registry, a store
//!   that failed — spends the offer. An answer when nothing was asked changes nothing;
//! - a registration serves nothing until the registry stored the activation by the link and request keys, and
//!   is dead past its durable `until` whatever happens to this process;
//! - a device that lost the receipt gets the STORED one again only for the byte-identical reveal ([`Pairings::again`],
//!   review 587 item 3); there is no «receipt of an offer» for anyone else;
//! - «active» (link + request stored) and «decides» (the decision key too) are two states (review 587 item 4): once
//!   active, only the decision key's confirmation is taken, everything else is refused;
//! - time never goes back inside the automaton: an earlier `now` than one already seen counts as the later one.
use crate::{pending::Pending, ports::{Fresh, Registration, Registry, RootKey}};
use nova_phone_feed::bus::offers;
use nova_phone::trust::{check_confirm, check_rebind, decode, digest, encode, open_intent, verify, Body, Commit, Grants, Id, Nonce, Offer, Opened,
    Possession, PublicKey, Receipt, Result, Role};

/// What the registry holds of a registration after a confirmation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    /// Not active yet: the link and request keys have not both confirmed (or the store failed; the same
    /// confirmation again retries it).
    Waiting,
    /// Link and request confirmed and stored: admission works. A registered decision key has not confirmed yet.
    Active,
    /// Also the decision key confirmed and stored: human decisions may be served.
    Decides,
}

/// Finite budgets of the automaton.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Pairings under way at once: offers a device answered, up to their end. A person pairs one phone at a time; a
    /// few cover a QR shown again after a mistake. An offer no device answered never counts against the next one:
    /// the new QR takes its place ([`Pairings::offer`]).
    pub offers: usize,
    /// Seconds an offer lives: scanning the QR, comparing six digits and answering the window. It bounds how long
    /// an unanswered offer holds a slot; an expired one costs a new QR, nothing else.
    pub offer_ttl: u64,
    /// Seconds a signed registration waits for the device's confirmations. They are signatures the phone makes at
    /// once, the decision key's after one Face ID prompt; past it the registration is dead.
    pub confirm_ttl: u64,
}

impl Default for Limits {
    fn default() -> Self { Self { offers: 4, offer_ttl: nova_phone::trust::OFFER_SECONDS, confirm_ttl: nova_phone::trust::CONFIRM_SECONDS } }
}

/// Projects one offer may grant; the receipt's codec takes no more.
const MAX_PROJECTS: usize = 128;

/// What the person at the computer chose to grant before showing the QR. Shown again in the protected window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Sorted, unique, at most 128; each 1–96 bytes without control characters.
    pub projects: Vec<String>,
    pub say: bool,
    /// Granted only to a device that registers a decision key.
    pub decide: bool,
}

impl Wanted {
    fn check(&self) -> Result<()> {
        let name = |p: &String| !p.is_empty() && p.len() <= 96 && !p.chars().any(char::is_control);
        let ok = self.projects.len() <= MAX_PROJECTS && self.projects.iter().all(name) && self.projects.windows(2).all(|p| p[0] < p[1]);
        if ok { Ok(()) } else { Err("projects not valid") }
    }
}

enum Stage {
    Offered,
    Committed { commit: Commit, nonce: Nonce },
    Asked { commit: Commit, nonce: Nonce, signed_intent: Vec<u8>, pending: Box<Pending>, keys: Box<Opened> },
    Registered(Box<Registered>),
}

struct Registered {
    commit: Commit,
    nonce: Nonce,
    receipt: Vec<u8>,
    digest: Id,
    /// Digest of the accepted reveal: only these bytes get the receipt again.
    reveal: Id,
    possession: Possession,
    /// The registration has a decision key that may still confirm.
    decision: bool,
    /// What the registry stored: `None` before the activation, then whether it decides.
    stored: Option<bool>,
    until: u64,
}

struct Slot { offer: Offer, digest: Id, wanted: Wanted, stage: Stage }

pub struct Pairings<K, R, F> { key: K, registry: R, fresh: F, limits: Limits, slots: Vec<Slot>, last: u64 }

impl<K: RootKey, R: Registry, F: Fresh> Pairings<K, R, F> {
    /// Starts with no offers; registrations a previous process left unactivated past their end are dropped.
    pub fn new(key: K, mut registry: R, fresh: F, limits: Limits, now: u64) -> Self {
        registry.expire(now);
        Self { key, registry, fresh, limits, slots: vec![], last: now }
    }

    pub fn registry(&self) -> &R { &self.registry }
    /// The root key, for the declaration the service signs after its own question (plan D-B).
    pub fn key(&self) -> &K { &self.key }
    pub fn registry_mut(&mut self) -> &mut R { &mut self.registry }

    fn fresh(&mut self) -> Result<Id> {
        let value = self.fresh.fresh()?;
        if value == [0; 32] { Err("no randomness") } else { Ok(value) }
    }

    /// Time as the automaton counts it: never earlier than a moment it has already seen.
    fn tick(&mut self, now: u64) -> u64 {
        self.last = self.last.max(now);
        self.last
    }

    /// Drops what has run out: offers past their end, registrations past theirs (unactivated ones abandoned).
    fn sweep(&mut self, now: u64) -> u64 {
        let now = self.tick(now);
        let registry = &mut self.registry;
        self.slots.retain(|slot| match &slot.stage {
            Stage::Registered(r) => {
                if now >= r.until && r.stored.is_none() { registry.abandon(&r.digest); }
                now < r.until
            }
            _ => now < slot.offer.expires,
        });
        // What ran out in the registry too: unactivated registrations, and decision keys that never confirmed.
        self.registry.expire(now);
        now
    }

    /// The Unix second the last pairing in progress ends by itself (an offer shown, a registration waiting for the
    /// device); `None` with none. A service asked to make way for a newer program waits it out (`Retire`).
    pub fn open_until(&mut self, now: u64) -> Option<u64> {
        self.sweep(now);
        self.slots.iter().map(|slot| match &slot.stage { Stage::Registered(r) => r.until, _ => slot.offer.expires }).max()
    }

    fn slot(&mut self, offer: &Id, now: u64) -> Result<(usize, u64)> {
        let now = self.sweep(now);
        Ok((self.slots.iter().position(|slot| slot.digest == *offer).ok_or("unknown offer")?, now))
    }

    /// A new offer for the QR. `now` in Unix seconds, here and below.
    ///
    /// It takes the place of every earlier offer no device committed to (#1887: each press of «Подключить телефон»
    /// held a slot for five minutes, and the fifth was refused): the person sees one QR, so only the newest one is
    /// taken. An offer a device answered stays to its end — its one guess is spent whatever is pressed — and
    /// [`Limits::offers`] of those refuse a new one until the first of them ends ([`Pairings::frees_at`]).
    pub fn offer(&mut self, wanted: Wanted, now: u64) -> Result<Offer> {
        let now = self.sweep(now);
        wanted.check()?;
        let unused = |slot: &Slot| matches!(slot.stage, Stage::Offered);
        if self.slots.iter().filter(|slot| !unused(slot)).count() >= self.limits.offers { return Err(offers::TOO_MANY); }
        let (root, declaration) = (self.key.public(), self.registry.view(None).declaration);
        let offer = Offer { root, declaration, offer: self.fresh()?, expires: now.saturating_add(self.limits.offer_ttl) };
        let digest = offer.digest()?;
        // Only once the new one exists: a refusal above leaves the QR on the screen as good as it was.
        self.slots.retain(|slot| !unused(slot));
        self.slots.push(Slot { offer: offer.clone(), digest, wanted, stage: Stage::Offered });
        Ok(offer)
    }

    /// When the first pairing under way ends by itself (Unix seconds): what a refused [`Pairings::offer`] waits
    /// for. `None` with none under way.
    pub fn frees_at(&self) -> Option<u64> {
        self.slots.iter().filter_map(|slot| match &slot.stage {
            Stage::Offered => None,
            Stage::Registered(r) => Some(r.until),
            _ => Some(slot.offer.expires),
        }).min()
    }

    /// The device's commitment. The first one of an offer stays.
    pub fn commit(&mut self, commit: &Commit, now: u64) -> Result<Nonce> {
        commit.encode()?;
        let (at, _) = self.slot(&commit.offer, now)?;
        let first = match &self.slots[at].stage {
            Stage::Offered => None,
            Stage::Committed { commit, nonce } | Stage::Asked { commit, nonce, .. } => Some((commit, nonce)),
            Stage::Registered(r) => Some((&r.commit, &r.nonce)),
        };
        if let Some((first, nonce)) = first {
            return if first == commit { Ok(nonce.clone()) } else { Err("a second commitment") };
        }
        let nonce = Nonce { commitment: commit.commitment, nonce: self.fresh()? };
        nonce.encode()?;
        self.slots[at].stage = Stage::Committed { commit: commit.clone(), nonce: nonce.clone() };
        Ok(nonce)
    }

    /// The revealed intent. Gives the object to ask the person about; the same bytes give the same object.
    pub fn reveal(&mut self, offer: &Id, signed_intent: &[u8], now: u64) -> Result<Pending> {
        let (at, now) = self.slot(offer, now)?;
        let (commit, nonce) = match &self.slots[at].stage {
            Stage::Offered => return Err("a reveal before the commitment"),
            Stage::Registered(_) => return Err("already answered"),
            Stage::Asked { signed_intent: first, pending, .. } => {
                return if first == signed_intent { Ok((**pending).clone()) } else { Err("pairing mismatch") };
            }
            Stage::Committed { commit, nonce } => (commit.clone(), nonce.clone()),
        };
        // A wrong reveal leaves the slot as it was: only the committed bytes can open it.
        let keys = open_intent(&self.slots[at].offer, &commit, &nonce, signed_intent, now)?;
        // From here every refusal spends the offer: the same bytes would be refused again.
        let pending = match self.pending(at, &keys) {
            Ok(pending) => pending,
            Err(reason) => {
                self.slots.remove(at);
                return Err(reason);
            }
        };
        self.slots[at].stage = Stage::Asked { commit, nonce, signed_intent: signed_intent.to_vec(), pending: Box::new(pending.clone()), keys: Box::new(keys) };
        Ok(pending)
    }

    /// The object to ask about, from ONE view of the registry.
    fn pending(&mut self, at: usize, keys: &Opened) -> Result<Pending> {
        let view = self.registry.view(Some(&keys.link.id()));
        let slot = &self.slots[at];
        if view.declaration != slot.offer.declaration { return Err("the registry changed"); }
        if let Some(known) = &view.known { check_rebind(&known.keys, keys)?; }
        let decision = keys.decision.as_ref().map(PublicKey::id);
        let grants = Grants {
            revision: view.known.as_ref().map_or(Ok(1), |known| known.revision.checked_add(1).ok_or("grant revision"))?,
            projects: slot.wanted.projects.clone(),
            say: slot.wanted.say,
            decide: slot.wanted.decide && decision.is_some(),
        };
        let (offer, expires, declaration) = (slot.digest, slot.offer.expires, slot.offer.declaration);
        let device = match &view.known { Some(known) => known.device, None => self.fresh()? };
        Ok(Pending {
            offer,
            transcript: keys.transcript,
            code: keys.code,
            name: keys.intent.name.clone(),
            replaces: view.known.is_some(),
            device,
            link: keys.link.id(),
            request: keys.request.id(),
            decision,
            grants,
            declaration,
            state: view.state,
            expires,
        })
    }

    /// The person's answer about the object with digest `shown`. «Yes» about the current object signs and stores
    /// the registration and returns the signed receipt; every other answer to the question spends the offer.
    pub fn decide(&mut self, offer: &Id, shown: &Id, yes: bool, now: u64) -> Result<Vec<u8>> {
        let now = self.tick(now);
        // Not `slot()`: an answer that comes after the end must find its offer to refuse it by name.
        let at = self.slots.iter().position(|slot| slot.digest == *offer).ok_or("unknown offer")?;
        if !matches!(self.slots[at].stage, Stage::Asked { .. }) { return Err("nothing was asked"); }
        let slot = self.slots.remove(at);
        let Stage::Asked { commit, nonce, pending, keys, signed_intent } = slot.stage else { unreachable!("checked above") };
        if !yes { return Err("refused by the person"); }
        if pending.digest() != *shown { return Err("the answer is about another object"); }
        if now >= pending.expires { return Err("offer expired"); }
        // Nothing is signed for a view already gone; the compare-and-set below catches a change after this.
        let view = self.registry.view(None);
        if view.state != pending.state || view.declaration != pending.declaration { return Err("the registry changed"); }
        let root = PublicKey { role: Role::Root, public: self.key.public().to_vec() };
        let receipt = Receipt {
            computer: root.id(),
            device: pending.device,
            epoch: self.fresh()?,
            declaration: pending.declaration,
            transcript: pending.transcript,
            link: pending.link,
            request: pending.request,
            decision: pending.decision,
            grants: pending.grants.clone(),
            issued: now,
        };
        if !pending.covers(&receipt) { return Err("receipt differs from what was shown"); }
        let signed = self.key.sign(Body::Receipt(receipt.clone()))?;
        // The key adapter is outside this module: what it returned must be this receipt under this root.
        verify(&signed, &root)?;
        if signed.body != Body::Receipt(receipt.clone()) { return Err("the key signed another document"); }
        let (signed_receipt, digest) = (encode(&signed)?, signed.digest()?);
        let until = now.saturating_add(self.limits.confirm_ttl);
        let registration = Registration { receipt, signed_receipt: signed_receipt.clone(), digest, keys: (*keys).clone(), until };
        // The compare-and-set is the decision point: a signature that lost it is dropped here, never released.
        if let Err(reason) = self.registry.register(&registration, pending.state) {
            // The outcome may be unknown: drop what may have been written (its `until` is the guarantee).
            self.registry.abandon(&digest);
            return Err(reason);
        }
        let decision = keys.decision.is_some();
        let possession = Possession::new(*keys, digest);
        let reveal = digest_of(&signed_intent);
        let registered = Registered { commit, nonce, receipt: signed_receipt.clone(), digest, reveal, possession, decision, stored: None, until };
        self.slots.push(Slot { stage: Stage::Registered(Box::new(registered)), ..slot });
        Ok(signed_receipt)
    }

    /// A repeated reveal of a registered offer (review 587 item 3): the STORED receipt, only for the byte-identical
    /// reveal and only before the registration is active. One atomic step; anything else is refused.
    pub fn again(&mut self, offer: &Id, signed_intent: &[u8], now: u64) -> Result<Vec<u8>> {
        self.sweep(now);
        let wanted = digest_of(signed_intent);
        self.slots.iter().find_map(|slot| match &slot.stage {
            Stage::Registered(r) if slot.digest == *offer && r.stored.is_none() => Some(r),
            _ => None,
        }).filter(|r| r.reveal == wanted).map(|r| r.receipt.clone()).ok_or("no receipt for this reveal")
    }

    /// One signed confirmation of the device; says what the registry now holds.
    pub fn confirm(&mut self, signed: &[u8], now: u64) -> Result<Activation> {
        self.sweep(now);
        let (named, decision) = match decode(signed)?.body {
            Body::PairConfirm { receipt } | Body::RequestKey { receipt } => (receipt, false),
            Body::DecisionKey { receipt } => (receipt, true),
            _ => return Err("not a confirmation"),
        };
        let Some(at) = self.slots.iter().position(|slot| matches!(&slot.stage, Stage::Registered(r) if r.digest == named)) else {
            return self.late_decision(&named, decision, signed, now);
        };
        let Stage::Registered(r) = &mut self.slots[at].stage else { unreachable!("matched above") };
        // Active and waiting for the decision key: nothing else is taken (review 587 item 4).
        if r.stored.is_some() && !decision { return Err("already active"); }
        r.possession.confirm(signed)?;
        let wanted = r.possession.active().then(|| r.possession.decides());
        if wanted.is_some() && wanted != r.stored {
            // Stored first, remembered after: a failed write is retried by the same confirmation again.
            self.registry.confirmed(&r.digest, wanted == Some(true))?;
            r.stored = wanted;
        }
        let stored = r.stored;
        // Nothing more can change: free the slot.
        if stored == Some(true) || (stored == Some(false) && !r.decision) { self.slots.remove(at); }
        Ok(match stored { None => Activation::Waiting, Some(false) => Activation::Active, Some(true) => Activation::Decides })
    }
}

impl<K: RootKey, R: Registry, F: Fresh> Pairings<K, R, F> {
    /// The decision key of an ACTIVE registration whose slot is gone (this process restarted since it was signed):
    /// still taken until the registration's `until`, checked against the key the registry holds (review 587 item 4).
    /// Past `until` the registration stays active without decisions for good, and the feed says so.
    fn late_decision(&mut self, receipt: &Id, decision: bool, signed: &[u8], now: u64) -> Result<Activation> {
        let (registration, stored) = self.registry.held(receipt).ok_or("no such registration")?;
        match stored {
            None => return Err("no such registration"),
            Some(true) => return Err("already decides"),
            Some(false) if !decision => return Err("already active"),
            Some(false) => {}
        }
        let key = registration.keys.decision.as_ref().ok_or("no decision key")?;
        if now >= registration.until { return Err("decision key past its end"); }
        // Only a `DecisionKey` body verifies under a key of role `Decision`.
        check_confirm(receipt, key, signed)?;
        self.registry.confirmed(receipt, true)?;
        Ok(Activation::Decides)
    }
}

/// What a reveal is remembered by.
fn digest_of(signed_intent: &[u8]) -> Id { digest(signed_intent) }
