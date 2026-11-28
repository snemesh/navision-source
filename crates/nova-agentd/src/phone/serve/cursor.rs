// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Bounded immutable read snapshots of one owner, and their signed continuation cursors: a cursor is signed by the
//! owner's response key over a stationary context (binding, declaration, grant, boot) and verified against that key.
use crate::phone::owner::ports::Respond;
use nova_phone::app::{decode, encode, verify, Binding, Card, Context, Cursor, Dated, Document, Id, Intent, PageInfo, Payload, PublicKey,
    ReadKind, ResultBody, Scope, Target, TaskRow};
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::BTreeMap;

fn error(reason: impl std::fmt::Display) -> std::io::Error { std::io::Error::other(reason.to_string()) }
fn fresh() -> Id { let mut id = [0; 32]; SystemRandom::new().fill(&mut id).expect("system randomness"); id }

/// Live snapshots per owner. Oldest is evicted: its cursor then gets a signed resync error.
pub(crate) const MAX_SNAPSHOTS: usize = 4;
/// Snapshot lifetime on the owner's own monotonic clock; bounds retention, never a task duration.
pub(crate) const SNAPSHOT_TTL: u64 = 120;
/// One snapshot holds at most what one result may hold (the artifact's collection bound).
pub(crate) const MAX_ITEMS: usize = 128;

/// Items of one read, captured immutably in owner order.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Captured {
    Projects(Vec<nova_phone::Project>), Tasks(Vec<nova_phone::Task>), Questions(Vec<nova_phone::Question>),
    /// Profile «Decisions»: the owner's cards of the pending items.
    Cards(Vec<Card>),
    /// The task list with each task's snooze (`Intent::TaskList`).
    Rows(Vec<TaskRow>),
    /// `last_seq`: the capture's high-water mark — entries are complete through it.
    Entries { target: Target, entries: Vec<nova_phone::Entry>, last_seq: u64 },
    /// The same capture with activity (`Intent::Activity`, docs/phone/b2-activity.md).
    Activity { target: Target, entries: Vec<nova_phone::Entry>, last_seq: u64 },
    /// The cards with when each was asked (`Intent::DecisionsAt`).
    Dated(Vec<Dated>),
}
impl Captured {
    pub fn len(&self) -> usize {
        match self {
            Self::Projects(v) => v.len(), Self::Tasks(v) => v.len(), Self::Questions(v) => v.len(), Self::Cards(v) => v.len(), Self::Rows(v) => v.len(),
            Self::Entries { entries, .. } | Self::Activity { entries, .. } => entries.len(), Self::Dated(v) => v.len(),
        }
    }
    pub fn slice(&self, start: usize, end: usize) -> Self {
        match self {
            Self::Projects(v) => Self::Projects(v[start..end].to_vec()), Self::Tasks(v) => Self::Tasks(v[start..end].to_vec()),
            Self::Questions(v) => Self::Questions(v[start..end].to_vec()), Self::Cards(v) => Self::Cards(v[start..end].to_vec()),
            Self::Rows(v) => Self::Rows(v[start..end].to_vec()),
            Self::Entries { target, entries, last_seq } => Self::Entries { target: target.clone(), entries: entries[start..end].to_vec(),
                last_seq: *last_seq },
            Self::Activity { target, entries, last_seq } => Self::Activity { target: target.clone(), entries: entries[start..end].to_vec(),
                last_seq: *last_seq },
            Self::Dated(v) => Self::Dated(v[start..end].to_vec()),
        }
    }
    /// The typed result body for these items, scoped to `project` where the operation has one.
    pub fn body(self, project: Option<&str>, page: PageInfo) -> ResultBody {
        let project = project.unwrap_or_default().to_string();
        match self {
            Self::Projects(projects) => ResultBody::Overview { projects, page },
            Self::Tasks(tasks) => ResultBody::Tasks { project, tasks, page },
            Self::Questions(questions) => ResultBody::Questions { project, questions, page },
            Self::Cards(cards) => ResultBody::Decisions { project, cards, page },
            Self::Rows(tasks) => ResultBody::TaskList { project, tasks, page },
            Self::Entries { target, entries, last_seq } => ResultBody::Entries { target, entries, last_seq, page },
            Self::Activity { target, entries, last_seq } => ResultBody::Activity { target, entries, last_seq, page },
            Self::Dated(cards) => ResultBody::DecisionsAt { project, cards, page },
        }
    }
    /// Whether every item may still be released under the CURRENT Hub membership (checked in the release turn).
    pub fn still_member(&self, hub: &crate::hub::Hub, project: Option<&str>) -> bool {
        let p = project.unwrap_or_default();
        match self {
            Self::Projects(v) => v.iter().all(|p| p.sessions.iter().all(|s| hub.phone_member(&p.id, s.id))),
            Self::Tasks(v) => v.iter().all(|t| hub.phone_member(p, t.session)),
            Self::Questions(v) => v.iter().all(|q| hub.phone_member(p, q.task)),
            Self::Cards(v) => v.iter().all(|c| hub.phone_member(p, c.target.session)),
            Self::Rows(v) => v.iter().all(|r| hub.phone_member(p, r.task.session)),
            Self::Entries { target, .. } | Self::Activity { target, .. } => hub.phone_member(&target.project, target.session),
            Self::Dated(v) => v.iter().all(|c| hub.phone_member(p, c.card.target.session)),
        }
    }
}
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub operation: ReadKind, pub scope: Scope, pub selection: Id, pub grant: u64, pub boot: Id, pub expires: u64, pub items: Captured,
}
#[derive(Default)]
pub(crate) struct Snapshots { live: BTreeMap<Id, (u64, Snapshot)>, made: u64 }
/// Why a continuation cannot be served from a retained capture; the owner answers with a signed resync error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stale { Lost, Expired, Revision, Position, Moved }

impl Snapshots {
    /// Retain an immutable capture; drop expired ones first, then the oldest, so retention never exceeds the bound.
    pub fn retain(&mut self, now: u64, snapshot: Snapshot) -> Id {
        self.live.retain(|_, (_, s)| s.expires > now);
        while self.live.len() >= MAX_SNAPSHOTS {
            let Some(oldest) = self.live.iter().min_by_key(|(_, (n, _))| *n).map(|(id, _)| *id) else { break };
            self.live.remove(&oldest);
        }
        let id = fresh(); self.made += 1; self.live.insert(id, (self.made, snapshot)); id
    }
    /// The captured page from `next`, only while the cursor's signed grant/boot, the capture's and the live ones agree.
    pub fn page(&self, now: u64, cursor: &Token, live: (u64, Id), limit: u16) -> std::result::Result<(Captured, Option<u32>), Stale> {
        let (signed, cursor) = (cursor.revision, &cursor.cursor);
        let (_, s) = self.live.get(&cursor.snapshot).ok_or(Stale::Lost)?;
        if now >= s.expires || now >= cursor.expires { return Err(Stale::Expired); }
        if (s.grant, s.boot) != live || signed != live { return Err(Stale::Revision); }
        let start = cursor.next as usize;
        if s.operation != cursor.operation || s.scope != cursor.scope || s.selection != cursor.selection { return Err(Stale::Lost); }
        let len = s.items.len();
        if start == 0 || start >= len { return Err(Stale::Position); }
        let end = (start + usize::from(limit)).min(len);
        Ok((s.items.slice(start, end), (end < len).then_some(end as u32)))
    }
    pub fn get(&self, id: &Id) -> Option<&Snapshot> { self.live.get(id).map(|(_, s)| s) }
    #[cfg(test)]
    pub fn len(&self) -> usize { self.live.len() }
}

/// A cursor token for `next`, signed by the owner over the stationary binding/grant/boot context.
pub(crate) fn token(owner: &impl Respond, declaration: Id, binding: &Binding, s: &Snapshot, snapshot: Id, next: u32)
    -> std::io::Result<Vec<u8>> {
    let context = Context { binding: binding.clone(), declaration, grant: s.grant, attempt: [0; 32], channel: [0; 32], boot: s.boot,
        client_nonce: [0; 32], server_nonce: [0; 32], challenge: [0; 32], deadline: 0 };
    let cursor = Cursor { operation: s.operation, scope: s.scope.clone(), snapshot, selection: s.selection, next,
        expires: s.expires };
    encode(&owner.sign(Document { context, payload: Payload::Cursor(cursor) }).map_err(error)?).map_err(error)
}

/// The read operation of a paged intent.
pub(crate) fn kind(intent: &Intent) -> Option<ReadKind> {
    match intent {
        Intent::Overview { .. } => Some(ReadKind::Overview), Intent::Tasks { .. } => Some(ReadKind::Tasks),
        Intent::Questions { .. } => Some(ReadKind::Questions), Intent::Entries { .. } => Some(ReadKind::Entries),
        Intent::Decisions { .. } => Some(ReadKind::Decisions), Intent::TaskList { .. } => Some(ReadKind::TaskList),
        Intent::Activity { .. } => Some(ReadKind::Activity), Intent::DecisionsAt { .. } => Some(ReadKind::DecisionsAt), _ => None,
    }
}
/// An authenticated continuation: the cursor and the grant revision/boot its owner signature covers.
pub(crate) struct Token { pub cursor: Cursor, pub revision: (u64, Id) }
/// Decode and authenticate a continuation token against the fresh intent; any mismatch refuses before lookup.
pub(crate) fn verify_token(owner: &PublicKey, bytes: &[u8], binding: &Binding, intent: &Intent) -> std::io::Result<Token> {
    let signed = decode(bytes).map_err(error)?; verify(&signed, owner).map_err(error)?;
    let c = signed.document.context;
    let Payload::Cursor(cursor) = signed.document.payload else { return Err(error("not a cursor")) };
    if c.binding != *binding || Some(cursor.operation) != kind(intent) || cursor.scope != intent.scope()
        || cursor.selection != intent.selection().map_err(error)? {
        return Err(error("cursor binding/operation/scope/selection"));
    }
    Ok(Token { cursor, revision: (c.grant, c.boot) })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snap(expires: u64) -> Snapshot {
        Snapshot { operation: ReadKind::Tasks, scope: Scope::Project("p".into()), selection: [1; 32], grant: 1, boot: [2; 32], expires,
            items: Captured::Tasks((1..=3).map(|id| nova_phone::Task { id, session: id, project: "p".into(), title: "t".into(),
                status: nova_phone::TaskStatus::Idle }).collect()) }
    }
    fn cursor(snapshot: Id, next: u32) -> Token {
        Token { cursor: Cursor { operation: ReadKind::Tasks, scope: Scope::Project("p".into()), snapshot, selection: [1; 32], next,
            expires: 50 }, revision: (1, [2; 32]) }
    }
    #[test]
    fn retention_is_bounded_and_evicts_expired_then_oldest() {
        let mut s = Snapshots::default(); let first = s.retain(0, snap(10));
        for _ in 0..MAX_SNAPSHOTS { s.retain(0, snap(100)); }
        assert_eq!(s.len(), MAX_SNAPSHOTS); assert!(s.get(&first).is_none());
        let mut s = Snapshots::default(); let short = s.retain(0, snap(5)); let long = s.retain(0, snap(100));
        s.retain(6, snap(100)); assert!(s.get(&short).is_none() && s.get(&long).is_some());
    }
    #[test]
    fn pages_follow_the_capture_and_refuse_stale_positions_and_revisions() {
        let mut s = Snapshots::default(); let id = s.retain(0, snap(40));
        let live = (1, [2; 32]);
        let (page, next) = s.page(1, &cursor(id, 1), live, 1).unwrap();
        let Captured::Tasks(page) = page else { panic!() }; assert_eq!((page[0].id, next), (2, Some(2)));
        let (page, next) = s.page(1, &cursor(id, 2), live, 5).unwrap(); assert_eq!((page.len(), next), (1, None));
        let mut other = cursor(id, 1); other.cursor.operation = ReadKind::Questions;
        assert_eq!(s.page(1, &other, live, 1), Err(Stale::Lost), "a capture serves only its own operation");
        assert_eq!(s.page(1, &cursor(id, 3), live, 1), Err(Stale::Position));
        assert_eq!(s.page(1, &cursor(id, 0), live, 1), Err(Stale::Position));
        assert_eq!(s.page(1, &cursor(id, 1), (2, [2; 32]), 1), Err(Stale::Revision));
        assert_eq!(s.page(1, &cursor(id, 1), (1, [3; 32]), 1), Err(Stale::Revision));
        let mut forged = cursor(id, 1); forged.revision = (2, [2; 32]);
        assert_eq!(s.page(1, &forged, live, 1), Err(Stale::Revision));
        assert_eq!(s.page(40, &cursor(id, 1), live, 1), Err(Stale::Expired));
        assert_eq!(s.page(1, &cursor([9; 32], 1), live, 1), Err(Stale::Lost));
    }
}
