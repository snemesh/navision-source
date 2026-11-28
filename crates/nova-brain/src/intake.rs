// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Taking in what the service sent, without waiting: its answers, the
//! shown session's journal entries as they stream (and those of a session
//! still being created), a lost connection; the window's other workers
//! (pastes, «Разговор», the model list, the profiles' jobs); and from all
//! that, the approvals still waiting for an answer.

use crate::io::{Req, Res};
use crate::{follow, BrainApp, Decision, Entry, Event, Item};
use std::sync::{atomic::Ordering, mpsc::TryRecvError};

impl BrainApp {
    /// Take in what the service sent. Never waits. True when something changed.
    pub fn pump(&mut self) -> bool {
        let mut changed = false;
        loop {
            let res = match self.res.try_recv() {
                Ok(res) => res,
                Err(_) => break,
            };
            changed = true;
            self.on_res(res);
        }
        let mut lost = false;
        if let Some(entries) = &self.entries {
            let mut got = Vec::new();
            loop {
                match entries.try_recv() {
                    Ok(e) => got.push(e),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        lost = true;
                        break;
                    }
                }
            }
            for (id, entry) in got {
                changed = true;
                self.on_entry(id, entry);
            }
        }
        if lost {
            // The service went away (a restart, most likely): the worker
            // waits for it to come back, connects again and re-attaches.
            self.entries = None;
            self.status = Some(crate::words::chat::link_lost().into());
            self.ask(Req::Reconnect);
            changed = true;
        }
        changed |= self.take_listing();
        changed |= self.take_side();
        changed |= self.take_refresh();
        changed |= self.take_reclaim();
        changed |= self.take_board();
        changed |= self.take_erased();
        changed |= self.take_pastes();
        changed |= self.pump_talk();
        changed |= self.menu.take();
        changed |= self.take_project_agents();
        changed |= self.changes.take(self.current);
        changed |= self.pasts.take();
        changed |= self.take_shelf();
        changed |= self.take_forge();
        changed |= self.take_review();
        // What goes by itself reads the branch after each turn, a pane open or not.
        if self.forge.autopilot.on(self.current) {
            self.want_forge();
        }
        changed |= self.take_preview();
        changed |= self.take_pick();
        changed |= self.take_kit();
        changed |= self.take_full_access();
        while let Ok(done) = self.done.1.try_recv() {
            changed = true;
            if let Some(job) = self.profiles.done(done) {
                self.run(job);
            }
            // Keep an explicit target when it disappears; creation reports it instead of using a subscription.
            if let Some(c) = self.chosen.take() {
                self.chosen = self.profiles.list.iter().find(|p| p.named(&c.name)).cloned().or(Some(c));
            }
        }
        if changed {
            self.update_pending();
        }
        self.look_once_known();
        // A followed list tells such news by itself.
        if std::mem::take(&mut self.list_wanted) && !self.listing.live {
            self.ask(Req::List);
        }
        changed
    }

    pub(crate) fn on_res(&mut self, res: Res) {
        match res {
            Res::Sessions(list, limits) => {
                self.limits = limits;
                // The followed list sets it: this answer may be older ([`crate::listing`]).
                if !self.listing.live {
                    let old = std::mem::replace(&mut self.sessions, list);
                    self.talk.companions.clear();
                    self.keep_companions_out(&[]);
                    self.side_listed(&old);
                    self.resume_talk();
                    self.queue_changed();
                }
                if self.status.as_deref().is_some_and(crate::words::chat::is_link_trouble) {
                    self.status = None;
                }
            }
            Res::Dispatcher(id) => self.dispatcher_found(id),
            Res::Companion(of, id) => self.companion_found(of, id),
            Res::NotMade { companion_of, why } => self.talk_not_made(companion_of, why),
            Res::Created(id) => {
                self.new_project = None;
                self.new_login = None;
                self.inherit_task_executor = false;
                self.starting = false;
                // Another chat picked while this one was being made stays shown: the worker attaches it after this one.
                if self.current.is_some_and(|picked| picked != id) {
                    self.stray.clear();
                    return;
                }
                self.current = Some(id);
                self.armed.clear();
                let stray = std::mem::take(&mut self.stray);
                for (sid, entry) in stray {
                    self.on_entry(sid, entry);
                }
            }
            Res::Attached { id, last_seq, pending } => {
                if self.current == Some(id) {
                    self.attached_seq = Some(last_seq);
                    self.attached_pending = pending.into_iter().collect();
                }
            }
            Res::Connected { entries, reset, .. } => {
                // Trimmed before any entry of the new connection is taken.
                if let Some((_, keep)) = reset.filter(|(id, _)| self.current == Some(*id)) {
                    self.transcript.retain(|e| e.seq <= keep);
                    self.note_seen();
                }
                self.entries = Some(entries);
            }
            // The pane's own request goes nowhere: the pane says so, the draft stays the user's.
            Res::Unsent { text, .. } if self.forge_unsent(&text) => {}
            Res::Unsent { text, attachments } => self.restore(text, attachments),
            Res::PhraseUnsent { text, attachments, error } => self.phrase_unsent(&text, attachments, &error),
            Res::Kept { branch, why, .. } => self.note_tree_kept(&branch, &why),
            Res::AtWork { id, going, working } => self.at_work_kept(id, going, working),
            Res::Project(reply) => self.project_reply(*reply),
            Res::ProjectDispatcher(id) => self.project_dispatcher_found(id),
            Res::Brief(id, brief) => self.task_briefed(id, brief.map(|b| *b)),
            Res::Asked(id, asked) => self.task_asked_words(id, asked),
            Res::AnsweredAloud { id, approval, error } => self.task_answered_aloud(id, &approval, error.as_deref()),
            Res::Archive(archive) => self.archive_read(archive),
            Res::Found(text, ids) => self.found(text, ids),
            Res::Folder { id, cwd, remake } => self.folder_looked(id, cwd, remake),
            Res::Moved { id, moved } => self.chat_moved(id, moved),
            Res::Finished(scan, reply) => self.tidy_finished_read(scan, reply),
            Res::ArchivedFinished(scan, lines) => self.tidy_archived(scan, lines),
            Res::Review(reply) => self.review_started(reply),
            Res::CloseChecked(reply) => self.close_checked(reply),
            Res::Failed(err) => {
                self.starting = false;
                // «Открыть разговор» may ask again (#1140).
                self.sidebar.want_dispatcher = false;
                self.status = Some(err);
            }
        }
    }

    /// The last sequence already present when the current session was
    /// attached; None until that snapshot is known. Live continuations of
    /// its last entry can still arrive later with the same sequence.
    pub fn text_history_seq(&self) -> Option<u64> {
        self.attached_seq
    }

    pub(crate) fn on_entry(&mut self, id: u64, entry: Entry) {
        if self.current != Some(id) {
            if self.starting {
                self.stray.push((id, entry));
            }
            return;
        }
        if let Item::Agent { event } = &entry.item {
            match event {
                Event::Started { model, session, .. } => (self.model, self.model_session) = (model.clone(), session.clone()),
                Event::Limits(l) => self.heard_limits(&l.clone(), entry.at),
                Event::TurnFinished { ok, error } => {
                    self.list_wanted = true;
                    // A turn that ended here, not one read back: what next?
                    if *ok && self.attached_seq.is_some_and(|at| entry.seq > at) {
                        self.want_next(id);
                    }
                    self.changes.stale();
                    self.forge.stale();
                    self.preview.launches.stale();
                    // The CLI lost its sign-in: the composer says so once it is asked.
                    if !ok && error.as_deref().is_some_and(crate::agents::says_signed_out) {
                        self.menu.agents.ask(&self.wake);
                    }
                }
                Event::ToolFinished { .. } => self.changes.stale(),
                Event::TurnStarted | Event::Approval(_) | Event::Exited { .. } => self.list_wanted = true,
                _ => {}
            }
        }
        if follow::merge(&mut self.transcript, entry) {
            self.note_seen();
        }
    }

    /// Tell the worker the transcript's last seq.
    pub(crate) fn note_seen(&self) {
        self.seen.store(self.transcript.last().map_or(0, |e| e.seq), Ordering::Relaxed);
    }

    /// Approvals still waiting: those the service listed on attach and
    /// those asked since, minus the answered ones. An answer answers only
    /// the latest card of its id before it ([`crate::answers`]).
    pub(crate) fn update_pending(&mut self) {
        let Some(last) = self.attached_seq else { return };
        let mut pending = self.attached_pending.clone();
        for e in &self.transcript {
            if let Item::Agent { event: Event::Approval(a) } = &e.item {
                if e.seq > last {
                    pending.insert(a.id.clone());
                }
            }
        }
        let answered = crate::answers::answered(&self.transcript);
        pending.retain(|a| !answered.contains(a));
        // Answered here: that card, not a later one of the same id.
        pending.retain(|a| self.answered.get(a).is_none_or(|&card| crate::answers::last_card(&self.transcript, a).is_some_and(|c| c > card)));
        // A finished turn or a stopped agent leaves nothing of its CLI's to
        // answer; the service's own questions stay (a dispatcher's ask to
        // archive, a command out of the cage: `nova_agent::archive_ask`).
        if let Some(e) = self.transcript.iter().rev().find(|e| matches!(e.item, Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } | Event::Approval(_) })) {
            if !matches!(e.item, Item::Agent { event: Event::Approval(_) }) {
                pending.retain(|a| nova_agent::archive_ask::outlives_turn(a));
            }
        }
        self.armed.track(&pending, std::time::Instant::now());
        self.pending = pending;
    }

    /// Whether the latest card of `approval` is a program's own question to the person ([`crate::elicit`]).
    pub(crate) fn asks_person(&self, approval: &str) -> bool {
        self.transcript.iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::Approval(a) } if a.id == approval => Some(crate::elicit::read(&a.tool).is_some()),
            _ => None,
        }) == Some(true)
    }

    /// The card of `approval` is answered here: remembered until the
    /// journal says so.
    pub(crate) fn note_answered(&mut self, approval: &str) {
        let card = crate::answers::last_card(&self.transcript, approval).unwrap_or(0);
        self.answered.insert(approval.to_string(), card);
    }

    /// Whether the card of `approval` at entry `seq` waits for an answer:
    /// its id waits, and no later card of the same id took its place.
    pub fn waits(&self, approval: &str, seq: u64) -> bool {
        self.pending.contains(approval) && crate::answers::last_card(&self.transcript, approval).is_none_or(|last| last == seq)
    }

    /// The words that answered the card of `approval` at entry `seq` aloud, when it was answered so.
    pub fn voiced(&self, approval: &str, seq: u64) -> Option<&str> {
        crate::answers::voiced(&self.transcript, approval, seq)
    }

    /// Whether the card of `approval` at entry `seq` was answered in Claude's app.
    pub fn answered_elsewhere(&self, approval: &str, seq: u64) -> bool {
        crate::answers::elsewhere(&self.transcript, approval, seq)
    }

    /// The answer to the card of `approval` at entry `seq`, when it was answered.
    pub fn answer_of(&self, approval: &str, seq: u64) -> Option<Decision> {
        crate::answers::answer_of(&self.transcript, approval, seq)
    }

    /// How tool call `id` ended: `(ok, output)`, or `None` while it runs.
    pub fn tool_result(&self, id: &str) -> Option<(bool, &str)> {
        self.transcript.iter().find_map(|e| match &e.item {
            Item::Agent { event: Event::ToolFinished { id: t, ok, output } } if t == id => Some((*ok, output.as_str())),
            _ => None,
        })
    }
}
