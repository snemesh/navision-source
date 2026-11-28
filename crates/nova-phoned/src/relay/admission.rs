// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which TCP connections the relay carries: pre-authentication limits as pure
//! logic over time and ids (no sockets, no clock of its own). The relay cannot
//! see authentication — the owner tells it through the door (`Admitted`); until
//! then a connection is *pending* and must be admitted before its deadline.
//!
//! Two budgets: *pending* (unauthenticated) is freed the moment a connection is
//! admitted, cut or past its deadline; *total* is held until the relay's copy
//! threads for that connection have ended ([`Table::close`]), so it bounds the
//! relay's threads and descriptors strictly, not just its live connections.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Connections the relay holds at once, every state, until their threads end.
/// One person, a few devices, each with a reconnect or two in flight: 32 is far
/// above honest use; two copy threads and two descriptors each keep the worst
/// case at 64 small threads and 64 descriptors.
pub const MAX_CONNECTIONS: usize = 32;
/// Connections not yet admitted by the owner. A scanner or slowloris can hold
/// at most this many; honest devices finish TLS + the owner's proof quickly, so
/// 8 leaves room for every device reconnecting at the same moment.
pub const MAX_UNAUTHENTICATED: usize = 8;
/// Time from accept until the owner admits the connection. TLS 1.3 is one round
/// trip and the owner's proof another few; 30 s still covers a lossy mobile or
/// VPN link with TCP retransmits (initial RTO 1 s, doubling), while a silent or
/// trickling peer frees its slot after it instead of holding it forever. It cuts
/// nothing that is legitimately long: an admitted connection has no deadline.
pub const HANDSHAKE_LIMIT: Duration = Duration::from_secs(30);

/// The caller's limits (defaults above; `--max-connections`,
/// `--max-unauthenticated`, `--handshake-limit-secs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub total: usize,
    pub unauthenticated: usize,
    pub handshake: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { total: MAX_CONNECTIONS, unauthenticated: MAX_UNAUTHENTICATED, handshake: HANDSHAKE_LIMIT }
    }
}

/// Why a new connection is closed at once.
#[derive(Debug, PartialEq, Eq)]
pub enum Full {
    Total,
    Unauthenticated,
    /// Every id was used: the relay never reuses one (practically unreachable
    /// with u64, but the answer is a refusal, not a wrap).
    Exhausted,
}

/// The relay's connection id: what it names on the door, never reused.
pub type Id = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Waiting for the owner until this instant.
    Pending(Instant),
    Admitted,
    /// Cut (deadline, late admission, owner's close, leaving); its threads
    /// may still be ending.
    Cut,
}

/// What an admission did.
#[derive(Debug, PartialEq, Eq)]
pub enum Admit<H> {
    Admitted,
    /// Arrived at or after the deadline: refused, the connection is to be cut.
    Late(H),
    /// Unknown, already cut or already admitted: nothing changes.
    Ignored,
}

struct Entry<H> {
    state: State,
    handle: H,
}

/// Open connections and their deadlines; `H` is whatever cuts one.
pub struct Table<H> {
    limits: Limits,
    next: Option<Id>,
    conns: BTreeMap<Id, Entry<H>>,
}

impl<H: Clone> Table<H> {
    pub fn new(limits: Limits) -> Self {
        Self { limits, next: Some(1), conns: BTreeMap::new() }
    }

    fn pending(&self) -> usize {
        self.conns.values().filter(|e| matches!(e.state, State::Pending(_))).count()
    }

    /// Whether a connection would be taken now, before anything is made for it.
    pub fn room(&self) -> Result<(), Full> {
        if self.conns.len() >= self.limits.total {
            return Err(Full::Total);
        }
        if self.pending() >= self.limits.unauthenticated {
            return Err(Full::Unauthenticated);
        }
        self.next.map(drop).ok_or(Full::Exhausted)
    }

    /// Room for a connection accepted at `now`, or why not.
    pub fn open(&mut self, now: Instant, handle: H) -> Result<Id, Full> {
        self.room()?;
        let id = self.next.ok_or(Full::Exhausted)?;
        self.next = id.checked_add(1);
        self.conns.insert(id, Entry { state: State::Pending(now + self.limits.handshake), handle });
        Ok(id)
    }

    /// The owner admitted `id` at `now`. Atomic with the deadline: an admission
    /// that comes at or after it is refused even if the reaper has not run yet.
    pub fn admitted(&mut self, id: Id, now: Instant) -> Admit<H> {
        let Some(entry) = self.conns.get_mut(&id) else { return Admit::Ignored };
        match entry.state {
            State::Pending(deadline) if now < deadline => {
                entry.state = State::Admitted;
                Admit::Admitted
            }
            State::Pending(_) => {
                entry.state = State::Cut;
                Admit::Late(entry.handle.clone())
            }
            State::Admitted | State::Cut => Admit::Ignored,
        }
    }

    /// Mark `id` cut (the owner closed it, an error): it stops counting as
    /// pending at once and keeps its total permit until [`Table::close`].
    pub fn cut(&mut self, id: Id) {
        if let Some(e) = self.conns.get_mut(&id) {
            e.state = State::Cut;
        }
    }

    /// Both copy threads of `id` ended: its total permit is free.
    pub fn close(&mut self, id: Id) -> Option<H> {
        self.conns.remove(&id).map(|e| e.handle)
    }

    /// The earliest deadline: when the reaper must look next. `None` — nothing
    /// to wait for, the reaper sleeps until woken.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.conns.values().filter_map(|e| if let State::Pending(d) = e.state { Some(d) } else { None }).min()
    }

    /// Pending connections whose deadline passed at `now`: now cut (pending
    /// budget free), their handles to cut; they stay until their threads end.
    pub fn expire(&mut self, now: Instant) -> Vec<(Id, H)> {
        let mut due = Vec::new();
        for (id, e) in &mut self.conns {
            if matches!(e.state, State::Pending(d) if d <= now) {
                e.state = State::Cut;
                due.push((*id, e.handle.clone()));
            }
        }
        due
    }

    /// The handle of an open `id`, whatever its state.
    pub fn handle(&self, id: Id) -> Option<H> {
        self.conns.get(&id).map(|e| e.handle.clone())
    }

    /// Whether `id` is still to be carried (not cut, not closed).
    pub fn live(&self, id: Id) -> bool {
        self.conns.get(&id).is_some_and(|e| e.state != State::Cut)
    }

    /// Every handle, all marked cut: the relay is leaving. Entries stay until
    /// their threads end, so the totals stay true to the last moment.
    pub fn cut_all(&mut self) -> Vec<H> {
        self.conns
            .values_mut()
            .map(|e| {
                e.state = State::Cut;
                e.handle.clone()
            })
            .collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.conns.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits(total: usize, unauthenticated: usize) -> Limits {
        Limits { total, unauthenticated, handshake: Duration::from_secs(5) }
    }

    #[test]
    fn defaults_are_the_named_constants() {
        let d = Limits::default();
        assert_eq!((d.total, d.unauthenticated, d.handshake), (MAX_CONNECTIONS, MAX_UNAUTHENTICATED, HANDSHAKE_LIMIT));
        const { assert!(MAX_UNAUTHENTICATED <= MAX_CONNECTIONS) };
    }

    #[test]
    fn unauthenticated_overflow_refuses_but_admitted_ones_free_the_pre_auth_room() {
        let now = Instant::now();
        let mut t = Table::new(limits(4, 2));
        let a = t.open(now, "a").unwrap();
        let b = t.open(now, "b").unwrap();
        assert_eq!(t.open(now, "c"), Err(Full::Unauthenticated));
        assert_eq!(t.admitted(a, now), Admit::Admitted);
        let c = t.open(now, "c").unwrap();
        assert_eq!(t.admitted(b, now), Admit::Admitted);
        assert_eq!(t.admitted(c, now), Admit::Admitted);
        t.open(now, "d").unwrap();
        assert_eq!(t.open(now, "e"), Err(Full::Total), "total counts admitted connections too");
    }

    #[test]
    fn late_admission_without_reaper_is_refused_and_cut() {
        let now = Instant::now();
        let mut t = Table::new(limits(4, 4));
        let a = t.open(now, "a").unwrap();
        // No expire() in between: the reaper has not run.
        assert_eq!(t.admitted(a, now + Duration::from_secs(5)), Admit::Late("a"));
        assert!(!t.live(a));
        assert_eq!(t.next_deadline(), None);
        assert_eq!(t.admitted(a, now), Admit::Ignored, "a cut connection is never revived");
        let b = t.open(now, "b").unwrap();
        assert_eq!(t.admitted(b, now + Duration::from_millis(4999)), Admit::Admitted);
        assert_eq!(t.admitted(b, now), Admit::Ignored, "a second admission changes nothing");
    }

    #[test]
    fn expiry_frees_pending_budget_at_once_but_total_only_after_close() {
        let now = Instant::now();
        let mut t = Table::new(limits(2, 1));
        let a = t.open(now, "a").unwrap();
        assert_eq!((t.room(), t.open(now, "x")), (Err(Full::Unauthenticated), Err(Full::Unauthenticated)));
        assert_eq!(t.handle(a), Some("a"));
        assert_eq!(t.expire(now + Duration::from_secs(5)), vec![(a, "a")]);
        let b = t.open(now, "b").unwrap();
        assert_eq!(t.admitted(b, now), Admit::Admitted);
        assert_eq!(t.open(now, "c"), Err(Full::Total), "the expired one still holds its threads");
        assert_eq!(t.room(), Err(Full::Total));
        assert_eq!(t.close(a), Some("a"));
        assert_eq!((t.room(), t.handle(a)), (Ok(()), None));
        t.open(now, "c").unwrap();
    }

    #[test]
    fn ids_never_repeat_and_exhaustion_refuses() {
        let now = Instant::now();
        let mut t = Table::new(limits(1, 1));
        let a = t.open(now, ()).unwrap();
        assert!(t.open(now, ()).is_err());
        t.close(a);
        let b = t.open(now, ()).unwrap();
        assert!(b > a);
        t.close(b);
        t.next = Some(Id::MAX);
        let last = t.open(now, ()).unwrap();
        assert_eq!(last, Id::MAX);
        t.close(last);
        assert_eq!((t.room(), t.open(now, ())), (Err(Full::Exhausted), Err(Full::Exhausted)));
    }

    #[test]
    fn deadline_expires_only_pending_and_only_when_due() {
        let now = Instant::now();
        let mut t = Table::new(limits(8, 8));
        let idle = t.open(now, "idle").unwrap();
        let ok = t.open(now, "ok").unwrap();
        t.admitted(ok, now);
        assert_eq!(t.next_deadline(), Some(now + Duration::from_secs(5)));
        assert!(t.expire(now + Duration::from_secs(4)).is_empty());
        assert_eq!(t.expire(now + Duration::from_secs(5)), vec![(idle, "idle")]);
        assert!(t.expire(now + Duration::from_secs(9)).is_empty(), "a cut one is not cut twice");
        assert_eq!(t.next_deadline(), None, "an admitted connection never wakes the reaper");
        assert_eq!(t.len(), 2);
    }

    #[test]
    fn cut_frees_pending_and_cut_all_keeps_totals() {
        let now = Instant::now();
        let mut t = Table::new(limits(3, 1));
        let a = t.open(now, 1).unwrap();
        t.cut(a);
        assert!(!t.live(a));
        let b = t.open(now, 2).unwrap();
        let mut all = t.cut_all();
        all.sort();
        assert_eq!(all, vec![1, 2]);
        assert_eq!((t.len(), t.next_deadline(), t.live(b)), (2, None, false));
        assert_eq!(t.admitted(b, now), Admit::Ignored);
    }
}
