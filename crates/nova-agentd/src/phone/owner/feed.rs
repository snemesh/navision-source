// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The owner's view of the root authority's registry (plan D-C): a whole snapshot, then updates in strict generation
//! order. A gap, a replay, a forgotten tombstone or a lost feed makes the view stale: it then answers nothing (admission
//! refuses everything) until a fresh snapshot. Each applied event says which live registrations must be cut off.
use super::ports::{Entry, Registration, Registry};
use nova_phone::app::{Binding, Id};
use std::{collections::{BTreeMap, BTreeSet}, sync::{Arc, Mutex}};

/// One change of the registry, numbered by the authority's generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// A new registration, or a new state of a live one (grant revision, projects, rights, keys).
    Live(Registration),
    /// Revoked for good: this binding never comes back (a new pairing has a new key epoch).
    Tombstone(Binding),
    /// Another signed declaration is in force: every channel of the old one is stale.
    Declaration(Id),
}

/// What the authority's feed delivers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// The whole current registry at `generation`, with every tombstone it ever issued.
    Snapshot { generation: u64, declaration: Id, registrations: Vec<Registration>, tombstones: Vec<Binding> },
    Update { generation: u64, change: Change },
    /// The feed broke: the owner can no longer know the registry is current.
    Lost,
}

/// Which live work must end before the event is acknowledged: streams and unanswered challenges.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Cut {
    #[default]
    Nothing,
    Some(BTreeSet<Binding>),
    All,
}

impl Cut {
    pub fn covers(&self, binding: &Binding) -> bool {
        match self { Self::Nothing => false, Self::Some(set) => set.contains(binding), Self::All => true }
    }
    pub fn is_empty(&self) -> bool { *self == Self::Nothing }
    /// Both cuts: what is owed accumulates until it is done.
    pub fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::All, _) | (_, Self::All) => Self::All,
            (Self::Nothing, c) | (c, Self::Nothing) => c,
            (Self::Some(mut a), Self::Some(b)) => { a.extend(b); Self::Some(a) }
        }
    }
    fn one(binding: Binding) -> Self { Self::Some(BTreeSet::from([binding])) }
}

/// Why the view went stale on an event (for the owner's log and the tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Staleness {
    /// An update before any snapshot, or after the view went stale.
    NoSnapshot,
    /// Generation not exactly the next one: a replay or an omission.
    Order,
    /// A snapshot older than what was seen, or one that forgot a tombstone: a rollback.
    Rollback,
    /// A tombstoned binding came back.
    Resurrected,
    Lost,
}

/// The outcome of one event: what to cut, which generation the cut acknowledges, and whether the view went stale.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Applied {
    pub cut: Cut,
    /// The generation this event brought the view to; `None` when the event was refused.
    pub generation: Option<u64>,
    pub stale: Option<Staleness>,
}

#[derive(Default)]
pub(crate) struct View {
    fresh: bool,
    /// Generation of the state this view holds.
    generation: u64,
    /// High water: the highest generation the trusted feed ever named, applied or not (an update refused for a gap,
    /// or a snapshot refused as a rollback or resurrection, still proves the registry got that far). A snapshot below
    /// it is a rollback, kept across staleness and resyncs.
    seen: u64,
    declaration: Option<Id>,
    live: BTreeMap<Binding, Registration>,
    tombstones: BTreeSet<Binding>,
    /// Counts every cut; an `Entry` carries it so a later send can tell whether its binding was cut since (`gate.rs`).
    revision: u64,
    /// Revision of the last cut of each binding, and of the last cut of everything.
    cut_at: BTreeMap<Binding, u64>,
    all_cut_at: u64,
    /// What is cut in the view but not yet confirmed done by the `Streams` port: refused to admission until then,
    /// even after a resync made the view fresh again.
    owed: Cut,
}

impl View {
    #[cfg(test)]
    pub fn fresh(&self) -> bool { self.fresh }

    pub fn apply(&mut self, event: Event) -> Applied {
        let applied = match event {
            Event::Lost => self.stale(Staleness::Lost),
            Event::Snapshot { generation, declaration, registrations, tombstones } =>
                self.snapshot(generation, declaration, registrations, tombstones),
            Event::Update { generation, change } => {
                self.seen = self.seen.max(generation);
                if !self.fresh { self.stale(Staleness::NoSnapshot) }
                else if Some(generation) != self.generation.checked_add(1) { self.stale(Staleness::Order) }
                else { self.update(generation, change) }
            }
        };
        self.mark(&applied.cut);
        applied
    }

    /// Records a cut: invalidates release tokens of what it covers and owes it to the `Streams` port.
    fn mark(&mut self, cut: &Cut) {
        if cut.is_empty() { return; }
        self.revision += 1;
        match cut {
            Cut::Nothing => {}
            Cut::Some(set) => for binding in set { self.cut_at.insert(binding.clone(), self.revision); },
            Cut::All => self.all_cut_at = self.revision,
        }
        self.owed = std::mem::take(&mut self.owed).join(cut.clone());
    }

    /// The declaration in force, if the view is fresh (for the tests and the owner's log).
    #[cfg(test)]
    pub fn declaration(&self) -> Option<Id> { if self.fresh { self.declaration } else { None } }

    /// What is owed to the `Streams` port.
    pub fn owed(&self) -> &Cut { &self.owed }

    /// The `Streams` port confirmed `done`: if nothing was added meanwhile, nothing is owed any more.
    pub fn settled(&mut self, done: &Cut) { if self.owed == *done { self.owed = Cut::Nothing; } }

    /// Whether a release token read at `revision` for `binding` still holds: the view is fresh and has cut neither
    /// this binding nor everything since.
    pub fn holds(&self, binding: &Binding, revision: u64) -> bool {
        self.fresh && !self.owed.covers(binding) && self.all_cut_at <= revision && self.cut_at.get(binding).is_none_or(|r| *r <= revision)
    }

    fn stale(&mut self, why: Staleness) -> Applied {
        // Every release of a stale view is blocked: whatever is live is cut, admission refuses until a snapshot.
        self.fresh = false;
        Applied { cut: Cut::All, generation: None, stale: Some(why) }
    }

    fn snapshot(&mut self, generation: u64, declaration: Id, registrations: Vec<Registration>, tombstones: Vec<Binding>) -> Applied {
        let tombstones: BTreeSet<Binding> = tombstones.into_iter().collect();
        let live: BTreeMap<Binding, Registration> = registrations.into_iter().map(|r| (r.binding.clone(), r)).collect();
        // The same generation again (a resync after a lost feed) must be the same registry; one generation has one state.
        let same = self.declaration == Some(declaration) && self.live == live && self.tombstones == tombstones;
        let older = generation < self.seen || (generation == self.generation && self.declaration.is_some() && !same);
        // The trusted feed named this generation even if its state is refused below: a later, older snapshot must not
        // make the view fresh again (review 582, finding 1).
        self.seen = self.seen.max(generation);
        if older || !self.tombstones.is_subset(&tombstones) { return self.stale(Staleness::Rollback); }
        if live.keys().any(|b| tombstones.contains(b)) { return self.stale(Staleness::Resurrected); }
        // The first snapshot of this owner has nothing running to cut; after staleness or under another declaration
        // nothing old is assumed still running.
        let cut = if self.declaration.is_none() { Cut::Nothing } else if !self.fresh || self.declaration != Some(declaration) { Cut::All } else {
            let changed = self.live.iter().filter(|(b, old)| live.get(*b) != Some(*old)).map(|(b, _)| b.clone()).collect::<BTreeSet<_>>();
            if changed.is_empty() { Cut::Nothing } else { Cut::Some(changed) }
        };
        self.fresh = true;
        self.generation = generation;
        self.declaration = Some(declaration);
        self.live = live;
        self.tombstones = tombstones;
        Applied { cut, generation: Some(generation), stale: None }
    }

    fn update(&mut self, generation: u64, change: Change) -> Applied {
        let cut = match change {
            Change::Live(registration) => {
                if self.tombstones.contains(&registration.binding) { return self.stale(Staleness::Resurrected); }
                // Any other state of a live registration ends what runs under the old one: its contexts name the old
                // grant revision, and a reduced right must not keep releasing.
                match self.live.insert(registration.binding.clone(), registration.clone()) {
                    Some(old) if old != registration => Cut::one(registration.binding),
                    _ => Cut::Nothing,
                }
            }
            Change::Tombstone(binding) => {
                self.live.remove(&binding);
                self.tombstones.insert(binding.clone());
                Cut::one(binding)
            }
            Change::Declaration(id) => {
                let changed = self.declaration != Some(id);
                self.declaration = Some(id);
                if changed { Cut::All } else { Cut::Nothing }
            }
        };
        self.generation = generation;
        Applied { cut, generation: Some(generation), stale: None }
    }
}

impl Registry for View {
    fn entry(&self, binding: &Binding) -> Option<Entry> {
        if !self.fresh || self.owed.covers(binding) { return None; }
        Some(Entry { registration: self.live.get(binding)?.clone(), declaration: self.declaration?, revision: self.revision })
    }
}

/// The view shared by admission, the release guard, the gate and the feed's reader: one `entry` is one hold of the
/// lock. A poisoned lock is a stale view.
impl<T: Registry> Registry for Arc<Mutex<T>> {
    fn entry(&self, binding: &Binding) -> Option<Entry> { self.lock().ok()?.entry(binding) }
}

#[cfg(test)]
#[path = "feed_tests.rs"]
pub(crate) mod tests;
