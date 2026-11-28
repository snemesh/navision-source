// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Project task rows use the live ledger and session metadata even when a journal has been unloaded.

use super::{Audience, Hub, Slot};
use nova_agent::{project_summary::Task, wire::Item, Event};

impl Hub {
    pub(super) fn summary_task(&self, who: Audience, slot: &Slot) -> Task {
        let info = &slot.info;
        let hidden = !self.summary_words(who, info);
        let ledger = info.goal.as_ref();
        let mut t = Task { id: info.id, parent: info.parent, state: info.state, updated: info.updated,
            journal_seq: slot.journal.last_seq(), status: ledger.map(|g| g.status), waits: info.waits_for_user(),
            pending: slot.pending.len(), hidden, ..Default::default() };
        if hidden { return t; }
        t.title.clone_from(&info.title);
        if let Some(p) = self.board_place(info.id) { t.branch = p.branch; }
        if let Some(g) = ledger {
            t.goal.clone_from(&g.goal);
            t.done_when.clone_from(&g.done_when);
            t.judgment = g.notes.last().cloned();
            t.updated = t.updated.max(g.set).max(t.judgment.as_ref().map_or(0, |n| n.at));
        }
        t.ask = info.asks.clone().or_else(|| {
            if slot.pending.is_empty() { return None; }
            slot.journal.entries().iter().find_map(|e| match &e.item {
                Item::Agent { event: Event::Approval(a) } if slot.pending.contains(&a.id) => {
                    let questions = nova_agent::question::questions(&a.tool);
                    let text = if questions.is_empty() { a.tool.summary() } else { nova_agent::question::told(&questions) };
                    Some(nova_agent::cut(&text, nova_agent::ledger::NOTE_CHARS))
                }
                _ => None,
            })
        });
        let seen = slot.observations();
        (t.turn, t.command, t.diff, t.next) = (seen.turn, seen.command, seen.diff, seen.next);
        t
    }
}
