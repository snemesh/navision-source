// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Signed paged reads (Overview, Tasks, Questions, Entries): the first page comes from the actual Hub projection
//! in the proof's actor turn; continuations come only from a retained bounded capture, re-gated at release.
use super::*;
use super::cursor::{self, Captured, Snapshot, Stale, MAX_ITEMS, SNAPSHOT_TTL};
use super::gateway::{Fault, Then};
use crate::{actor::Msg, hub::Hub, server::Client};
use nova_agent::wire::{Message, Request};
use std::sync::{Mutex, mpsc};

type Found = Arc<Mutex<Option<std::result::Result<(Captured, Option<u32>, Snapshot), Stale>>>>;
pub(crate) type Guard = Box<dyn FnOnce(&Hub) -> bool + Send>;

/// A first-page projection the Hub actor computes in the same turn as the proof check.
pub(crate) enum Read { Overview, Tasks(String), Questions(String) }

/// Actor side: current permit, proof guard, read-scope registration and projection — one turn, no TOCTOU.
pub(crate) fn read_in_actor(hub: &mut Hub, client: &Client, read: Read, guard: Guard) -> std::result::Result<Captured, String> {
    let project = match &read { Read::Overview => None, Read::Tasks(p) | Read::Questions(p) => Some(p.clone()) };
    let permit = client.phone.as_ref().filter(|p| p.client_is(client.id) && p.allows(project.as_deref())).cloned()
        .ok_or("D1 read scope denied")?;
    if !guard(hub) { return Err("D1 read proof denied".into()); }
    hub.phone_read_scope(client.id, project.clone().unwrap_or_default(), permit.clone());
    let list = |request| hub.phone_list(client, project.as_deref().unwrap_or_default(), request).map_err(|e| format!("D1 read {e:?}"));
    match read {
        Read::Overview => {
            let mut projects = hub.phone_overview(permit.projects());
            projects.sort_by(|a, b| a.id.cmp(&b.id)); for p in &mut projects { p.sessions.sort_by_key(|s| s.id); }
            Ok(Captured::Projects(projects))
        }
        Read::Tasks(_) => match list(Request::List)? {
            nova_phone::Body::Tasks { mut tasks, .. } => { tasks.sort_by_key(|t| t.id); Ok(Captured::Tasks(tasks)) }
            _ => Err("Tasks projection".into()),
        },
        // Decisions order is the owner's capture order; ordinal = position in this immutable capture.
        Read::Questions(_) => match list(Request::Decisions)? {
            nova_phone::Body::Questions { questions, .. } => Ok(Captured::Questions(questions)),
            _ => Err("Questions projection".into()),
        },
    }
}

fn paged(intent: &Intent) -> io::Result<&Page> {
    match intent {
        Intent::Overview { page } | Intent::Tasks { page, .. } | Intent::Questions { page, .. } | Intent::Entries { page, .. } => Ok(page),
        _ => Err(error("not a paged read")),
    }
}

impl Gateway {
    pub(super) fn read(&self, client: &Client, proof: Signed, local: Id, intent: &Intent, fault: Fault) -> io::Result<Payload> {
        let proof_id = proof.digest().map_err(error)?;
        let body = match &paged(intent)?.cursor {
            None => self.first(client, proof, local, intent, fault)?,
            Some(bytes) => self.continuation(client, proof, local, intent, bytes)?,
        };
        Ok(Payload::Result { proof: proof_id, body })
    }

    /// Actual Attach (proof consume + session scope in one actor turn), the replay drained, then Detach.
    /// The capture is bounded: past MAX_ITEMS entries its `last_seq` is lowered to the last captured seq.
    fn entries(&self, client: &Client, proof: Signed, local: Id, intent: &Intent, target: &Target, after: u64)
        -> io::Result<Captured> {
        // Same authenticated client id and permit, its own replay queue for this one read.
        let (tx, events) = mpsc::sync_channel(crate::server::QUEUE);
        let mut reader = Client::new(client.id, tx, None);
        (reader.phone, reader.snapshots) = (client.phone.clone(), true);
        let attached = self.authorize_message(&reader, proof, local, intent, Some(Request::Attach { id: target.session, after }), true)?;
        let Message::Attached { last_seq, .. } = attached else { return Err(error("Hub Attach")) };
        let captured = drain(&events, &reader, target, after, last_seq, &crate::phone::serve::activity::Projection::Text);
        let (reply, rx) = mpsc::channel();
        self.hub.send(Msg::Request { client: reader, req: Request::Detach { id: target.session }, reply }).map_err(error)?;
        let _ = rx.recv().map_err(error)?;
        Ok(captured)
    }

    /// Proof consume and projection in ONE actor turn; a result larger than the page is captured, bounded, for its cursor.
    fn first(&self, client: &Client, proof: Signed, local: Id, intent: &Intent, fault: Fault) -> io::Result<ResultBody> {
        let context = proof.document.context.clone(); let project = intent.project().map(String::from);
        if fault == Fault::GrantBeforeList { self.advance_grant()?; }
        let items = match intent {
            Intent::Entries { target, after, .. } => self.entries(client, proof, local, intent, target, *after)?,
            _ => {
                let read = match intent { Intent::Overview { .. } => Read::Overview, Intent::Tasks { project, .. } => Read::Tasks(project.clone()),
                    Intent::Questions { project, .. } => Read::Questions(project.clone()), _ => return Err(error("not a read")) };
                let (reply, rx) = mpsc::channel();
                self.hub.send(Msg::PhoneD1Read { client: client.clone(), read, guard: self.guard(proof, local, intent, true), reply })
                    .map_err(error)?;
                rx.recv().map_err(error)?.map_err(error)?
            }
        };
        if fault == Fault::GrantAfterList { self.advance_grant()?; }
        if items.len() > MAX_ITEMS { return Err(error("snapshot budget; no silent truncation")); }
        let limit = usize::from(paged(intent)?.limit);
        if items.len() <= limit { return Ok(items.body(project.as_deref(), PageInfo { snapshot: fresh(), next: None, complete: true })); }
        let mut state = self.state.lock().map_err(error)?;
        let now = state.start.elapsed().as_secs();
        let operation = cursor::kind(intent).ok_or_else(|| error("not a read"))?;
        let snapshot = Snapshot { operation, scope: intent.scope(), selection: intent.selection().map_err(error)?, grant: context.grant,
            boot: context.boot, expires: now + SNAPSHOT_TTL, items: items.clone() };
        let id = state.snapshots.retain(now, snapshot.clone());
        let next = cursor::token(&super::FixtureOwner, keys::declaration(), &self.binding, &snapshot, id, limit as u32)?;
        Ok(items.slice(0, limit).body(project.as_deref(), PageInfo { snapshot: id, next: Some(next), complete: false }))
    }

    /// Authenticated cursor → page of the immutable capture. Proof consume, live revision and the current membership
    /// of every released item are checked in ONE actor turn that also registers the read scope.
    fn continuation(&self, client: &Client, proof: Signed, local: Id, intent: &Intent, bytes: &[u8]) -> io::Result<ResultBody> {
        let token = cursor::verify_token(&keys::public(true), bytes, &self.binding, intent)?;
        let snapshot = token.cursor.snapshot; let project = intent.project().map(String::from);
        let found: Found = Arc::default();
        let (out, scope, limit) = (found.clone(), project.clone(), paged(intent)?.limit);
        let then: Then = Box::new(move |hub, state| {
            let now = state.start.elapsed().as_secs();
            let result = state.snapshots.page(now, &token, (state.grant, state.boot), limit).and_then(|(items, next)| {
                if !items.still_member(hub, scope.as_deref()) { return Err(Stale::Moved); }
                state.snapshots.get(&token.cursor.snapshot).cloned().map(|s| (items, next, s)).ok_or(Stale::Lost)
            });
            state.stale = result.as_ref().err().copied();
            if let Ok(mut out) = out.lock() { *out = Some(result); }
        });
        self.authorize_guarded(client, intent, None, self.guard_then(proof, local, intent, true, Some(then)))?;
        let result = found.lock().map_err(error)?.take().ok_or_else(|| error("continuation check did not run"))?;
        match result {
            Err(_) => Ok(ResultBody::Error(nova_phone::ErrorCode::Unavailable)),
            Ok((items, next, captured)) => {
                let next = next.map(|n| cursor::token(&super::FixtureOwner, keys::declaration(), &self.binding, &captured, snapshot, n)).transpose()?;
                Ok(items.body(project.as_deref(), PageInfo { snapshot, complete: next.is_none(), next }))
            }
        }
    }
}
