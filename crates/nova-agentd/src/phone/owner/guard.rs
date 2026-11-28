// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The release guard of an admitted intent (plan H2): run in the same Hub actor turn that applies the intent or
//! releases its answer, it checks AGAIN, against the registry now and the Hub now, what admission checked earlier —
//! registration live under the same request key, declaration and grant revision unchanged, project and right still
//! granted, profile — and, for an intent addressed to a session, that the session is the incarnation the phone named
//! and still a member of the named project. Ported from the test owner (`d1_fixture/gateway.rs`, `guard_then`).
use super::admission::{permitted, Admitted, Profile, Refusal};
use super::{gate::Release, ports::Registry};
use nova_phone::app::{Id, Intent, Target};

/// What the Hub knows of a session at this actor turn.
pub(crate) trait Sessions {
    /// The session's creation stamp, if it exists.
    fn created(&self, session: u64) -> Option<i64>;
    /// Whether the session belongs to `project` now.
    fn member(&self, project: &str, session: u64) -> bool;
}

/// The owner's name of one session's incarnation (what `Targets` handed the phone): a recreated session with the same
/// number is another incarnation.
pub(crate) trait Incarnations {
    fn incarnation(&self, session: u64, created: i64) -> Id;
}

/// A `Release` only if `admitted` may still take effect now, from ONE reading of the registry. The release holds
/// until the view cuts the binding: every effect goes through `Gate::send` with it. Every refusal closes the peer's
/// connection (D-G).
pub(crate) fn release(registry: &impl Registry, profile: Profile, sessions: &impl Sessions, incarnations: &impl Incarnations,
    admitted: &Admitted) -> Result<Release, Refusal> {
    let entry = permitted(registry, profile, &admitted.context, &admitted.intent)?;
    if entry.registration.request != admitted.registration.request { return Err(Refusal::Stale); }
    if let Some(t) = open(&admitted.intent) { target(sessions, incarnations, t)?; }
    Ok(Release::new(entry.registration.binding, entry.revision))
}

/// The session `intent` needs open at every release. An archive closes its session and a restore opens one that is
/// closed: their consumers check the session in their own turns (`run/task_action.rs`), so that a repeat of an
/// archive done is answered from the ledger rather than refused.
fn open(intent: &Intent) -> Option<&Target> {
    match intent { Intent::Archive { .. } | Intent::Restore { .. } => None, other => other.target() }
}

/// The Hub half of the guard: the session is the incarnation the phone named and a member of the named project now.
/// Shared with the test owner's gateway, whose actor-turn tests run it.
pub(crate) fn target(sessions: &impl Sessions, incarnations: &impl Incarnations, target: &Target) -> Result<(), Refusal> {
    let created = sessions.created(target.session).ok_or(Refusal::Forbidden)?;
    if incarnations.incarnation(target.session, created) != target.incarnation { return Err(Refusal::Stale); }
    if !sessions.member(&target.project, target.session) { return Err(Refusal::Forbidden); }
    Ok(())
}

/// The actual Hub at its actor turn.
impl Sessions for crate::hub::Hub {
    fn created(&self, session: u64) -> Option<i64> { self.phone_created(session) }
    fn member(&self, project: &str, session: u64) -> bool { self.phone_member(project, session) }
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
