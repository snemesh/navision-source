// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Task actions from the phone (docs/phone/b2-manage.md §3): the desktop task menu's archive, restore, snooze, stop and
//! rename of a task of the target's project, and the archive read «Вернуть» picks from. Each action: the task is
//! checked in a Hub actor turn under the release guard (no effect), a repeat answers from the ledger, the delivery is
//! reserved durably, the action is checked again and made in ONE turn through the Hub's narrow `phone_task` /
//! `phone_restore` (the user's door, the window's own requests), and accepted once the store holds what it changed.
//! An archive of a tree at work without `with_work` reserves nothing and answers who works (`ResultBody::AtWork`).
//! Outcomes: `Accepted`; `Conflict` — gone, archived or brought back elsewhere, or the consumer refused it unapplied;
//! `Uncertain` — its fate is unknown. A task of another project, or no task at all, is a signed `Forbidden`.
use super::{consume::{failed, turn}, End, Owner};
use crate::{hub::phone_manage::TaskAct, journal::Meta, phone::{owner::{admission::Admitted, delivery::Reservation, gate::Release,
    guard::{self, Incarnations}}, serve::hub::persisted}, server::Client};
use nova_agent::{at_work::Why, wire::{Message, SessionInfo}};
use nova_phone::{app::{ArchivedTask, Intent, Outcome, Payload, ResultBody, Target, WorkReason, Working, MAX_TITLE}, ErrorCode};
use std::{sync::mpsc, time::Instant};

/// What the phone is shown of a title: at most `MAX_TITLE` bytes, cut on a character.
fn shown(title: &str) -> String {
    let mut end = title.len().min(MAX_TITLE);
    while !title.is_char_boundary(end) { end -= 1; }
    title[..end].to_string()
}

fn working(w: nova_agent::at_work::Working) -> Working {
    let why = match w.why {
        Why::Waits => WorkReason::Waits, Why::Repeats => WorkReason::Repeats, Why::Resumes => WorkReason::Resumes, Why::Turn => WorkReason::Turn,
    };
    Working { session: w.id, title: shown(&w.title), why }
}

fn at_work(target: &Target, going: usize, who: Vec<nova_agent::at_work::Working>) -> ResultBody {
    ResultBody::AtWork { target: target.clone(), going: u32::try_from(going).unwrap_or(u32::MAX), working: who.into_iter().take(128).map(working).collect() }
}

/// The answers of one admitted action: its receipt, or a signed body.
struct Answers<'a> { admitted: &'a Admitted }
impl Answers<'_> {
    fn receipt(&self, release: Release, outcome: Outcome) -> Result<(Release, Payload), End> {
        let delivery = self.admitted.intent.delivery_digest(&self.admitted.registration.binding).map_err(failed)?;
        Ok((release, Payload::Receipt { proof: self.admitted.proof, delivery, outcome }))
    }
    fn body(&self, release: Release, body: ResultBody) -> Result<(Release, Payload), End> {
        Ok((release, Payload::Result { proof: self.admitted.proof, body }))
    }
}

/// The ledger's earlier outcome of this very intent, if any.
fn known(owner: &Owner, admitted: &Admitted) -> Result<Option<Outcome>, End> {
    owner.ledger.lock().map_err(failed)?.status(&admitted.intent, &admitted.registration.binding).map_err(failed)
}
fn reserve(owner: &Owner, admitted: &Admitted) -> Result<Reservation, End> {
    owner.ledger.lock().map_err(failed)?.reserve(&admitted.intent, &admitted.registration.binding).map_err(failed)
}
/// Accepted once `holds` is true of the stored description, else unknown.
fn settle(owner: &Owner, admitted: &Admitted, session: u64, holds: impl FnOnce(&Meta) -> bool + Send + 'static) -> Result<Outcome, End> {
    match persisted(&owner.hub, &owner.journals, session, holds) {
        Ok(true) => {
            owner.ledger.lock().map_err(failed)?.accept(&admitted.intent, &admitted.registration.binding).map_err(failed)?;
            Ok(Outcome::Accepted)
        }
        other => { tracing::warn!(session, ?other, "phone: a task action done, not seen stored"); Ok(Outcome::Uncertain) }
    }
}

/// What the store holds once `act` is done to session `id`.
fn done(act: &TaskAct) -> Box<dyn FnOnce(&Meta) -> bool + Send> {
    match act.clone() {
        TaskAct::Archive { .. } => Box::new(|m| m.closed),
        TaskAct::Snooze { until } => Box::new(move |m| !m.closed && m.info.snoozed == until),
        // The window's own rename collapses the spaces.
        TaskAct::Rename { title } => Box::new(move |m| !m.closed && m.info.title == title.split_whitespace().collect::<Vec<_>>().join(" ")),
        // A stop changes nothing stored: the store has written what came before it.
        TaskAct::Stop => Box::new(|_| true),
    }
}

/// An archive, a snooze, a stop or a rename of an open task.
pub(super) fn act(owner: &Owner, admitted: &Admitted, client: &Client) -> Result<(Release, Payload), End> {
    let answers = Answers { admitted };
    let (target, act) = match &admitted.intent {
        Intent::Archive { target, with_work, .. } => (target, TaskAct::Archive { with_work: *with_work }),
        Intent::Snooze { target, until, .. } => match until.map(i64::try_from).transpose() {
            Ok(until) => (target, TaskAct::Snooze { until }),
            Err(_) => { let (checked, ()) = turn(owner, admitted, |_| ())?; return answers.body(checked, ResultBody::Error(ErrorCode::InvalidRequest)) }
        },
        Intent::Stop { target, .. } => (target, TaskAct::Stop),
        Intent::Rename { target, title, .. } => (target, TaskAct::Rename { title: title.clone() }),
        Intent::Restore { .. } => return restore(owner, admitted, client),
        _ => return Err(failed("not a task action")),
    };
    // 1. The task as the phone named it, and who works in its tree (no effect yet). An archive's session is checked
    // here as the guard checks the others' (`guard::target`): once archived it is gone, and its repeat is answered from
    // the ledger below; one that is there under another incarnation or in another project is refused as the guard would.
    let (t, incarnation, archive) = (target.clone(), owner.incarnation.clone(), matches!(act, TaskAct::Archive { .. }));
    let (checked, (named, there, task, work)) = turn(owner, admitted, move |hub| {
        let named = guard::target(&*hub, &incarnation, &t);
        let task = named.is_ok() && hub.phone_task_of(&t.project, t.session);
        (named, hub.phone_created(t.session).is_some(), task, archive.then(|| hub.phone_at_work(t.session)).flatten())
    })?;
    if let Some(outcome) = known(owner, admitted)? { return answers.receipt(checked, outcome); }
    match named {
        Err(refusal) if there => return Err(End::Refused(refusal)),
        // Gone: archived elsewhere (or erased) since the phone read it.
        Err(_) => return answers.receipt(checked, Outcome::Conflict),
        Ok(()) if !task => return answers.body(checked, ResultBody::Error(ErrorCode::Forbidden)),
        Ok(()) => {}
    }
    if let (Some((going, who)), TaskAct::Archive { with_work: false }) = (work, &act) { return answers.body(checked, at_work(target, going, who)); }
    // 2. Reserved durably before anything is done.
    if let Reservation::Known(outcome) = reserve(owner, admitted)? { return answers.receipt(checked, outcome); }
    // 3. Checked again and done in one turn, by the user's door.
    let (reply, rx) = mpsc::channel();
    let (t, incarnation, client, holds) = (target.clone(), owner.incarnation.clone(), client.clone(), done(&act));
    let (release, ()) = turn(owner, admitted, move |hub| match guard::target(&*hub, &incarnation, &t) {
        Ok(()) => hub.phone_task(&client, &t.project, t.session, act, reply, Instant::now()),
        Err(_) => { let _ = reply.send(Message::Error { message: "phone: the task changed".into() }); }
    })?;
    let outcome = match rx.recv() {
        Ok(Message::Ok | Message::Kept { .. }) => settle(owner, admitted, target.session, holds)?,
        // Its tree went to work since it was checked: nothing archived, and its id is free for the archive with the work.
        Ok(Message::AtWork { going, working: who, .. }) => {
            owner.ledger.lock().map_err(failed)?.release(&admitted.intent, &admitted.registration.binding).map_err(failed)?;
            return answers.body(release, at_work(target, going, who));
        }
        Ok(Message::Error { message }) => { tracing::info!(session = target.session, message, "phone: task action not done"); Outcome::Conflict }
        other => { tracing::warn!(session = target.session, ?other, "phone: task action, no answer"); Outcome::Uncertain }
    };
    answers.receipt(release, outcome)
}

/// The phone's name of an archived task: the incarnation of its closed description, as `Targets` names an open one.
fn archived_target(owner: &Owner, project: &str, info: &SessionInfo) -> Target {
    Target { project: project.into(), session: info.id, incarnation: owner.incarnation.incarnation(info.id, info.created) }
}

/// «Вернуть» an archived task of the target's project.
fn restore(owner: &Owner, admitted: &Admitted, client: &Client) -> Result<(Release, Payload), End> {
    let answers = Answers { admitted };
    let Intent::Restore { target, .. } = &admitted.intent else { return Err(failed("not Restore")) };
    // 1. Its closed description, read on the store's thread, and whether it is this project's archived task.
    let (tx, rx) = mpsc::channel();
    let id = target.session;
    let (_, ()) = turn(owner, admitted, move |hub| hub.phone_closed_one(id, tx))?;
    let closed = rx.recv().map_err(failed)?.filter(|info| archived_target(owner, &target.project, info) == *target);
    let (project, seen) = (target.project.clone(), closed.clone());
    let (checked, restorable) = turn(owner, admitted, move |hub| seen.is_some_and(|info| hub.phone_restorable(&project, &info)))?;
    if let Some(outcome) = known(owner, admitted)? { return answers.receipt(checked, outcome); }
    // Not in the archive as named (back already, erased, or another incarnation): nothing to do.
    let Some(info) = closed else { return answers.receipt(checked, Outcome::Conflict) };
    if !restorable { return answers.body(checked, ResultBody::Error(ErrorCode::Forbidden)); }
    // 2. Reserved, then 3. checked again and brought back by the user's door.
    if let Reservation::Known(outcome) = reserve(owner, admitted)? { return answers.receipt(checked, outcome); }
    let (reply, rx) = mpsc::channel();
    let (project, client) = (target.project.clone(), client.clone());
    let (release, ()) = turn(owner, admitted, move |hub| hub.phone_restore(&client, &project, &info, reply, Instant::now()))?;
    let outcome = match rx.recv() {
        Ok(Message::Ok) => settle(owner, admitted, id, |m| !m.closed)?,
        Ok(Message::Error { message }) => { tracing::info!(session = id, message, "phone: task not brought back"); Outcome::Conflict }
        other => { tracing::warn!(session = id, ?other, "phone: restore, no answer"); Outcome::Uncertain }
    };
    answers.receipt(release, outcome)
}

/// `Intent::Archived`: the archived tasks of a project, the latest first.
pub(super) fn archived(owner: &Owner, admitted: &Admitted) -> Result<(Release, ResultBody), End> {
    let Intent::Archived { project } = &admitted.intent else { return Err(failed("not Archived")) };
    let (tx, rx) = mpsc::channel();
    let (_, ()) = turn(owner, admitted, move |hub| hub.phone_closed(tx))?;
    let closed = rx.recv().map_err(failed)?;
    let asked = project.clone();
    let (release, mine) = turn(owner, admitted, move |hub| hub.phone_archived(&asked, closed))?;
    let mut tasks: Vec<_> = mine.into_iter().map(|(info, at)| ArchivedTask { target: archived_target(owner, project, &info), title: shown(&info.title),
        closed_at: u64::try_from(at).unwrap_or(0).max(1) }).collect();
    tasks.sort_by_key(|t| (std::cmp::Reverse(t.closed_at), t.target.session));
    Ok((release, ResultBody::Archived { project: project.clone(), tasks }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_cut_on_a_character_and_every_reason_has_its_tag() {
        let long = "ж".repeat(MAX_TITLE);
        assert!(shown(&long).len() <= MAX_TITLE && long.starts_with(&shown(&long)) && !shown(&long).is_empty());
        assert_eq!(shown("Сборка"), "Сборка");
        let reasons =
            [(Why::Waits, WorkReason::Waits), (Why::Repeats, WorkReason::Repeats), (Why::Resumes, WorkReason::Resumes), (Why::Turn, WorkReason::Turn)];
        for (why, tag) in reasons {
            assert_eq!(working(nova_agent::at_work::Working { id: 3, title: "t".into(), why }).why, tag);
        }
    }
}
