// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's conversation compacted by NovaOS ahead of its CLI's
//! window's end (`docs/system-brain/compaction.md`): when its context is
//! full enough ([`nova_agent::compact::policy`]) and the moment is calm —
//! a turn's end and quiet after it, or its agent going to sleep — a digest
//! of the journal since the last one is made on the side, in steps that
//! each come back to the actor: the stretch is read and the question made
//! on the writer thread ([`files::prepare`]), a side agent of the service
//! model answers ([`Hub::on_the_side_then`]), the answer is checked and
//! written there ([`files::write`]). A long stretch goes in pieces, and a
//! level with enough digests is gathered one level up. The digest is then
//! applied ([`apply`]): the next turn is a new session that hears it.
//!
//! Nothing here waits or ticks: a calm moment is one deadline
//! ([`Hub::compaction_deadline`]), and the steps are messages.

mod apply;
pub mod files;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod work_tests;

use super::{aside::Told, Hub, Slot};
use crate::actor::Msg;
use files::{Job, Prepared};
use nova_agent::{
    compact::{
        policy::{self, Fill, Moment, Verdict},
        shape::{self, Shape},
    },
    wire::{Role, State},
    Event,
};
use std::time::{Duration, Instant};

/// How long a digest's side agent may say nothing before it is given up.
/// Why: a digest of a long stretch is legitimately minutes of reading and
/// writing, so the bound is on silence, not on the whole: a CLI that
/// streams goes on. Past this its CLI is stuck (a lost connection it keeps
/// retrying); the attempt is dropped, logged, and asked again at the next
/// fill its CLI tells. Nobody waits for it: the chat goes on meanwhile.
const SILENCE: Duration = Duration::from_secs(5 * 60);

/// What comes back to the actor of a digest under way, by its token.
pub enum Back {
    Prepared(u32, Prepared),
    Answer(u32, Result<String, String>),
    /// What was written, and whether more of the journal waits for a digest.
    Written(u32, files::Written, bool),
}

/// A session's compaction while the service runs.
#[derive(Default)]
pub(super) struct Compact {
    /// How full its CLI's context was at its last turn's end.
    fill: Option<Fill>,
    /// The token of the digest under way.
    running: Option<u32>,
    token: u32,
    /// What the model was asked, kept for its answer, and who answers.
    asked: Option<Prepared>,
    by: String,
    /// The calm moment it is looked at again.
    at: Option<Instant>,
    /// The fill at which the last attempt ended: not tried again until its
    /// CLI tells another one.
    tried: Option<u64>,
    /// The window it works in ([`super::context`]).
    pub(super) window: super::context::Plan,
}

impl Compact {
    /// An event of its agent: how full the context is, or that its CLI
    /// compacted it itself (what was told before no longer holds).
    pub(super) fn heard(&mut self, event: &Event) {
        match event {
            Event::Context(c) => self.fill = Some(Fill { used: c.used, window: c.window, chosen: self.window.chosen }),
            Event::Compacted => self.fill = None,
            _ => {}
        }
    }

    fn finish(&mut self) {
        self.running = None;
        self.asked = None;
        self.tried = self.fill.map(|f| f.used);
    }
}

impl Slot {
    /// Whether its conversation is compacted by NovaOS: a dispatcher's, and
    /// a chat's or task's unless «Автосжатие» is off, on a subscription (a
    /// side agent on the user's own server would wait for the chat's turns
    /// there). A voice companion is part of a talk, not a conversation of its own.
    fn compacts(&self) -> bool {
        let role = match self.info.role {
            Role::Dispatcher => true,
            Role::Chat => self.compact.window.auto,
            Role::Companion => false,
        };
        role && self.info.profile.is_none() && !self.info.past_only
    }

    /// What its digests keep ([`nova_agent::compact::shape`]).
    fn shape(&self) -> &'static Shape {
        match self.info.role {
            Role::Dispatcher => &shape::DISPATCHER,
            _ => &shape::WORK,
        }
    }

    /// Something is under way that a compaction must not cut across.
    fn compact_busy(&self) -> bool {
        matches!(self.info.state, State::Working | State::Waiting)
            || !self.pending.is_empty()
            || !self.queued.is_empty()
            || !self.info.queued.is_empty()
            || self.info.handing.is_some()
            || self.handing_wait.is_some()
            || self.resolving.is_some()
            || self.held
            // Applying the digest stops its CLI ([`super::apply`]).
            || !self.may_stop()
    }
}

impl Hub {
    /// Look at session `id`'s moment: a digest is made now, at a calm
    /// moment ahead, or not; one made is applied if it may be.
    pub(super) fn consider_compaction(&mut self, id: u64, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.compacts()) else { return };
        slot.compact.at = None;
        if slot.info.compaction.as_ref().is_some_and(|c| c.due) {
            self.apply_compaction(id);
            return;
        }
        if slot.compact.running.is_some() || slot.compact.fill.is_some_and(|f| Some(f.used) == slot.compact.tried) {
            return;
        }
        let quiet = now.saturating_duration_since(slot.quiet_since);
        let moment = Moment { fill: slot.compact.fill, busy: slot.compact_busy(), voice: slot.talk.live(), quiet };
        match policy::when(moment) {
            Verdict::Now => self.start_compaction(id, Job::Digest { entries: None, after: 0 }),
            Verdict::After(left) => slot.compact.at = Some(now + left),
            Verdict::No => {}
        }
    }

    /// The calm moment nearest: [`Hub::next_deadline`] wakes the hub then.
    pub(super) fn compaction_deadline(&self) -> Option<Instant> {
        self.sessions.values().filter_map(|s| s.compact.at).min()
    }

    /// The calm moments come by `now` are looked at again.
    pub(super) fn compactions_due(&mut self, now: Instant) {
        let due: Vec<u64> = self.sessions.values().filter(|s| s.compact.at.is_some_and(|at| at <= now)).map(|s| s.info.id).collect();
        for id in due {
            self.consider_compaction(id, now);
        }
    }

    /// Session `id`'s agent was stopped for want of work: a digest made is
    /// applied now, else one is made if the context is full enough.
    pub(super) fn compact_asleep(&mut self, id: u64) {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.compacts()) else { return };
        if slot.info.compaction.as_ref().is_some_and(|c| c.due) {
            self.apply_compaction(id);
        } else if slot.compact.running.is_none() && policy::at_sleep(slot.compact.fill) && slot.compact.fill.map(|f| f.used) != slot.compact.tried {
            self.start_compaction(id, Job::Digest { entries: None, after: 0 });
        }
    }

    /// Make the next digest of session `id`: what it is made from is read
    /// on the writer thread.
    fn start_compaction(&mut self, id: u64, job: Job) {
        let dir = files::dir(&self.store.files_dir(id));
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let job = match job {
            Job::Digest { .. } => {
                let after = slot.info.compaction.as_ref().map_or(0, |c| c.upto);
                let entries = slot.journal.covers(after).then(|| slot.journal.entries().iter().filter(|e| e.seq > after).cloned().collect());
                Job::Digest { entries, after }
            }
            Job::Rollup => Job::Rollup,
        };
        slot.compact.token += 1;
        let token = slot.compact.token;
        slot.compact.running = Some(token);
        let (journal, inbox, shape) = (slot.journal.path(), self.inbox.clone(), slot.shape());
        tracing::info!(id, token, fill = ?slot.compact.fill, "compact: a digest is made");
        self.store.after(move || drop(inbox.send(Msg::Compact(id, Back::Prepared(token, files::prepare(job, &dir, &journal, shape))))));
    }

    /// A step of session `id`'s digest came back.
    pub fn on_compact(&mut self, id: u64, back: Back) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let token = match &back {
            Back::Prepared(t, _) | Back::Answer(t, _) | Back::Written(t, ..) => *t,
        };
        if slot.compact.running != Some(token) {
            return;
        }
        match back {
            Back::Prepared(_, prepared) => self.ask_digest(id, token, prepared),
            Back::Answer(_, Ok(answer)) => self.write_digest(id, token, answer),
            Back::Answer(_, Err(e)) | Back::Written(_, Err(e), _) => self.compaction_failed(id, &e),
            Back::Written(_, Ok((record, rollup)), more) => {
                let (n, level, restored) = (record.n, record.level, record.restored);
                tracing::info!(id, n, level, from = record.from, to = record.to, restored, "compact: a digest is written");
                if record.level == 0 {
                    slot.info.compaction = Some(nova_agent::compact::Compaction { digest: record.n, upto: record.to, due: true });
                    self.store.save(&slot.info, false);
                }
                match (more, rollup) {
                    (true, _) => self.start_compaction(id, Job::Digest { entries: None, after: 0 }),
                    (false, true) => self.start_compaction(id, Job::Rollup),
                    (false, false) => {
                        slot.compact.finish();
                        self.apply_compaction(id);
                    }
                }
            }
        }
    }

    /// Ask the service model for what was prepared, unless there is nothing to.
    fn ask_digest(&mut self, id: u64, token: u32, prepared: Prepared) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let prompt = match &prepared {
            Prepared::Digest(piece) => piece.prompt.clone(),
            Prepared::Rollup(gather) => gather.prompt.clone(),
            Prepared::Broken(e) => return self.compaction_failed(id, &format!("the digests' list does not read: {e}")),
            &Prepared::Unrecorded { n, upto } => {
                // The list is ahead of the session: its digest is the one
                // made, and what came after it is digested next (#1588).
                tracing::warn!(id, n, upto, "compact: a digest listed was not recorded in the session; it stands");
                slot.info.compaction = Some(nova_agent::compact::Compaction { digest: n, upto, due: true });
                self.store.save(&slot.info, false);
                return self.start_compaction(id, Job::Digest { entries: None, after: 0 });
            }
            Prepared::Nothing => {
                slot.compact.finish();
                // The pieces before may have left a digest to apply.
                return self.apply_compaction(id);
            }
        };
        let provider = slot.info.provider;
        let chosen = (self.models)();
        let (model, effort) = super::summary::service_model(provider, &chosen);
        let login = self.service_login(&chosen.agents, provider);
        let slot = self.sessions.get_mut(&id).expect("looked up above");
        slot.compact.asked = Some(prepared);
        slot.compact.by = model.clone().unwrap_or_else(|| provider.label().to_string());
        let tune = move |c: &mut nova_agent::Config| {
            // Not a copy of the conversation: the digest reads the journal it is told.
            c.resume = None;
            c.model = model.or(c.model.take());
            c.effort = effort;
            if let Some(login) = login {
                c.account = login.account;
            }
        };
        let inbox = self.inbox.clone();
        let done = Box::new(move |answer| drop(inbox.send(Msg::Compact(id, Back::Answer(token, answer)))));
        if let Err(e) = self.on_the_side_then(id, Told::Now(prompt), tune, super::aside::Wait::Silence(SILENCE), done) {
            self.compaction_failed(id, &e);
        }
    }

    /// Check and write the model's `answer` on the writer thread.
    fn write_digest(&mut self, id: u64, token: u32, answer: String) {
        let dir = files::dir(&self.store.files_dir(id));
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(prepared) = slot.compact.asked.take() else { return };
        let more = matches!(&prepared, Prepared::Digest(piece) if piece.more);
        let made = files::Made { by: slot.compact.by.clone(), at: super::now_ms(), session: slot.info.agent_session.clone() };
        let (journal, inbox) = (slot.journal.path(), self.inbox.clone());
        self.store.after(move || {
            let written = files::write(&dir, &journal, prepared, &answer, made);
            drop(inbox.send(Msg::Compact(id, Back::Written(token, written, more))));
        });
    }

    /// A digest was not made: the chat goes on as it was, and it is tried
    /// again at the next fill its CLI tells. Pieces made before it stand.
    fn compaction_failed(&mut self, id: u64, why: &str) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        tracing::warn!(id, why, "compact: no digest made");
        slot.compact.finish();
        self.apply_compaction(id);
    }
}
