// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The last confirmed turn, command output and recorded edit, each with its journal address. A completed
//! turn checkpoints just these short records. Cold legacy journals remain readable by address without a bulk load.

use super::{Hub, Slot};
use crate::{actor::Msg, journal::Store};
use nova_agent::{project_summary::{last_command, Evidence}, wire::{Entry, Item, Role}, Event, PlanStatus, Tool};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Observed {
    profile: Option<String>,
    through: u64,
    pub(super) turn: Option<Evidence>,
    pub(super) command: Option<Evidence>,
    /// Whether that command finished in the current turn, so its outcome can accompany this turn's news.
    current_command: bool,
    pub(super) diff: Option<Evidence>,
    pub(super) next: String,
}

impl Slot {
    pub(super) fn observations(&self) -> Observed {
        let end = self.journal.last_seq();
        let mut seen = self.evidence.clone();
        if seen.profile != self.info.profile {
            // Facts from a session's previous model server are not fresh records of its new one.
            seen = Observed { profile: self.info.profile.clone(), through: seen.through, ..Default::default() };
        }
        let entries = self.journal.entries();
        let from = entries.partition_point(|e| e.seq <= seen.through);
        let new = &entries[from..];
        if new.is_empty() { return seen; }
        if let Some(turn) = new.iter().rposition(|e| matches!(e.item, Item::Agent { event: Event::TurnFinished { .. } | Event::Error(_) })) {
            let at = from + turn;
            seen.turn = turn_result(&entries[..=at]);
        }
        if new.iter().any(|e| matches!(e.item, Item::User { .. } | Item::Agent { event: Event::TurnStarted | Event::ToolFinished { .. } })) {
            let command = last_command(entries, super::super::guard::masked);
            seen.current_command = command.is_some();
            if let Some(result) = command.filter(|c| c.seq > seen.through) { seen.command = Some(result); }
        }
        if let Some(edit) = new.iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::ToolStarted { tool: Tool::Edit { path, diff, files }, .. } }
                if diff.is_some() || !files.is_empty() =>
                    Some(Evidence { seq: e.seq, at: e.at, ok: None,
                        text: nova_agent::cut(&super::super::guard::masked(path), nova_agent::board::TITLE_CHARS) }),
            _ => None,
        }) { seen.diff = Some(edit); }
        if let Some(plan) = self.journal.plan() {
            let next = plan.iter().find(|i| i.status == PlanStatus::InProgress).or_else(|| plan.iter().find(|i| i.status == PlanStatus::Pending));
            seen.next = next.map_or_else(String::new, |i| nova_agent::cut(&super::super::guard::masked(&i.text), nova_agent::ledger::NOTE_CHARS));
        }
        seen.through = end;
        seen
    }

    /// Only a command in this turn can be its news. A cold task's clock and model profile must still match.
    pub(in crate::hub) fn current_command(&self) -> Option<Evidence> {
        let entries = self.journal.entries();
        if self.journal.is_loaded() || !entries.is_empty() {
            return last_command(entries, super::super::guard::masked);
        }
        if self.evidence.current_command && self.evidence.through == self.journal.last_seq() && self.evidence.profile == self.info.profile {
            self.evidence.command.clone()
        } else {
            None
        }
    }

    /// A brief may still show an earlier answer when the CLI ends a new background turn without words.
    /// Expand only the answer we observed in this exact turn, while its journal is still here.
    pub(in crate::hub) fn has_finished_report(&self, seq: u64) -> bool {
        self.journal.entries().last().is_some_and(|e| e.seq == seq) && self.evidence.profile == self.info.profile
            && self.evidence.turn.as_ref().is_some_and(|e| e.seq == seq && e.ok == Some(true) && !e.text.is_empty())
    }

    /// End-of-turn only. The journal's writer orders its durable rows before the derived cache file.
    pub(in crate::hub) fn keep_observations(&mut self, store: &Store) {
        if self.info.role != Role::Chat { return; }
        let seen = self.observations();
        if seen == self.evidence { return; }
        let path = record_path(&self.journal.path());
        match serde_json::to_vec(&seen) {
            Ok(bytes) => store.save_record(path, bytes),
            Err(err) => tracing::warn!(id = self.info.id, %err, "could not encode the project summary record"),
        }
        self.evidence = seen;
    }

    fn restore_observations(&mut self, seen: Observed) {
        if seen.through <= self.journal.last_seq() && seen.through >= self.evidence.through && seen.profile == self.info.profile {
            self.evidence = seen;
        }
    }

    /// Boot only, before the actor starts; old sessions have no index.
    pub(in crate::hub) fn load_observations(&mut self) {
        if self.info.role != Role::Chat || self.journal.last_seq() == 0 { return; }
        if let Some(s) = read(&record_path(&self.journal.path())) { self.restore_observations(s); }
    }
}

impl Hub {
    /// On reopen, the small derived file is read on the writer and installed only if still current.
    pub(in crate::hub) fn reopen_observations(&self, id: u64) {
        let slot = &self.sessions[&id];
        if slot.info.role != Role::Chat || slot.journal.last_seq() == 0 { return; }
        let (path, inbox) = (record_path(&slot.journal.path()), self.inbox.clone());
        self.store.after(move || {
            if let Some(seen) = read(&path) { let _ = inbox.send(Msg::ProjectRecordRestored(id, Box::new(seen))); }
        });
    }

    pub(crate) fn on_project_record(&mut self, id: u64, seen: Observed) {
        if let Some(slot) = self.sessions.get_mut(&id) { slot.restore_observations(seen); }
    }
}

fn read(path: &Path) -> Option<Observed> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(err) => { tracing::warn!(%err, path = %path.display(), "could not read a project summary record"); return None; }
    };
    serde_json::from_slice(&bytes).map_err(|err| tracing::warn!(%err, path = %path.display(), "invalid project summary record")).ok()
}

fn record_path(journal: &Path) -> PathBuf {
    journal.with_extension("").join("summary.json")
}

/// The last answer within this finished turn. An earlier turn's answer cannot support a later outcome.
pub(super) fn turn_result(entries: &[Entry]) -> Option<Evidence> {
    let last = entries.last()?;
    let (ok, text) = match &last.item {
        Item::Agent { event: Event::Error(e) } => (Some(false), e.as_str()),
        Item::Agent { event } if event.is_stop() => (None, "stopped"),
        Item::Agent { event: Event::TurnFinished { ok: false, error } } => (Some(false), error.as_deref().unwrap_or("")),
        Item::Agent { event: Event::TurnFinished { ok: true, .. } } => {
            let answer = entries[..entries.len()-1].iter().rev().take_while(|e| !matches!(e.item,
                Item::User { .. } | Item::Agent { event: Event::TurnStarted | Event::TurnFinished { .. } })).find_map(|e| match &e.item {
                    Item::Agent { event: Event::Text { delta, .. } } if !delta.trim().is_empty() && !nova_agent::wire::is_silent(delta) => Some(delta.as_str()),
                    _ => None,
                });
            (Some(true), answer.unwrap_or(""))
        }
        _ => return None,
    };
    Some(Evidence { seq: last.seq, at: last.at, ok, text: nova_agent::cut(&super::super::guard::masked(text.trim()), nova_agent::ledger::NOTE_CHARS) })
}
