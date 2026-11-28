// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Admission of one exchange: a signed intent gets a one-use challenge, a proof of that challenge admits the intent
//! once. Pure state over the ports; what an admitted intent then does in the Hub is the caller's.
//!
//! Every refusal is a closed connection to the peer (plan D-G); the reason is for the owner's log and the tests.
//! Keys and rights are taken from the registry at BOTH steps, never from the frame: a revoke or a reduced grant
//! between the challenge and the proof refuses the proof.
use super::ports::{Clock, Entry, Fresh, Registration, Registry, Respond};
use nova_phone::app::{media::MediaIntent, verify, Context, Document, Id, Intent, Payload, Signed};
use std::collections::BTreeMap;

/// Which operations the owner serves. Profile 1 has no decisions; profile «Decisions» (b2-decisions.md, plan R6) adds the
/// person's answers under the registered decision key, and with them the Dispatcher's mode and the task actions
/// (b2-manage.md), which are the person's ordinary word to their work, as on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Profile { decisions: bool }

impl Profile {
    /// Canonical profile 1: Overview, Tasks, Questions, Entries, Watch, Say, Targets, Media; and, as `Talk`, the
    /// computer's voices (b2-voices.md).
    #[cfg(test)]
    pub const ONE: Self = Self { decisions: false };
    /// Profile «Decisions»: profile 1, `Decisions`/`Decide`, the mode and the task actions (the production owner's, plan R6),
    /// the activity of a conversation with the cards' time (b2-activity.md) and a task's voice (b2-companion.md).
    pub const DECISIONS: Self = Self { decisions: true };

    fn serves(self, intent: &Intent) -> bool {
        match intent {
            Intent::Decisions { .. } | Intent::Decide { .. } => self.decisions,
            Intent::Mode { .. } | Intent::SetMode { .. } | Intent::TaskList { .. } | Intent::Archived { .. } | Intent::Archive { .. }
            | Intent::Restore { .. } | Intent::Snooze { .. } | Intent::Stop { .. } | Intent::Rename { .. } => self.decisions,
            // The activity of a conversation and the cards with their time (docs/phone/b2-activity.md).
            Intent::Activity { .. } | Intent::WatchActivity { .. } | Intent::DecisionsAt { .. } => self.decisions,
            // A task's voice, to talk about it by `Talk` (docs/phone/b2-companion.md).
            Intent::Companion { .. } => self.decisions,
            _ => true,
        }
    }
}

/// Finite budgets of unanswered challenges (b2-minimal-contract.md §7).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Outstanding challenges of one registration.
    pub per_registration: usize,
    /// Outstanding challenges of all registrations.
    pub total: usize,
    /// Seconds a challenge may wait for its proof. It bounds an unauthenticated peer's hold on a slot and the age
    /// of a proof, not the duration of the work the intent starts.
    pub challenge_ttl: u64,
}

impl Default for Limits {
    fn default() -> Self { Self { per_registration: 4, total: 64, challenge_ttl: 60 } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Not a well-formed document of the expected purpose.
    Purpose,
    /// No live, freshly known registration of this binding.
    Unregistered,
    /// The signature is not the registered key's in the role of this purpose.
    Signature,
    /// Another declaration, grant revision or channel than the owner's.
    Stale,
    /// The operation is outside the profile, the project outside the grant, or the right is not granted.
    Forbidden,
    /// Too many unanswered challenges.
    Busy,
    /// Unknown, used, expired or altered challenge.
    Challenge,
    /// The response key refused to sign.
    Signer,
}

struct Pending { challenge: Signed, intent: Intent }

/// An intent whose proof was accepted: the caller applies it once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Admitted {
    pub intent: Intent,
    /// The context every answer must carry.
    pub context: Context,
    /// Digest of the accepted proof: what the answer names.
    pub proof: Id,
    /// The registration as it was at the proof.
    pub registration: Registration,
}

pub(crate) struct Admission<R, S, C, F> {
    registry: R,
    signer: S,
    clock: C,
    fresh: F,
    profile: Profile,
    limits: Limits,
    /// This run of the owner: a challenge of another run is unknown.
    boot: Id,
    pending: BTreeMap<Id, Pending>,
}

impl<R: Registry, S: Respond, C: Clock, F: Fresh> Admission<R, S, C, F> {
    pub fn new(registry: R, signer: S, clock: C, mut fresh: F, profile: Profile, limits: Limits) -> Self {
        let boot = fresh.fresh();
        Self { registry, signer, clock, fresh, profile, limits, boot, pending: BTreeMap::new() }
    }

    /// Step 1: a signed intent on the channel whose exporter the owner derived as `channel`.
    pub fn challenge(&mut self, request: &Signed, channel: Id) -> Result<Signed, Refusal> {
        let Payload::Intent(intent) = &request.document.payload else { return Err(Refusal::Purpose) };
        let context = &request.document.context;
        let registration = permitted(&self.registry, self.profile, context, intent)?.registration;
        verify(request, &registration.request).map_err(|_| Refusal::Signature)?;
        if context.channel != channel { return Err(Refusal::Stale); }
        let now = self.clock.now();
        self.pending.retain(|_, p| p.challenge.document.context.deadline > now);
        let own = self.pending.values().filter(|p| p.challenge.document.context.binding == context.binding).count();
        if own >= self.limits.per_registration || self.pending.len() >= self.limits.total { return Err(Refusal::Busy); }
        let mut context = context.clone();
        context.boot = self.boot;
        context.server_nonce = self.fresh.fresh();
        context.challenge = self.fresh.fresh();
        context.deadline = now + self.limits.challenge_ttl;
        let digest = request.digest().map_err(|_| Refusal::Purpose)?;
        let challenge = self.signer.sign(Document { context, payload: Payload::Challenge { intent: digest } }).map_err(|_| Refusal::Signer)?;
        self.pending.insert(challenge.document.context.challenge, Pending { challenge: challenge.clone(), intent: intent.clone() });
        Ok(challenge)
    }

    /// Step 2: the proof of a challenge. Consumes the challenge whatever the outcome of the checks after it is
    /// found: a challenge is never answered twice.
    pub fn prove(&mut self, proof: &Signed, channel: Id) -> Result<Admitted, Refusal> {
        let context = &proof.document.context;
        let pending = self.pending.remove(&context.challenge).ok_or(Refusal::Challenge)?;
        let asked = &pending.challenge.document.context;
        let digest = pending.challenge.digest().map_err(|_| Refusal::Challenge)?;
        if context != asked || context.channel != channel || self.clock.now() >= asked.deadline { return Err(Refusal::Challenge); }
        let registration = permitted(&self.registry, self.profile, context, &pending.intent)?.registration;
        // The purpose of the proof is fixed by the intent: a decision only by the decision key, anything else by the
        // request key. A request-key proof of a decision, or a decision key's proof of anything else, is no proof, with
        // one exception kept for the phones of contract 052103264 (b2-manage.md §3): they prove a mode switch and an
        // archive by the decision key over the intent itself (`ActionProof`), and that proof is still taken for exactly
        // these two, for exactly this intent. It adds nothing: the rights are the intent's whichever key proves it.
        let key = match (&pending.intent, &proof.document.payload) {
            (Intent::Decide { card, answer, .. }, Payload::DecisionProof { challenge, card: named, answer: chosen }) => {
                let expected = answer.digest(card).map_err(|_| Refusal::Purpose)?;
                if *challenge != digest || named != card || *chosen != expected { return Err(Refusal::Challenge); }
                registration.decision.as_ref().ok_or(Refusal::Forbidden)?
            }
            (Intent::Decide { .. }, _) | (_, Payload::DecisionProof { .. }) => return Err(Refusal::Purpose),
            (intent, Payload::ActionProof { challenge, action }) if intent.approved() => {
                if *challenge != digest || Ok(*action) != intent.action() { return Err(Refusal::Challenge); }
                registration.decision.as_ref().ok_or(Refusal::Forbidden)?
            }
            (_, Payload::ActionProof { .. }) => return Err(Refusal::Purpose),
            (_, Payload::Proof { challenge }) => {
                if *challenge != digest { return Err(Refusal::Challenge); }
                &registration.request
            }
            _ => return Err(Refusal::Purpose),
        };
        verify(proof, key).map_err(|_| Refusal::Signature)?;
        let proof = proof.digest().map_err(|_| Refusal::Purpose)?;
        Ok(Admitted { intent: pending.intent, context: context.clone(), proof, registration })
    }

    /// Unanswered challenges, for budgets and tests.
    #[cfg(test)]
    pub fn outstanding(&self) -> usize { self.pending.len() }
}

impl<R, S, C, F> super::cutoff::Forget for Admission<R, S, C, F> {
    /// Drops the unanswered challenges the cut names: their proofs then find no challenge.
    fn forget(&mut self, cut: &super::feed::Cut) {
        self.pending.retain(|_, p| !cut.covers(&p.challenge.document.context.binding));
    }
}

/// The registration and its rights for `intent` in `context`, as the registry states them NOW, from one reading:
/// shared by admission (both steps) and by the release guard of an admitted intent (`guard.rs`).
pub(crate) fn permitted(registry: &impl Registry, profile: Profile, context: &Context, intent: &Intent) -> Result<Entry, Refusal> {
    let Entry { registration, declaration, revision } = registry.entry(&context.binding).ok_or(Refusal::Unregistered)?;
    if declaration != context.declaration || context.grant != registration.grant { return Err(Refusal::Stale); }
    let project = intent.project().is_none_or(|p| registration.projects.iter().any(|g| g == p));
    let right = match intent {
        // A task's voice is made to be talked to: the right of `Talk`.
        Intent::Say { .. } | Intent::Talk { .. } | Intent::Companion { .. } => registration.say,
        // The voices are for a talk's replies and a reply read aloud, both `Talk`'s: its right.
        Intent::Voices => registration.say,
        Intent::Media(MediaIntent::Prepare { .. } | MediaIntent::Append { .. } | MediaIntent::Finish { .. } | MediaIntent::Cancel { .. }
            | MediaIntent::SayWith { .. }) => registration.say,
        // Capture v1 shows the screen itself: a device that may speak to the Dispatcher could already ask it for a
        // picture in words, so the same right covers asking the computer directly; a reading device gets none.
        Intent::Media(MediaIntent::Sources { .. } | MediaIntent::Capture { .. }) => registration.say,
        // File links v1: which spans are links only repeats the conversation a reading device reads (the default);
        // opening one gives a file's bytes — what a device that may speak could ask the agent to show in words.
        Intent::Media(MediaIntent::Open { .. }) => registration.say,
        // Places v1: which spans lead somewhere repeats the conversation, as `Links`; looking into a folder, opening a
        // file in it and asking a site of the computer go further than the words — the right to speak, as `Open`.
        Intent::Media(MediaIntent::Listing { .. } | MediaIntent::OpenBelow { .. } | MediaIntent::Fetch { .. }) => registration.say,
        Intent::Decisions { .. } | Intent::Decide { .. } | Intent::DecisionsAt { .. } => registration.decide && registration.decision.is_some(),
        // The Dispatcher's mode and the task menu are the person's ordinary word to their work, as a message is: the
        // right to write. The desktop switches the mode and archives a task with one click and asks nothing more, so
        // the phone asks nothing more either (b2-manage.md §3).
        Intent::SetMode { .. } | Intent::Archive { .. } | Intent::Restore { .. } | Intent::Snooze { .. } | Intent::Stop { .. }
            | Intent::Rename { .. } => registration.say,
        _ => true,
    };
    if !profile.serves(intent) || !project || !right { return Err(Refusal::Forbidden); }
    Ok(Entry { registration, declaration, revision })
}

#[cfg(test)]
#[path = "admission_tests.rs"]
mod tests;
