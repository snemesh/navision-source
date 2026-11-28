// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! In-memory owner reference machine. No dispatcher, persistence, transport or production factory.
use std::{collections::BTreeMap, sync::mpsc::{self, Receiver, SyncSender}};
use super::{Id, Result, codec::{self, Frame, Op, Phase}, crypto, hash, id};

// Small fixture quotas make saturation observable; these are NOT production policy values.
const MAX_PENDING: usize = 4;
const MAX_RECEIPTS: usize = 4;
const MAX_STREAMS: usize = 2;
const MAX_BODY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome { Accepted, Uncertain }

struct Owner {
    registered: Frame,
    device_key: Vec<u8>,
    say_allowed: bool,
    pending: BTreeMap<Id, Frame>,
    receipts: BTreeMap<[u8; 16], (Id, Outcome)>,
    streams: Vec<SyncSender<()>>,
    revoked: bool,
    frozen: bool,
    generation: u8,
    serial: u8,
    effects: usize,
}

impl Owner {
    fn new() -> Self {
        Self { registered: codec::sample(Op::Tasks), device_key: crypto::device_public(), say_allowed: true, pending: BTreeMap::new(),
            receipts: BTreeMap::new(), streams: Vec::new(), revoked: false, frozen: false,
            generation: 30, serial: 40, effects: 0 }
    }

    fn scope(&self, frame: &Frame) -> Result<()> {
        let r = &self.registered;
        if frame.intent.op == Op::Say && !self.say_allowed { return Err("operation denied"); }
        if self.revoked || self.frozen || frame.binding != r.binding || frame.grant_revision != r.grant_revision
            || frame.transport_key != r.transport_key || frame.intent.project != r.intent.project {
            return Err("registry/scope denied");
        }
        if matches!(frame.intent.op, Op::Entries | Op::Watch | Op::Say)
            && (frame.intent.session != 7 || frame.intent.incarnation != id(5)) {
            return Err("foreign/stale session incarnation");
        }
        Ok(())
    }

    fn issue(&mut self, hello: &Frame) -> Result<Frame> {
        self.issue_signed(&hello.encode()?, &crypto::sign(hello)?)
    }

    fn issue_signed(&mut self, bytes: &[u8], signature: &[u8]) -> Result<Frame> {
        let hello = crypto::verify(bytes, &self.device_key, signature, Phase::Hello)?;
        self.scope(&hello)?;
        if self.pending.len() == MAX_PENDING { return Err("pending budget; no eviction"); }
        self.serial = self.serial.checked_add(1).ok_or("fixture nonce exhausted")?;
        let mut challenge = codec::challenge(&hello);
        challenge.boot = id(self.generation); challenge.challenge = id(self.serial);
        challenge.server_nonce = id(self.serial); challenge.application_session = id(self.serial);
        self.pending.insert(challenge.challenge, challenge.clone());
        Ok(challenge)
    }

    // Call while holding the same owner mutex used for revoke and stream release.
    fn admit(&mut self, proof: &Frame, body: &[u8], now: u64, crash_after_intent: bool) -> Result<Outcome> {
        self.admit_signed(&proof.encode()?, &crypto::sign(proof)?, body, now, crash_after_intent)
    }

    fn admit_signed(&mut self, bytes: &[u8], signature: &[u8], body: &[u8], now: u64, crash_after_intent: bool) -> Result<Outcome> {
        let phase = if codec::decode(bytes)?.intent.op == Op::Say { Phase::SayProof } else { Phase::ReadProof };
        let proof = crypto::verify(bytes, &self.device_key, signature, phase)?;
        self.scope(&proof)?;
        let challenge = self.pending.get(&proof.challenge).ok_or("unknown/consumed challenge")?;
        if proof != codec::proof(challenge) || now >= proof.deadline || body.len() > MAX_BODY || hash(body) != proof.intent.payload {
            return Err("challenge/body/deadline mismatch");
        }
        if proof.intent.op != Op::Say { self.pending.remove(&proof.challenge); return Ok(Outcome::Accepted); }
        let message = proof.intent.message.unwrap();
        // Intent identity excludes fresh challenge/nonces; binding is checked against this registry first.
        let mut intent = codec::sample(Op::Say); intent.binding = proof.binding.clone(); intent.intent = proof.intent.clone();
        let digest = intent.digest();
        if let Some((previous, outcome)) = self.receipts.get(&message) {
            if *previous != digest { return Err("same id changed intent"); }
            let outcome = *outcome; self.pending.remove(&proof.challenge); return Ok(outcome);
        }
        if self.receipts.len() == MAX_RECEIPTS { return Err("receipt budget; never evict dedup safety"); }
        self.pending.remove(&proof.challenge);
        self.receipts.insert(message, (digest, Outcome::Uncertain));
        if crash_after_intent { return Ok(Outcome::Uncertain); }
        self.effects += 1;
        self.receipts.insert(message, (digest, Outcome::Accepted));
        Ok(Outcome::Accepted)
    }

    fn subscribe(&mut self) -> Result<Receiver<()>> {
        if self.revoked || self.frozen || self.streams.len() == MAX_STREAMS { return Err("stream denied/budget"); }
        let (sender, receiver) = mpsc::sync_channel(1); self.streams.push(sender); Ok(receiver)
    }

    fn release(&self) -> Result<()> {
        if self.revoked || self.frozen { return Err("release denied"); }
        for stream in &self.streams { stream.try_send(()).map_err(|_| "bounded stream backpressure")?; }
        Ok(())
    }

    fn revoke(&mut self) {
        self.revoked = true; self.pending.clear(); self.streams.clear();
    }

    fn restart(&mut self, corrupt: bool) {
        self.generation += 1; self.pending.clear(); self.streams.clear(); self.frozen = corrupt;
        // Reference receipts survive this simulated restart; no disk/fsync claim.
    }
}

#[test]
fn correctly_signed_foreign_context_and_changed_body_are_denied() {
    let mut owner = Owner::new();
    let hello = codec::sample(Op::Say);
    assert!(owner.issue_signed(&hello.encode().unwrap(), &[0; 64]).is_err());
    for change in 0..7 {
        let mut hello = codec::sample(Op::Say);
        match change { 0 => hello.binding.computer = id(90), 1 => hello.binding.device = id(90),
            2 => hello.binding.epoch = id(90), 3 => hello.grant_revision += 1,
            4 => hello.transport_key = id(90), 5 => hello.intent.project = "foreign".into(),
            _ => hello.intent.incarnation = id(90), }
        assert!(owner.issue(&hello).is_err());
    }
    let challenge = owner.issue(&codec::sample(Op::Say)).unwrap();
    let proof = codec::proof(&challenge);
    for change in 0..5 {
        let mut bad = proof.clone();
        match change { 0 => bad.parent = id(90), 1 => bad.application_session = id(90),
            2 => bad.boot = id(90), 3 => bad.server_nonce = id(90), _ => bad.deadline += 1 }
        assert!(owner.admit(&bad, b"", 1, false).is_err());
    }
    assert!(owner.admit(&proof, b"substituted body", 1, false).is_err());
    assert!(owner.admit(&proof, b"", 60, false).is_err());
    assert_eq!(owner.admit(&proof, b"", 1, false), Ok(Outcome::Accepted));
    assert!(owner.admit(&proof, b"", 1, false).is_err());
    assert_eq!(owner.effects, 1);
}

#[test]
fn fresh_proof_dedup_conflict_uncertain_restart_and_current_grants() {
    let mut owner = Owner::new(); let hello = codec::sample(Op::Say);
    let p = codec::proof(&owner.issue(&hello).unwrap());
    assert_eq!(owner.admit(&p, b"", 1, true), Ok(Outcome::Uncertain));
    owner.restart(false);
    assert!(owner.admit(&p, b"", 1, false).is_err());
    let p = codec::proof(&owner.issue(&hello).unwrap());
    assert_eq!(owner.admit(&p, b"", 1, false), Ok(Outcome::Uncertain));
    assert_eq!(owner.effects, 0);
    let mut changed = hello.clone(); changed.intent.payload = hash(b"changed");
    let p = codec::proof(&owner.issue(&changed).unwrap());
    assert!(owner.admit(&p, b"changed", 1, false).is_err());
    let p = codec::proof(&owner.issue(&hello).unwrap());
    owner.say_allowed = false;
    assert!(owner.admit(&p, b"", 1, false).is_err());
    owner.say_allowed = true;
    owner.registered.grant_revision += 1;
    assert!(owner.admit(&p, b"", 1, false).is_err());
    owner.restart(true);
    let mut current = hello; current.grant_revision += 1;
    assert!(owner.issue(&current).is_err());
}

#[test]
fn revoke_idle_stream_and_staged_work_under_same_gate_without_polling() {
    use std::sync::{Arc, Mutex};
    let owner = Arc::new(Mutex::new(Owner::new()));
    let receiver = owner.lock().unwrap().subscribe().unwrap();
    let p = codec::proof(&owner.lock().unwrap().issue(&codec::sample(Op::Say)).unwrap());
    // Work staged before revocation must reacquire this gate before release/admission.
    owner.lock().unwrap().revoke();
    assert_eq!(receiver.recv(), Err(mpsc::RecvError)); // Idle close, no journal event or polling timer.
    let mut gate = owner.lock().unwrap();
    assert!(gate.release().is_err()); assert!(gate.admit(&p, b"", 1, false).is_err());
    assert!(gate.subscribe().is_err()); assert_eq!(gate.effects, 0);
}

#[test]
fn quotas_fail_closed_without_evicting_pending_or_receipts() {
    let mut owner = Owner::new(); let hello = codec::sample(Op::Tasks);
    for _ in 0..MAX_PENDING { owner.issue(&hello).unwrap(); }
    assert!(owner.issue(&hello).is_err()); assert_eq!(owner.pending.len(), MAX_PENDING);
    owner.restart(false);
    for message in 1..=MAX_RECEIPTS {
        let mut hello = codec::sample(Op::Say); hello.intent.message = Some([message as u8; 16]);
        let p = codec::proof(&owner.issue(&hello).unwrap()); owner.admit(&p, b"", 1, false).unwrap();
    }
    let p = codec::proof(&owner.issue(&codec::sample(Op::Say)).unwrap());
    assert!(owner.admit(&p, b"", 1, false).is_err()); assert_eq!(owner.effects, MAX_RECEIPTS);
    let a = owner.subscribe().unwrap(); let b = owner.subscribe().unwrap();
    assert!(owner.subscribe().is_err()); owner.release().unwrap(); assert!(owner.release().is_err());
    drop((a, b));
}
