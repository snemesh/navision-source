// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A watched session's client cache, advanced only by verified signed stream frames.
//!
//! Journal seq identifies a replaceable entry; a newer snapshot of the same seq replaces the cached one.
//! Reconnect asks `after = newest cached seq`, and the owner must PROVE that boundary in its Ack; a bare
//! `after` is never trusted as continuity. Gap or a failed proof of continuity forces a full replay (after = 0)
//! that replaces the cache.
//!
//! Invariant relied on: only the newest journal seq is still mutable when a connection breaks; edits to older
//! cached entries made while disconnected are not re-proven (the owner proves only boundary N). The verifier
//! checks seq >= after, not that new seqs rise: an owner that sent seqs out of order could make `after()` skip.
use super::*;
use std::collections::BTreeMap;

/// How one watch connection ended.
#[derive(Debug)]
pub enum Ended {
    /// Signed terminal Gap: continuity not provable; next watch replays everything and replaces the cache.
    Gap,
    /// Signed terminal Revoked.
    Revoked,
    /// Transport ended without a terminal frame (cutoff, cancel, network): re-prove on a fresh connection.
    Interrupted(std::io::Error),
    /// A frame failed verification: dropped, cache unchanged by it, connection must be abandoned.
    Rejected(&'static str),
}

#[derive(Clone, Debug, Default)]
pub struct Timeline {
    target: Option<Target>, entries: BTreeMap<u64, crate::Entry>, last_seq: u64, resync: bool,
    /// Watch with activity (`WatchActivity`, docs/phone/b2-activity.md); else text only (`Watch`).
    activity: bool,
}

impl Timeline {
    pub fn new(target: Target) -> Self { Self { target: Some(target), ..Self::default() } }
    /// A timeline that watches with activity (`WatchActivity`). An owner of an earlier revision ends such a connection
    /// before its challenge (`Error::Transport { after_proof: false, .. }`): the client then watches with [`Self::new`].
    pub fn activity(target: Target) -> Self { Self { activity: true, ..Self::new(target) } }
    /// Whether this timeline watches with activity.
    pub fn watches_activity(&self) -> bool { self.activity }
    pub fn target(&self) -> Option<&Target> { self.target.as_ref() }
    pub fn entries(&self) -> impl Iterator<Item = &crate::Entry> { self.entries.values() }
    pub fn last_seq(&self) -> u64 { self.last_seq }
    /// Whether the next watch must replay from the start.
    pub fn needs_replay(&self) -> bool { self.resync || self.entries.is_empty() }
    /// The `after` the next watch asks for.
    pub fn after(&self) -> u64 { if self.needs_replay() { 0 } else { self.entries.keys().next_back().copied().unwrap_or(0) } }

    /// Run one watch on a fresh connection until it ends; `on_entry` sees each verified, applied entry.
    pub fn watch(&mut self, device: &Device, signer: &dyn Signer, fresh: &mut dyn Fresh, conn: &mut dyn Connection, budget: u32,
        on_entry: &mut dyn FnMut(&crate::Entry)) -> Done<Ended> {
        let target = self.target.clone().ok_or(Error::Rejected("timeline without target"))?;
        let after = self.after();
        let intent = if self.activity { Intent::WatchActivity { target, after, budget } } else { Intent::Watch { target, after, budget } };
        let bound = prove(device, signer, fresh, conn, &intent, None)?;
        let mut verifier = StreamVerifier::new(bound.context, bound.proof, &intent)?;
        loop {
            let frame = match conn.receive() { Ok(f) => f, Err(e) => return Ok(Ended::Interrupted(e)) };
            if let Err(e) = verifier.receive(&frame, &device.owner) { return Ok(Ended::Rejected(e)); }
            let Payload::Stream(stream) = frame.document.payload else { return Ok(Ended::Rejected("not stream")) };
            match stream.event {
                StreamEvent::Ack { last_seq, boundary } => {
                    // after = 0: the replay that follows replaces the whole cache.
                    // after = N: N is proven; everything above N is dropped and re-sent by the owner.
                    if after == 0 { self.entries.clear(); } else { self.entries.split_off(&(after + 1)); }
                    if let Some(b) = boundary { on_entry(&b); self.entries.insert(b.seq, b); }
                    self.last_seq = last_seq; self.resync = false;
                }
                StreamEvent::Entry(entry) => {
                    self.last_seq = self.last_seq.max(entry.seq); on_entry(&entry); self.entries.insert(entry.seq, entry);
                }
                StreamEvent::Gap => { self.resync = true; return Ok(Ended::Gap); }
                StreamEvent::Revoked => return Ok(Ended::Revoked),
            }
        }
    }
}
