// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The registry as a pure value: registrations, tombstones, the declaration in force, the change counter the
//! automaton compares (`state`) and the feed of D-C (`generation`, a bounded log of updates). No disk here: the
//! adapter clones the book, changes the clone and keeps it only once the clone is durable.
use crate::ports::{Known, Registration, View};
use nova_phone::trust::Id;
use nova_phone_feed::{Binding, Change, Live, Snapshot, Update};
use std::collections::VecDeque;

/// Active devices at once: a person's phones and tablets, with room to spare.
pub(crate) const MAX_ACTIVE: usize = 256;
/// Registrations signed and not yet active: the automaton keeps at most a few offers alive, each one at most one.
pub(crate) const MAX_WAITING: usize = 64;
/// Updates kept for an owner that resumes; one further behind takes a snapshot.
pub(crate) const MAX_LOG: usize = 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub registration: Registration,
    /// `None`: waiting for the link and request keys; `Some(false)`: active; `Some(true)`: the decision key too.
    pub active: Option<bool>,
    /// Active, and its decision key did not confirm by `until`: active without decisions for good.
    pub closed: bool,
}

/// The signed declaration in force.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Declared { pub signed: Vec<u8>, pub digest: Id, pub generation: u64 }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Book {
    /// Grows with every change; never repeats (the adapter writes it before it is seen).
    pub state: u64,
    /// The feed's generation: grows by one per update.
    pub generation: u64,
    pub declaration: Option<Declared>,
    pub entries: Vec<Entry>,
    pub tombstones: Vec<Binding>,
    pub log: VecDeque<Update>,
    /// The highest generation the owner acknowledged (applied and cut off); durable like the rest.
    pub acknowledged: u64,
}

pub(crate) fn binding(registration: &Registration) -> Binding {
    let receipt = &registration.receipt;
    Binding { computer: receipt.computer, device: receipt.device, epoch: receipt.epoch }
}

/// Active, with a decision key that may still confirm.
fn awaiting(entry: &Entry) -> bool { entry.active == Some(false) && entry.registration.keys.decision.is_some() && !entry.closed }

/// An active entry as the feed shows it: decisions only once the decision key proved itself.
fn live(entry: &Entry) -> Live {
    let (registration, decides) = (&entry.registration, entry.active == Some(true));
    let grants = &registration.receipt.grants;
    let decision = registration.keys.decision.as_ref().filter(|_| decides).map(|key| key.public.clone());
    Live {
        binding: binding(registration),
        request: registration.keys.request.public.clone(),
        decision,
        grant: grants.revision,
        projects: grants.projects.clone(),
        say: grants.say,
        decide: grants.decide && decides,
        awaiting_decision: awaiting(entry),
        decision_until: if awaiting(entry) { registration.until } else { 0 },
    }
}

impl Book {
    fn changed(&mut self) { self.state += 1; }

    fn emit(&mut self, change: Change) {
        self.generation += 1;
        self.log.push_back(Update { generation: self.generation, change });
        while self.log.len() > MAX_LOG { self.log.pop_front(); }
    }

    pub fn view(&self, link: Option<&Id>) -> View {
        let known = link.and_then(|link| self.entries.iter().find(|e| e.active.is_some() && e.registration.keys.link.id() == *link)).map(|e| {
            let receipt = &e.registration.receipt;
            Known { device: receipt.device, revision: receipt.grants.revision, keys: e.registration.keys.clone() }
        });
        let declaration = self.declaration.as_ref().map_or([0; 32], |d| d.digest);
        View { state: self.state, declaration, known }
    }

    pub fn register(&mut self, registration: &Registration, expected: u64) -> Result<(), &'static str> {
        if self.state != expected { return Err("the registry changed"); }
        if self.entries.iter().any(|e| e.registration.digest == registration.digest) { return Err("registration exists"); }
        if self.entries.iter().filter(|e| e.active.is_none()).count() >= MAX_WAITING { return Err("too many registrations waiting"); }
        self.entries.push(Entry { registration: registration.clone(), active: None, closed: false });
        self.changed();
        Ok(())
    }

    /// The activation, or the decision key's. Returns whether anything changed (a repeat changes nothing).
    pub fn confirmed(&mut self, receipt: &Id, decides: bool, now: u64) -> Result<bool, &'static str> {
        let at = self.entries.iter().position(|e| e.registration.digest == *receipt).ok_or("unknown registration")?;
        let entry = &self.entries[at];
        match entry.active {
            None if now >= entry.registration.until => return Err("registration past its end"),
            None => {}
            // Decides only grows: a weaker repeat is a repeat.
            Some(true) => return Ok(false),
            Some(false) if !decides => return Ok(false),
            Some(false) if entry.closed || now >= entry.registration.until => return Err("decision key past its end"),
            Some(false) => {}
        }
        if decides && entry.registration.keys.decision.is_none() { return Err("no decision key"); }
        if entry.active.is_none() {
            let device = entry.registration.receipt.device;
            if self.entries.iter().filter(|e| e.active.is_some() && e.registration.receipt.device != device).count() >= MAX_ACTIVE {
                return Err("too many devices");
            }
            // The device's other registrations end here: active ones for good, waiting ones are dropped.
            let (mine, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.entries).into_iter().enumerate()
                .partition(|(i, e)| *i == at || e.registration.receipt.device != device);
            self.entries = mine.into_iter().map(|(_, e)| e).collect();
            for (_, old) in others.into_iter().filter(|(_, e)| e.active.is_some()) {
                let gone = binding(&old.registration);
                self.tombstones.push(gone);
                self.emit(Change::Tombstone(gone));
            }
        }
        let entry = self.entries.iter_mut().find(|e| e.registration.digest == *receipt).expect("kept above");
        entry.active = Some(decides);
        let update = live(entry);
        self.emit(Change::Live(update));
        self.changed();
        Ok(true)
    }

    /// Drops a registration that is not active. Returns whether one was dropped.
    pub fn abandon(&mut self, receipt: &Id) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.active.is_some() || e.registration.digest != *receipt);
        let dropped = self.entries.len() != before;
        if dropped { self.changed(); }
        dropped
    }

    /// Drops every registration not activated by its `until`, and closes the decision window of active ones whose
    /// decision key did not confirm by then (a `Live` update says so). Returns whether anything changed.
    pub fn expire(&mut self, now: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.active.is_some() || now < e.registration.until);
        let mut changed = self.entries.len() != before;
        let mut closed = vec![];
        for entry in &mut self.entries {
            if awaiting(entry) && now >= entry.registration.until {
                entry.closed = true;
                closed.push(live(entry));
            }
        }
        for update in closed {
            changed = true;
            self.emit(Change::Live(update));
        }
        if changed { self.changed(); }
        changed
    }

    /// The owner applied the feed up to `generation`. Returns whether that is news.
    pub fn acknowledge(&mut self, generation: u64) -> Result<bool, &'static str> {
        if generation > self.generation { return Err("a generation the registry never had"); }
        if generation <= self.acknowledged { return Ok(false); }
        self.acknowledged = generation;
        // Not `changed()`: what the owner applied is no change of keys, grants, activations or the declaration, so
        // a pairing whose question is open keeps the state it was asked at (`View::state`).
        Ok(true)
    }

    /// Ends every registration of `device` for good. Needs no authorization (plan D-A: a revoke is fail-safe).
    pub fn revoke(&mut self, device: &Id) -> bool {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.entries).into_iter().partition(|e| e.registration.receipt.device == *device);
        self.entries = kept;
        for old in gone.iter().filter(|e| e.active.is_some()) {
            let binding = binding(&old.registration);
            self.tombstones.push(binding);
            self.emit(Change::Tombstone(binding));
        }
        if !gone.is_empty() { self.changed(); }
        !gone.is_empty()
    }

    /// A new declaration in force; its generation must be above the one in force (plan D-B: one generation, one
    /// digest).
    pub fn declare(&mut self, declared: Declared) -> Result<(), &'static str> {
        if self.declaration.as_ref().is_some_and(|d| declared.generation <= d.generation) { return Err("declaration generation not above the one in force"); }
        let digest = declared.digest;
        self.declaration = Some(declared);
        self.emit(Change::Declaration(digest));
        self.changed();
        Ok(())
    }

    /// The whole feed at the current generation: active registrations only.
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            generation: self.generation,
            declaration: self.declaration.as_ref().map(|d| d.digest),
            registrations: self.entries.iter().filter(|e| e.active.is_some()).map(live).collect(),
            tombstones: self.tombstones.clone(),
        }
    }

    /// Updates after `generation`, in order; `None` when the log no longer reaches back that far (take a snapshot).
    pub fn since(&self, generation: u64) -> Result<Option<Vec<Update>>, &'static str> {
        if generation > self.generation { return Err("a generation this registry never had"); }
        if generation == self.generation { return Ok(Some(vec![])); }
        match self.log.front() {
            Some(first) if first.generation <= generation + 1 => {
                Ok(Some(self.log.iter().filter(|u| u.generation > generation).cloned().collect()))
            }
            _ => Ok(None),
        }
    }
}
