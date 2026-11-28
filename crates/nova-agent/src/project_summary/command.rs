// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A short, attributable observation from a task's journal. A command's
//! outcome says what happened to that command; acceptance belongs to the ledger.

use crate::{wire::{Entry, Item}, Event, Tool};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A journal fact with its original entry number and recording time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub seq: u64,
    pub at: i64,
    pub ok: Option<bool>,
    pub text: String,
}

/// One line of the command and one of its output fit inside the two short
/// quotes a reader sees in a notification. The journal keeps both in full.
const QUOTE: usize = 100;

/// Last completed shell command of the current turn, in completion order.
/// Match on call id: parallel tools need not finish in their starting order.
pub fn last_command(entries: &[Entry], displayed: impl Fn(&str) -> String) -> Option<Evidence> {
    let start = entries.iter().rposition(|e| matches!(e.item, Item::User { .. } | Item::Agent { event: Event::TurnStarted }));
    let mut commands = HashMap::new();
    let mut last = None;
    for entry in &entries[start.map_or(0, |i| i + 1)..] {
        match &entry.item {
            Item::Agent { event: Event::ToolStarted { id, tool: Tool::Command { command, .. } } } => {
                commands.insert(id, command);
            }
            Item::Agent { event: Event::ToolStarted { id, .. } } => { commands.remove(id); }
            Item::Agent { event: Event::ToolFinished { id, ok, output } } => {
                if let Some(command) = commands.remove(id) {
                    last = Some((entry, command, *ok, output));
                }
            }
            _ => {}
        }
    }
    let (entry, command, ok, output) = last?;
    let command = quote(&displayed(command.trim_start().lines().next().unwrap_or_default()));
    let output = quote(&displayed(output.trim_end().lines().next_back().unwrap_or_default().trim()));
    let mut text = format!("$ {command}");
    if !output.is_empty() {
        text.push_str(" → ");
        text.push_str(&output);
    }
    Some(Evidence { seq: entry.seq, at: entry.at, ok: Some(ok), text })
}

fn quote(line: &str) -> String {
    crate::cut(line, QUOTE).chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(seq: u64, event: Event) -> Entry {
        Entry { seq, at: seq as i64 * 10, item: Item::Agent { event } }
    }

    fn start(seq: u64, id: &str, command: &str) -> Entry {
        agent(seq, Event::ToolStarted { id: id.into(), tool: Tool::Command { command: command.into(), cwd: None } })
    }

    fn finish(seq: u64, id: &str, ok: bool, output: &str) -> Entry {
        agent(seq, Event::ToolFinished { id: id.into(), ok, output: output.into() })
    }

    #[test]
    fn completion_links_the_right_parallel_command_and_preserves_failure() {
        let mut entries = vec![start(1, "a", "cargo test\nnext"), start(2, "b", "ls"), finish(3, "b", true, "file"),
                               finish(4, "a", false, "start\n  1 failed\n"), finish(5, "missing", true, "unrelated")];
        assert_eq!(last_command(&entries, str::to_owned), Some(Evidence { seq: 4, at: 40, ok: Some(false), text: "$ cargo test → 1 failed".into() }));
        entries.push(Entry { seq: 6, at: 60, item: Item::user("next") });
        assert_eq!(last_command(&entries, str::to_owned), None);
    }

    #[test]
    fn unfinished_or_prior_turn_work_is_never_presented_as_a_result() {
        let mut entries = vec![start(1, "a", "cargo test"), agent(2, Event::TurnStarted), finish(3, "a", true, "old result")];
        entries.push(start(4, "b", "cargo build"));
        assert_eq!(last_command(&entries, str::to_owned), None);
        entries.push(finish(5, "b", true, ""));
        assert_eq!(last_command(&entries, str::to_owned).unwrap().text, "$ cargo build");
    }

    #[test]
    fn a_long_unicode_output_stays_one_short_quote() {
        let entries = [start(1, "a", "check"), finish(2, "a", true, &"Ж".repeat(2000))];
        let record = last_command(&entries, str::to_owned).unwrap();
        assert!(record.text.ends_with('…') && record.text.chars().count() < QUOTE + 20);
    }

    #[test]
    fn masking_sees_the_original_field_even_when_its_match_crosses_the_display_cut() {
        let long = "s".repeat(QUOTE + 10);
        let entries = [start(1, "a", "check"), finish(2, "a", true, &long)];
        let record = last_command(&entries, |s| s.replace(&long, "[masked]")).unwrap();
        assert_eq!(record.text, "$ check → [masked]");
    }
}
