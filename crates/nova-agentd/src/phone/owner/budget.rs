// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Connection budgets before and after authentication (b2-minimal-contract.md §7, plan H5): pure counters over the
//! owner's monotonic seconds, given as arguments. Nothing here waits or ticks: the listener asks `next_deadline` and
//! sleeps until it, a peer or a cut wakes it. Every `Overflow` is a closed connection for the peer (plan D-G).
use nova_phone::app::Binding;
use std::collections::BTreeMap;

/// Proposed values of the contract's isolated profile (not frozen wire constants, not tuned for cellular networks).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    /// Authenticated connections of one registration.
    pub per_registration: usize,
    /// Authenticated connections of all registrations.
    pub total: usize,
    /// The last `reserve` free slots of `total` go only to registrations below their fair share.
    pub reserve: usize,
    /// Connections not yet authenticated (handshake and claimed), all together.
    pub pre_auth: usize,
    /// Connections of one registration that are claimed (verified intent) but not yet proved.
    pub claims_per_registration: usize,
    /// New pre-auth connections per second, refilled each whole second up to `burst`. Every page of a paged read is a
    /// fresh connection (a walk of 128 items at 8 per page is 16), so the bucket admits a few walks at once; the
    /// pre-auth pool, not the rate, bounds what an unauthenticated peer holds.
    pub rate: u32,
    pub burst: u32,
    /// Seconds a not yet authenticated connection may wait for its next frame. It bounds an unauthenticated hold on
    /// a slot; an authenticated stream is never closed by idleness (its data, a cut or the peer end it).
    pub idle: u64,
    /// Live Watch streams of one registration.
    pub watches: usize,
    /// Seconds from `accept` by which a connection must be authenticated, whatever frames it sends: frames renew only
    /// the idle budget, never this one, so one peer cannot hold a pre-auth slot forever by trickling frames.
    pub authenticate_within: u64,
}

/// Default of `Limits::authenticate_within`: the challenge's own life (`admission::Limits::challenge_ttl`, 60 s) —
/// a handshake, one intent and the proof of its challenge fit in it, and a connection still unauthenticated then
/// could not prove any challenge it got. It bounds how long an unauthenticated peer holds a pre-auth slot, not any
/// work of the user's: an authenticated stream is never closed by it.
pub(crate) const AUTHENTICATE_WITHIN: u64 = 60;

impl Default for Limits {
    fn default() -> Self {
        Self { per_registration: 8, total: 32, reserve: 8, pre_auth: 8, claims_per_registration: 2, rate: 16, burst: 32, idle: 10, watches: 4,
            authenticate_within: AUTHENTICATE_WITHIN }
    }
}

/// Why a connection is refused or closed (for the owner's log and the tests; the peer only sees the close).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Overflow {
    /// Handshake admission rate exceeded.
    Rate,
    /// The pre-auth pool is full.
    PreAuth,
    /// This registration already holds its claimed or authenticated share.
    Registration,
    /// Every authenticated slot is taken.
    Total,
    /// The last free slots are kept for registrations below their fair share.
    Fair,
    Watches,
    /// The connection's idle budget or its authentication window ran out before this step.
    Expired,
    /// No such connection in the stage the call expects.
    Unknown,
}

pub(crate) type Conn = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    /// `deadline`: the idle budget, renewed by frames; `until`: the authentication window, never renewed.
    Handshake { deadline: u64, until: u64 },
    Claimed { binding: Binding, deadline: u64, until: u64 },
    Live { binding: Binding, watch: bool },
}

pub(crate) struct Budget {
    limits: Limits,
    conns: BTreeMap<Conn, Stage>,
    next: Conn,
    tokens: u32,
    /// The second the bucket was last refilled.
    refilled: u64,
}

impl Budget {
    pub fn new(limits: Limits, now: u64) -> Self { Self { limits, conns: BTreeMap::new(), next: 1, tokens: limits.burst, refilled: now } }

    fn pre_auth(&self) -> usize { self.conns.values().filter(|s| !matches!(s, Stage::Live { .. })).count() }

    fn count(&self, f: impl Fn(&Stage) -> bool) -> usize { self.conns.values().filter(|s| f(s)).count() }

    /// A new connection, before its TLS handshake.
    pub fn accept(&mut self, now: u64) -> Result<Conn, Overflow> {
        let seconds = now.saturating_sub(self.refilled);
        let refill = u32::try_from(seconds).unwrap_or(u32::MAX).saturating_mul(self.limits.rate);
        self.tokens = self.tokens.saturating_add(refill).min(self.limits.burst);
        self.refilled = self.refilled.max(now);
        if self.pre_auth() >= self.limits.pre_auth { return Err(Overflow::PreAuth); }
        if self.tokens == 0 { return Err(Overflow::Rate); }
        self.tokens -= 1;
        let conn = self.next;
        self.next += 1;
        let until = now + self.limits.authenticate_within;
        self.conns.insert(conn, Stage::Handshake { deadline: (now + self.limits.idle).min(until), until });
        Ok(conn)
    }

    /// The step at `now` on a connection not yet authenticated: refused (and released) once its idle budget or its
    /// authentication window ran out, even if `idle` has not swept it yet.
    fn unexpired(&mut self, conn: Conn, now: u64) -> Result<(), Overflow> {
        match self.conns.get(&conn) {
            Some(Stage::Handshake { deadline, .. } | Stage::Claimed { deadline, .. }) if *deadline <= now => self.refuse(conn, Overflow::Expired),
            Some(_) => Ok(()),
            None => Err(Overflow::Unknown),
        }
    }

    /// A frame arrived: before authentication its idle budget starts again, never past its authentication window.
    pub fn frame(&mut self, conn: Conn, now: u64) -> Result<(), Overflow> {
        self.unexpired(conn, now)?;
        let idle = self.limits.idle;
        if let Some(Stage::Handshake { deadline, until } | Stage::Claimed { deadline, until, .. }) = self.conns.get_mut(&conn) {
            *deadline = (now + idle).min(*until);
        }
        Ok(())
    }

    /// The connection's intent verified under `binding`: it now counts against that registration's claims.
    pub fn claim(&mut self, conn: Conn, binding: &Binding, now: u64) -> Result<(), Overflow> {
        self.unexpired(conn, now)?;
        let Some(Stage::Handshake { until, .. }) = self.conns.get(&conn).cloned() else { return self.refuse(conn, Overflow::Unknown) };
        let claims = self.count(|s| matches!(s, Stage::Claimed { binding: b, .. } if b == binding));
        if claims >= self.limits.claims_per_registration { return self.refuse(conn, Overflow::Registration); }
        self.conns.insert(conn, Stage::Claimed { binding: binding.clone(), deadline: (now + self.limits.idle).min(until), until });
        Ok(())
    }

    /// The connection's proof was admitted: it leaves the pre-auth pool for an authenticated slot of its registration.
    pub fn authenticate(&mut self, conn: Conn, now: u64) -> Result<(), Overflow> {
        self.unexpired(conn, now)?;
        let Some(Stage::Claimed { binding, .. }) = self.conns.get(&conn).cloned() else { return self.refuse(conn, Overflow::Unknown) };
        let own = self.count(|s| matches!(s, Stage::Live { binding: b, .. } if *b == binding));
        let live = self.count(|s| matches!(s, Stage::Live { .. }));
        if own >= self.limits.per_registration { return self.refuse(conn, Overflow::Registration); }
        if live >= self.limits.total { return self.refuse(conn, Overflow::Total); }
        if self.limits.total - live <= self.limits.reserve && own >= self.fair_share(&binding) { return self.refuse(conn, Overflow::Fair); }
        self.conns.insert(conn, Stage::Live { binding, watch: false });
        Ok(())
    }

    /// Room for this registration and one more that may come: the share it may hold once the pool runs low.
    fn fair_share(&self, binding: &Binding) -> usize {
        let mut others: Vec<&Binding> = self.conns.values().filter_map(|s| match s { Stage::Live { binding: b, .. } if b != binding => Some(b), _ => None })
            .collect();
        others.sort();
        others.dedup();
        (self.limits.total / (others.len() + 2)).max(1)
    }

    /// The authenticated connection becomes a live Watch.
    pub fn watch(&mut self, conn: Conn) -> Result<(), Overflow> {
        let Some(Stage::Live { binding, watch: false }) = self.conns.get(&conn).cloned() else { return self.refuse(conn, Overflow::Unknown) };
        let watches = self.count(|s| matches!(s, Stage::Live { binding: b, watch: true } if *b == binding));
        if watches >= self.limits.watches { return self.refuse(conn, Overflow::Watches); }
        self.conns.insert(conn, Stage::Live { binding, watch: true });
        Ok(())
    }

    fn refuse(&mut self, conn: Conn, why: Overflow) -> Result<(), Overflow> {
        self.conns.remove(&conn);
        Err(why)
    }

    /// The connection ended: its slot is free.
    pub fn close(&mut self, conn: Conn) { self.conns.remove(&conn); }

    /// Not yet authenticated connections past their idle budget or authentication window: released here, to be closed by the caller.
    #[cfg(test)]
    pub fn idle(&mut self, now: u64) -> Vec<Conn> {
        let late: Vec<Conn> = self.conns.iter().filter(|(_, s)| match s {
            Stage::Handshake { deadline, .. } | Stage::Claimed { deadline, .. } => *deadline <= now,
            Stage::Live { .. } => false,
        }).map(|(c, _)| *c).collect();
        for conn in &late { self.conns.remove(conn); }
        late
    }

    /// When `idle` has work next; `None` when nothing waits unauthenticated (the listener then sleeps on its peers only).
    #[cfg(test)]
    pub fn next_deadline(&self) -> Option<u64> {
        self.conns.values().filter_map(|s| match s { Stage::Handshake { deadline, .. } | Stage::Claimed { deadline, .. } => Some(*deadline), _ => None })
            .min()
    }

    /// Releases every connection of the registrations a cut covers and names them, to be closed by the caller.
    #[cfg(test)]
    pub fn cut(&mut self, cut: &super::feed::Cut) -> Vec<Conn> {
        let gone: Vec<Conn> = self.conns.iter().filter(|(_, s)| match s {
            // Not attributed to any registration yet: admission refuses it at its intent if the view is stale.
            Stage::Handshake { .. } => false,
            Stage::Claimed { binding, .. } | Stage::Live { binding, .. } => cut.covers(binding),
        }).map(|(c, _)| *c).collect();
        for conn in &gone { self.conns.remove(conn); }
        gone
    }

    /// Connections held, for the tests and the owner's log.
    #[cfg(test)]
    pub fn held(&self) -> usize { self.conns.len() }
}

#[cfg(test)]
#[path = "budget_tests.rs"]
mod tests;
