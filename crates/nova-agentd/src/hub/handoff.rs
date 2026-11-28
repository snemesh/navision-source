// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The first message after a switch to another CLI carries the handoff
//! (`docs/system-brain/switch-agent.md`, §3–4): what of the conversation
//! the new agent did not see, framed as background, with the project's
//! rules its CLI does not read and the whole conversation as a file.
//!
//! The actor never waits for the disk: the rules are read, the file is
//! written (its secrets masked) and, for a journal not in memory, the
//! entries are read on the writer thread, whose answer comes back as
//! [`Msg::Handoff`]. Meanwhile what is said waits in `Slot::queued`, as for
//! a profile's key; «Стоп» drops the wait, and a late answer is ignored
//! (it carries the generation it was made for).

use super::{guard::masked, Hub, Said, Slot};
use crate::actor::Msg;
use nova_agent::{
    handoff::{
        self,
        parts::{self, Part},
        select,
        text::{self, Frame, Rules},
        Handed,
    },
    wire::{Entry, Item},
    Event, Provider,
};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

/// The window the subscriptions' models have at least (Claude, Codex), in
/// tokens: the budget is a quarter of it. A model on the user's own server
/// may have a far smaller one, so a profile gets [`handoff::BUDGET`].
const SUBSCRIPTION_WINDOW: u64 = 200_000;

/// What the writer thread made of a handoff.
#[derive(Debug)]
pub struct Built {
    /// What goes ahead of the user's message; empty: nothing to tell.
    head: String,
    /// The journal's mark of it, when the actor could not count the parts
    /// itself (the journal was not in memory).
    handed: Option<Handed>,
}

/// A handoff to make off the actor.
struct Job {
    /// The entries after `after`; `None`: read from `journal`.
    entries: Option<Vec<Entry>>,
    journal: PathBuf,
    after: u64,
    /// The first seq not told ([`nova_agent::handoff::Handing::until`]).
    until: Option<u64>,
    /// The same CLI in a new session ([`nova_agent::handoff::Handing::lost`]).
    lost: bool,
    from: Provider,
    to: Provider,
    profile: Option<String>,
    budget: usize,
    /// The project's folder on this computer; `None`: on another one,
    /// whose files this one does not read.
    cwd: Option<PathBuf>,
    /// Where the whole conversation goes; `None`: nowhere the agent reads.
    file: Option<PathBuf>,
    /// Whether the actor counted the parts and journaled the mark itself.
    counted: bool,
    /// Where the conversation is told from when no digest reads: the
    /// handoff's own `after`, the start for one NovaOS compacted.
    since: u64,
    /// The digest the conversation before `after` is told by
    /// ([`super::compact`]): its number and folder; with the dispatcher's tasks.
    digest: Option<(u32, PathBuf)>,
    tasks: Vec<String>,
    /// The digest was made for this handoff: NovaOS compacted the chat.
    compacted: bool,
}

impl Job {
    fn run(self) -> Built {
        let counted = self.counted;
        let (after, until) = (self.after, self.until);
        let heard = self.digest.as_ref().and_then(|(n, dir)| super::compact::files::told(dir, *n, &self.tasks));
        // What a digest tells goes up to its end and the rest is told part
        // by part. One that does not read gives way to an earlier one, and
        // with none the conversation is told from where no session of it
        // is left (`since`: the start, after NovaOS compacted it), never
        // from the digest's end: the past would be lost (#1588).
        let (digest, entries, after) = match heard {
            Some((text, upto)) if upto == after => (Some(text), self.entries, after),
            Some((text, upto)) => (Some(text), None, upto),
            None if self.digest.is_some() => {
                tracing::warn!(after, since = self.since, "handoff: no digest reads; the conversation is told part by part");
                (None, None, self.since)
            }
            None => (None, self.entries, after),
        };
        let entries = entries.unwrap_or_else(|| crate::journal::read(&self.journal).into_iter().filter(|e| told(e.seq, after, until)).collect());
        let parts = parts::of(&entries);
        if parts.is_empty() && digest.is_none() {
            return Built { head: String::new(), handed: None };
        }
        let selection = select::select(&parts, self.budget);
        let file = self.file.filter(|_| !parts.is_empty()).and_then(|path| write(&path, &masked(&text::transcript(&parts, self.from.label()))));
        let rules = self.cwd.as_deref().and_then(|cwd| rules(cwd, self.to));
        let changed = parts::changed(&parts);
        let to = self.profile.clone().unwrap_or_else(|| self.to.label().to_string());
        let compacted = self.compacted && digest.is_some();
        let frame = Frame {
            from: self.from.label(),
            to: &to,
            file: file.as_deref(),
            rules: rules.as_ref(),
            changed: &changed,
            lost: self.lost,
            compacted,
            digest: digest.as_deref(),
        };
        let head = masked(&text::head(&selection, &frame));
        let handed = (!counted).then(|| Handed {
            from: self.from,
            to: self.to,
            profile: self.profile,
            kept: count(selection.kept()),
            total: count(selection.total),
            file,
            lost: self.lost,
            compacted: self.digest.as_ref().map(|(n, _)| *n).filter(|_| self.compacted),
        });
        Built { head, handed }
    }
}

/// Whether the entry at `seq` is told as background: after `after`, before `until`.
fn told(seq: u64, after: u64, until: Option<u64>) -> bool {
    seq > after && until.is_none_or(|u| seq < u)
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Write the whole conversation to `path`: its path for the agent, or
/// `None` when it could not be written (the handoff goes without it).
fn write(path: &Path, text: &str) -> Option<String> {
    let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(path, text));
    match written {
        Ok(()) => Some(path.display().to_string()),
        Err(err) => {
            tracing::warn!(%err, path = %path.display(), "the handed conversation was not written");
            None
        }
    }
}

/// The project's rules for an agent on `to`, when `cwd` lacks its CLI's
/// own file and has another CLI's.
fn rules(cwd: &Path, to: Provider) -> Option<Rules> {
    if cwd.join(handoff::own_rules(to)).exists() {
        return None;
    }
    handoff::foreign_rules(to).iter().find_map(|name| {
        let path = cwd.join(name);
        let text = std::fs::read_to_string(&path).ok()?;
        Some(Rules { path: path.display().to_string(), text })
    })
}

/// What of `parts` goes within `budget`, counted for the journal's mark.
fn counted(parts: &[Part], budget: usize) -> (u32, u32) {
    let selection = select::select(parts, budget);
    (count(selection.kept()), count(selection.total))
}

impl Slot {
    /// Whether what is said now goes with a handoff (or waits for one being
    /// made): the sessions are swapped and no agent of the new CLI runs yet.
    pub(super) fn hands_over(&self) -> bool {
        self.handing_wait.is_some() || (self.agent.is_none() && self.resolving.is_none() && self.info.handing.as_ref().is_some_and(|h| h.after.is_some()))
    }

    /// Keep `said` for the new agent and make its handoff, unless that is
    /// under way: the journal's mark goes before the message.
    /// A dispatcher's digest tells what came before it, with its `tasks`
    /// ([`super::compact`]).
    pub(super) fn hand_over(&mut self, said: Said, tasks: Vec<String>, store: &crate::journal::Store, inbox: &std::sync::mpsc::Sender<Msg>) {
        self.queued.push(said);
        if self.handing_wait.is_some() {
            return;
        }
        let Some(handing) = self.info.handing.clone() else { return };
        // What a digest covers is told by it, and only the rest part by part.
        let since = handing.after.unwrap_or(0);
        let digest = self.info.compaction.as_ref().filter(|c| c.any() && (c.upto > since || handing.compacted == Some(c.digest)));
        let after = digest.map_or(since, |c| c.upto);
        let digest = digest.map(|c| (c.digest, super::compact::files::dir(&store.files_dir(self.info.id))));
        let budget = handoff::budget(self.info.profile.is_none().then_some(SUBSCRIPTION_WINDOW));
        let last = self.journal.last_seq();
        let remote = nova_agent::remote::of(&self.info.cwd).is_some();
        let file = (!remote).then(|| store.files_dir(self.info.id).join(format!("handoff-{last}.md")));
        // The journal's window holds all it needs: counted here, the mark
        // goes before the message; else the writer thread counts it, and
        // the messages wait for the mark to be journaled after it.
        let until = handing.until;
        let told = |e: &&Entry| told(e.seq, after, until);
        let entries = self.journal.covers(after).then(|| self.journal.entries().iter().filter(told).cloned().collect::<Vec<_>>());
        // With a digest the mark says what the writer thread made of it, so it counts.
        let counts = entries.is_some() && digest.is_none();
        if !counts {
            self.after_mark = Some(Vec::new());
        }
        if let Some(entries) = entries.as_ref().filter(|_| counts) {
            let parts = parts::of(entries);
            if !parts.is_empty() {
                let (kept, total) = counted(&parts, budget);
                let handed = Handed {
                    from: handing.from,
                    to: self.info.provider,
                    profile: self.info.profile.clone(),
                    kept,
                    total,
                    file: file.as_ref().map(|f| f.display().to_string()),
                    lost: handing.lost,
                    compacted: None,
                };
                self.record(Item::Handoff { handed });
            }
        }
        let job = Job {
            entries,
            journal: self.journal.path(),
            after,
            until,
            lost: handing.lost,
            from: handing.from,
            to: self.info.provider,
            profile: self.info.profile.clone(),
            budget,
            cwd: (!remote).then(|| PathBuf::from(&self.info.cwd)),
            file,
            counted: counts,
            // After NovaOS compacted the chat no session of any CLI holds what came before.
            since: if handing.compacted.is_some() { 0 } else { since },
            digest,
            tasks,
            compacted: handing.compacted.is_some(),
        };
        self.generation += 1;
        self.handing_wait = Some(self.generation);
        let (id, generation, inbox) = (self.info.id, self.generation, inbox.clone());
        store.after(move || drop(inbox.send(Msg::Handoff(id, generation, job.run()))));
    }

    /// Journal a message said: after the handoff's mark when that is yet
    /// to come.
    pub(super) fn record_said(&mut self, item: Item) {
        match &mut self.after_mark {
            Some(waiting) => waiting.push(item),
            None => self.record(item),
        }
    }

    /// Journal what waited for the handoff's mark.
    pub(super) fn record_waiting(&mut self) {
        for item in self.after_mark.take().unwrap_or_default() {
            self.record(item);
        }
    }

    /// Give up waiting for the handoff, if that is under way: the messages
    /// said meanwhile are not sent (they stay in the journal), and the turn
    /// ends with `why`. Returns whether it was.
    pub(super) fn drop_handing(&mut self, why: &str) -> bool {
        if self.handing_wait.is_none() {
            return false;
        }
        self.stop();
        self.record(Item::Agent { event: Event::TurnFinished { ok: false, error: Some(why.into()) } });
        true
    }
}

impl Hub {
    /// Session `id`'s handoff is made (for `generation`): the new agent
    /// starts with it ahead of the first message said meanwhile.
    pub fn on_handoff(&mut self, id: u64, generation: u32, built: Built, now: Instant) {
        let settings = self.dispatcher_settings_store();
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.handing_wait != Some(generation) {
            return;
        }
        slot.handing_wait = None;
        if let Some(handed) = built.handed {
            slot.record(Item::Handoff { handed });
        }
        slot.record_waiting();
        if let Some(first) = slot.queued.first_mut().filter(|_| !built.head.is_empty()) {
            first.text = text::told(&built.head, &first.text);
        }
        let started = if slot.needs_profile() {
            // Its key is read next; what was said starts the agent then.
            slot.read_profile(&self.resolver, &self.serve, &self.inbox, now)
        } else {
            let queued = std::mem::take(&mut slot.queued);
            slot.wake(&self.models, &self.inbox, settings.clone(), &self.ready).and_then(|()| {
                queued.iter().try_for_each(|said| slot.say_now(said)).map_err(|e| e.to_string())
            })
        };
        match started {
            Ok(()) => {
                slot.works(now);
            }
            Err(message) => {
                tracing::warn!(id, "the new agent did not start: {message}");
                slot.stop();
                slot.record(Item::Agent { event: Event::TurnFinished { ok: false, error: Some(message) } });
                self.store.save(&slot.info, false);
                slot.cool();
            }
        }
        self.tell_watchers();
    }
}
