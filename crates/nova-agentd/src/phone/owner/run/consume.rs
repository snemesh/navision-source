// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The Hub half of an admitted intent, each in ONE turn of the real Hub actor: the production `guard::release`
//! re-checks registry, profile, project and the session's incarnation there, and the consumer's call is the effect of
//! `Gate::send` under that release — so a revoke the feed applies lands strictly before (refused) or after (the cut
//! then ends what follows). Effects do not block and never re-enter the gate (review 582 contract): a projection, a
//! snapshot lookup, or the Hub's own `phone` request, whose answer goes to a channel. The answers themselves are the
//! D1 consumers' (projection, bounded capture, signed cursors, Targets); only admission, release and sending are new.
use super::{client_id, End, Owner};
use crate::{actor::Msg, hub::Hub, phone::serve::{activity::{Projection, Seen}, cursor::{self, Captured, Snapshot, MAX_ITEMS, SNAPSHOT_TTL},
    hub::{drain, durable}},
    phone::owner::{admission::Admitted, delivery::Reservation, gate::Release, guard, ports::Clock}, server::Client};
use nova_agent::{follow::Follow, wire::{Message, Request}};
use nova_phone::app::{Addressed, Intent, Outcome, Page, PageInfo, Payload, ResultBody, Target, TaskRow};
use std::{sync::mpsc, time::Instant};

pub(super) fn failed(e: impl std::fmt::Display) -> End { End::Failed(e.to_string()) }

/// One actor turn: the release guard, then `effect` under the gate with that release.
pub(super) fn turn<T: Send + 'static>(owner: &Owner, admitted: &Admitted, effect: impl FnOnce(&mut Hub) -> T + Send + 'static)
    -> Result<(Release, T), End> {
    let (view, gate, incarnation, profile, admitted) =
        (owner.view.clone(), owner.gate.clone(), owner.incarnation.clone(), owner.profile, admitted.clone());
    let (tx, rx) = mpsc::channel();
    owner.hub.send(Msg::PhoneTurn(Box::new(move |hub| {
        let released = guard::release(&view, profile, &*hub, &incarnation, &admitted).map_err(End::Refused);
        let _ = tx.send(released.and_then(|release| gate.send(&release, || effect(hub)).map(|t| (release, t)).map_err(|_| End::Cut)));
    }))).map_err(failed)?;
    rx.recv().map_err(failed)?
}

/// Hub Attach of `target` from `after` for `client` in the release turn: the replay is queued on the client before the
/// Attached answer. Used by Watch (its stream) and Entries (one capture).
pub(super) fn attach(owner: &Owner, admitted: &Admitted, client: &Client, target: &Target, after: u64) -> Result<(Release, u64), End> {
    attach_seen(owner, admitted, client, target, after).map(|(release, last_seq, _)| (release, last_seq))
}

/// [`attach`], and the approvals pending when it attached: what the activity projection needs to tell an approval of
/// the replay that still waits from one settled (docs/phone/b2-activity.md).
pub(super) fn attach_seen(owner: &Owner, admitted: &Admitted, client: &Client, target: &Target, after: u64)
    -> Result<(Release, u64, Vec<String>), End> {
    let (reply, rx) = mpsc::channel();
    let (client, project, req) = (client.clone(), target.project.clone(), Request::Attach { id: target.session, after });
    let (release, ()) = turn(owner, admitted, move |hub| hub.phone(&client, &project, req, reply, Instant::now()))?;
    match rx.recv().map_err(failed)? {
        Message::Attached { last_seq, pending, .. } => Ok((release, last_seq, pending)),
        other => Err(failed(format!("{other:?}"))),
    }
}

/// The answer of a non-stream intent and the release it was made under.
pub(super) fn answer(owner: &Owner, admitted: &Admitted, client: &Client) -> Result<(Release, Payload, &'static str), End> {
    let proof = admitted.proof;
    match &admitted.intent {
        Intent::Overview { page } | Intent::Tasks { page, .. } | Intent::Questions { page, .. } | Intent::Entries { page, .. }
        | Intent::Decisions { page, .. } | Intent::TaskList { page, .. } | Intent::Activity { page, .. } | Intent::DecisionsAt { page, .. } => {
            let (release, body) = match &page.cursor {
                None => first(owner, admitted, client, page)?,
                Some(bytes) => continuation(owner, admitted, bytes, page.limit)?,
            };
            Ok((release, Payload::Result { proof, body }, "read"))
        }
        Intent::Targets { project } => targets(owner, admitted, project).map(|(r, body)| (r, Payload::Result { proof, body }, "targets")),
        Intent::Say { .. } => say(owner, admitted, client).map(|(r, p)| (r, p, "say")),
        Intent::Decide { .. } => super::decide::decide(owner, admitted).map(|(r, p)| (r, p, "decide")),
        Intent::Mode { .. } => super::mode::read(owner, admitted).map(|(r, body)| (r, Payload::Result { proof, body }, "mode")),
        Intent::SetMode { .. } => super::mode::set(owner, admitted).map(|(r, p)| (r, p, "set-mode")),
        Intent::Companion { .. } => super::companion::companion(owner, admitted).map(|(r, body)| (r, Payload::Result { proof, body }, "companion")),
        Intent::Voices => super::voices::voices(owner, admitted).map(|(r, body)| (r, Payload::Result { proof, body }, "voices")),
        Intent::Archived { .. } => super::task_action::archived(owner, admitted).map(|(r, body)| (r, Payload::Result { proof, body }, "archived")),
        Intent::Archive { .. } | Intent::Restore { .. } | Intent::Snooze { .. } | Intent::Stop { .. } | Intent::Rename { .. } => {
            super::task_action::act(owner, admitted, client).map(|(r, p)| (r, p, "task"))
        }
        Intent::Media(_) => match &owner.media {
            Some(store) => super::media::media(owner, admitted, store).map(|(r, p)| (r, p, "media")),
            None => Err(failed("no media store")),
        },
        _ => Err(failed("not served by this profile")),
    }
}

/// Overview/Tasks/Questions projected in the release turn; Entries captured from one Attach. A result larger than the
/// page is retained, bounded, for its signed cursor (the D1 snapshots).
fn first(owner: &Owner, admitted: &Admitted, client: &Client, page: &Page) -> Result<(Release, ResultBody), End> {
    let intent = &admitted.intent;
    let (release, items) = match intent {
        Intent::Entries { target, after, .. } => entries(owner, admitted, target, *after, false)?,
        Intent::Activity { target, after, .. } => entries(owner, admitted, target, *after, true)?,
        _ => {
            let (client, asked, granted, incarnation) = (client.clone(), intent.clone(), admitted.registration.projects.clone(), owner.incarnation.clone());
            let (release, items) = turn(owner, admitted, move |hub| project(hub, &client, &asked, &granted, &incarnation))?;
            (release, items?)
        }
    };
    if items.len() > MAX_ITEMS { return Err(failed("snapshot budget; no silent truncation")); }
    let (limit, scope) = (usize::from(page.limit), intent.project().map(String::from));
    if items.len() <= limit {
        return Ok((release, items.body(scope.as_deref(), PageInfo { snapshot: fresh(), next: None, complete: true })));
    }
    let context = &admitted.context;
    let now = owner.clock.now();
    let snapshot = Snapshot { operation: cursor::kind(intent).ok_or_else(|| failed("not a read"))?, scope: intent.scope(),
        selection: intent.selection().map_err(failed)?, grant: context.grant, boot: context.boot, expires: now + SNAPSHOT_TTL, items: items.clone() };
    let id = owner.snapshots.lock().map_err(failed)?.retain(now, snapshot.clone());
    let next = cursor::token(&owner.key, context.declaration, &context.binding, &snapshot, id, limit as u32).map_err(failed)?;
    Ok((release, items.slice(0, limit).body(scope.as_deref(), PageInfo { snapshot: id, next: Some(next), complete: false })))
}

fn fresh() -> nova_phone::app::Id { use crate::phone::owner::ports::Fresh; super::Random.fresh() }

/// The first-page projection of a read, in the actor turn (the D1 projection, the granted projects of the registration).
fn project(hub: &mut Hub, client: &Client, intent: &Intent, granted: &[String], incarnation: &super::Incarnation) -> Result<Captured, End> {
    let list = |project: &str, request| hub.phone_list(client, project, request).map_err(|e| failed(format!("{e:?}")));
    match intent {
        Intent::Overview { .. } => {
            let mut projects = hub.phone_overview(granted);
            projects.sort_by(|a, b| a.id.cmp(&b.id));
            for p in &mut projects { p.sessions.sort_by_key(|s| s.id); }
            Ok(Captured::Projects(projects))
        }
        Intent::Tasks { project, .. } => match list(project, Request::List)? {
            nova_phone::Body::Tasks { mut tasks, .. } => { tasks.sort_by_key(|t| t.id); Ok(Captured::Tasks(tasks)) }
            _ => Err(failed("Tasks projection")),
        },
        Intent::Questions { project, .. } => match list(project, Request::Decisions)? {
            nova_phone::Body::Questions { questions, .. } => Ok(Captured::Questions(questions)),
            _ => Err(failed("Questions projection")),
        },
        Intent::Decisions { project, .. } => {
            Ok(Captured::Cards(hub.phone_cards(project).iter().map(|c| super::decide::card(c, project, incarnation)).collect()))
        }
        // The same cards, each with the time of its approval's journal entry (docs/phone/b2-activity.md): a card whose
        // entry the journal in memory no longer holds says 0, «not known».
        Intent::DecisionsAt { project, .. } => Ok(Captured::Dated(hub.phone_cards(project).iter().map(|c| nova_phone::app::Dated {
            card: super::decide::card(c, project, incarnation), at: hub.phone_asked_at(c.session, c.revision).unwrap_or(0).max(0) }).collect())),
        // The task list with its snoozes (b2-manage.md): the rows of Tasks, in the same order.
        Intent::TaskList { project, .. } => {
            let mut rows = hub.phone_rows(client, project).map_err(|e| failed(format!("{e:?}")))?;
            rows.sort_by_key(|(t, _)| t.id);
            Ok(Captured::Rows(rows.into_iter().map(|(task, until)| TaskRow { task, snoozed: until.and_then(|u| u64::try_from(u).ok()).filter(|u| *u > 0) })
                .collect()))
        }
        _ => Err(failed("not a projection")),
    }
}

/// One Entries capture: Attach in the release turn, the replay drained (D1's bound), then Detach. `activity`: projected
/// with activity (`Intent::Activity`), else text only.
fn entries(owner: &Owner, admitted: &Admitted, target: &Target, after: u64, activity: bool) -> Result<(Release, Captured), End> {
    let (tx, events) = mpsc::sync_channel(crate::server::QUEUE);
    let mut reader = Client::new(client_id(), tx, None);
    reader.snapshots = true;
    let (release, last_seq, pending) = attach_seen(owner, admitted, &reader, target, after)?;
    let projection = if activity { Projection::Activity(Seen::new(pending, last_seq)) } else { Projection::Text };
    let captured = drain(&events, &reader, target, after, last_seq, &projection);
    let (reply, rx) = mpsc::channel();
    owner.hub.send(Msg::Request { client: reader, req: Request::Detach { id: target.session }, reply }).map_err(failed)?;
    rx.recv().map_err(failed)?;
    Ok((release, captured))
}

/// A signed cursor → a page of the retained capture. Lookup and the current membership of every released item are
/// checked in the release turn; a stale capture is a signed resync error, as in D1.
fn continuation(owner: &Owner, admitted: &Admitted, bytes: &[u8], limit: u16) -> Result<(Release, ResultBody), End> {
    let intent = &admitted.intent;
    let token = cursor::verify_token(&owner.public, bytes, &admitted.context.binding, intent).map_err(failed)?;
    let (snapshot, scope) = (token.cursor.snapshot, intent.project().map(String::from));
    let (snapshots, clock, live, within) = (owner.snapshots.clone(), owner.clock.clone(), (admitted.context.grant, admitted.context.boot), scope.clone());
    let (release, found) = turn(owner, admitted, move |hub| {
        let snapshots = snapshots.lock().map_err(|_| cursor::Stale::Lost)?;
        let (items, next) = snapshots.page(clock.now(), &token, live, limit)?;
        if !items.still_member(hub, within.as_deref()) { return Err(cursor::Stale::Moved); }
        snapshots.get(&snapshot).cloned().map(|s| (items, next, s)).ok_or(cursor::Stale::Lost)
    })?;
    let body = match found {
        Err(_) => ResultBody::Error(nova_phone::ErrorCode::Unavailable),
        Ok((items, next, captured)) => {
            let (declaration, binding) = (admitted.context.declaration, &admitted.context.binding);
            let next = next.map(|n| cursor::token(&owner.key, declaration, binding, &captured, snapshot, n)).transpose().map_err(failed)?;
            items.body(scope.as_deref(), PageInfo { snapshot, complete: next.is_none(), next })
        }
    };
    Ok((release, body))
}

/// The addressable sessions of a granted project with the incarnation the guard will check later.
fn targets(owner: &Owner, admitted: &Admitted, project: &str) -> Result<(Release, ResultBody), End> {
    let asked = project.to_string();
    let (release, sessions) = turn(owner, admitted, move |hub| hub.phone_overview(std::slice::from_ref(&asked)).into_iter()
        .flat_map(|p| p.sessions).map(|s| (s.id, s.dispatcher, hub.phone_created(s.id))).collect::<Vec<_>>())?;
    use crate::phone::owner::guard::Incarnations;
    let mut targets: Vec<_> = sessions.into_iter().filter_map(|(id, dispatcher, created)| created.map(|c| Addressed { dispatcher,
        target: Target { session: id, project: project.into(), incarnation: owner.incarnation.incarnation(id, c) } })).collect();
    targets.sort_by_key(|a| a.target.session);
    if targets.len() > 128 { return Err(failed("Targets budget; no silent truncation")); }
    Ok((release, ResultBody::Targets { project: project.into(), targets }))
}

/// Say through the production ledger: the release is checked first (a refused Say spends no message id), the row is
/// reserved durably BEFORE the Hub is asked, the Hub's call is the gated effect, and the row is accepted only after the
/// Hub's durable admission. A repeat answers from the row and never reaches the Hub again.
fn say(owner: &Owner, admitted: &Admitted, client: &Client) -> Result<(Release, Payload), End> {
    let Intent::Say { target, text, message } = &admitted.intent else { return Err(failed("not Say")) };
    let binding = &admitted.registration.binding;
    let (checked, ()) = turn(owner, admitted, |_| ())?;
    let reservation = owner.ledger.lock().map_err(failed)?.reserve(&admitted.intent, binding).map_err(failed)?;
    let (release, outcome) = match reservation {
        Reservation::Known(outcome) => (checked, outcome),
        Reservation::New => {
            let delivery = super::media::delivery(binding, message);
            let mut sender = client.clone();
            sender.delivery = Some(delivery.clone());
            let (reply, rx) = mpsc::channel();
            let req = Request::Say { id: target.session, text: text.clone(), attachments: vec![], follow: Follow::Queue, aside: None, reaction: None,
                heard: false };
            let project = target.project.clone();
            let (release, ()) = turn(owner, admitted, move |hub| hub.phone(&sender, &project, req, reply, Instant::now()))?;
            let taken = !matches!(rx.recv(), Ok(Message::Error { .. }) | Err(_));
            let outcome = if taken && durable(&owner.hub, &owner.journals, target, &delivery).map_err(failed)? {
                owner.ledger.lock().map_err(failed)?.accept(&admitted.intent, binding).map_err(failed)?;
                Outcome::Accepted
            } else { Outcome::Uncertain };
            (release, outcome)
        }
    };
    Ok((release, Payload::Receipt { proof: admitted.proof, delivery: admitted.intent.delivery_digest(binding).map_err(failed)?, outcome }))
}

