// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The concrete result that accompanies a task's news when the dispatcher
//! has a decision to make. Looking at it starts no CLI and reads no file.

use super::{door, updates, Hub};
use nova_agent::wire::{Role, State};

mod receipts;

impl Hub {
    /// A single completed task's report can go straight into its dispatcher's review. Render it at delivery:
    /// a task may already have a new turn, or its journal may have cooled while its dispatcher was busy.
    pub(super) fn review_line(&self, dispatcher: u64, task: u64, seq: u64) -> Option<String> {
        let slot = self.sessions.get(&task)?;
        if slot.info.role != Role::Chat || slot.info.parent != Some(dispatcher) || !matches!(slot.info.state, State::Idle | State::Asleep) {
            return None;
        }
        if !slot.has_finished_report(seq) { return None; }
        let brief = slot.brief_cut(nova_agent::ANSWER_TEXT);
        // Past the same bound as task_status the preview stays compact; that report needs an explicit read.
        if brief.text_cut { return None; }
        let line = updates::line_resting(&brief, Some(slot), Some(&slot.info.cwd));
        let mut line = self.with_update_facts(dispatcher, task, self.with_goal(dispatcher, task, line));
        // The exact completed report of its own task only, never a shared preview, question or retry.
        if slot.jobs_running() == 0 { receipts::append(&mut line, slot.journal.entries()); }
        Some(line)
    }

    pub(super) fn with_update_facts(&self, reader: u64, task: u64, line: String) -> String {
        let Some((reader, task)) = self.sessions.get(&reader).zip(self.sessions.get(&task)) else { return line };
        if !door::words_allowed(&task.info, &reader.info, task.info.parent == Some(reader.info.id)) {
            return line;
        }
        let Some(record) = task.current_command() else { return line };
        let observation = match record.ok {
            Some(true) => crate::words::endings::command_ok(record.seq, &record.text),
            Some(false) => crate::words::endings::command_failed(record.seq, &record.text),
            None => return line,
        };
        format!("{line}\n  {observation}")
    }
}
