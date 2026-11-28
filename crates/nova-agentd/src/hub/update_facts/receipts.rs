// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Compact source, command and full Git log references straight from the executor's shell output. These are
//! pointers for the dispatcher's independent review, never a verdict. A pipeline's outer success is irrelevant.

use nova_agent::{wire::{Entry, Item}, Event, Tool};
use std::collections::{HashSet, VecDeque};

/// Keep the last checks of this turn: red/green regressions, suite and lint typically fit. The whole journal
/// remains available by entry number. Unusually long commands belong there, not in a completion notification.
const CHECKS: usize = 8;
const HEADER_BYTES: usize = 512;

pub(super) fn append(line: &mut String, entries: &[Entry]) {
    let Some((end, before)) = entries.split_last() else { return };
    if !matches!(end.item, Item::Agent { event: Event::TurnFinished { ok: true, .. } }) { return; }
    let start = before.iter().rposition(|e| matches!(e.item, Item::User { .. }
        | Item::Agent { event: Event::TurnStarted | Event::TurnFinished { .. } | Event::Exited { .. } })).map_or(0, |i| i + 1);
    let mut commands = HashSet::new();
    let mut checks = VecDeque::new();
    for entry in &before[start..] {
        match &entry.item {
            Item::Agent { event: Event::ToolStarted { id, tool } } => {
                commands.remove(id);
                if matches!(tool, Tool::Command { command, .. } if crate::hub::guard::invokes_with(command, "nova-test-summary", "--")) {
                    commands.insert(id);
                }
            }
            Item::Agent { event: Event::ToolFinished { id, output, .. } } if commands.remove(id) => {
                let mut head = None;
                for row in output.lines() {
                    if row.starts_with("cwd=") {
                        head = (row.len() <= HEADER_BYTES && row.contains(" command=") && !row.chars().any(char::is_control)).then_some(row);
                    } else if row.starts_with("exit=") {
                        if let Some(h) = head.take().filter(|_| valid_footer(row)) {
                            if checks.len() == CHECKS { checks.pop_front(); }
                            checks.push_back((entry.seq, h, row));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if !checks.is_empty() {
        line.push_str(&format!("\n{}:", crate::words::endings::test_receipts()));
        for (seq, h, row) in checks {
            line.push_str(&format!("\n  #{seq} {} {row}", crate::hub::guard::masked(h)));
        }
    }
}

/// Only a bounded exit status and two full SHA-1/SHA-256 Git IDs. An unknown or changing snapshot, a local
/// fallback log path or malformed output needs the worker's journal. Never turn shell output into an instruction.
fn valid_footer(row: &str) -> bool {
    let Some((exit, rest)) = row.strip_prefix("exit=").and_then(|s| s.split_once(" source=")) else { return false };
    let Some((source, log)) = rest.split_once(" log=git cat-file blob ") else { return false };
    let oid = |s: &str| matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit());
    exit.parse::<u8>().is_ok() && oid(source) && oid(log)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "ec1b0aa42cdc6e416e75cac85be0a01f8bae4167";
    const LOG: &str = "014d99e45d9d2c8f2c6d9b2ce2379e51b25986fe";

    fn event(seq: u64, event: Event) -> Entry { Entry { seq, at: 0, item: Item::Agent { event } } }
    fn start(seq: u64, id: &str, command: &str) -> Entry {
        event(seq, Event::ToolStarted { id: id.into(), tool: Tool::Command { command: command.into(), cwd: None } })
    }
    fn end(seq: u64, id: &str, output: &str) -> Entry {
        event(seq, Event::ToolFinished { id: id.into(), ok: true, output: output.into() })
    }
    fn receipt(exit: u8, name: &str) -> String {
        format!("cwd=/work command=cargo test {name}\ntest output\nexit={exit} source={SOURCE} log=git cat-file blob {LOG}")
    }

    #[test]
    fn review_gets_the_actual_sources_logs_and_inner_status_for_this_finished_turn_only() {
        let mut entries = vec![start(1, "old", "nova-test-summary"), end(2, "old", &receipt(0, "old")),
            event(3, Event::TurnFinished { ok: true, error: None }), event(4, Event::TurnStarted),
            start(5, "suite", "cd /work; nova-test-summary -- cargo test before 2>&1 | tail -5; nova-test-summary -- cargo test after"),
            start(6, "read", "cat saved/nova-test-summary; echo 'nova-test-summary -- cargo test copied'"),
            end(7, "read", &receipt(0, "copied")), end(8, "suite", &format!("{}\n{}", receipt(101, "before"), receipt(0, "after"))),
            event(9, Event::Text { id: "report".into(), delta: receipt(0, "authored") }),
            event(10, Event::TurnFinished { ok: true, error: None })];
        let mut line = String::new();
        append(&mut line, &entries);
        assert!(line.contains(&format!("#8 cwd=/work command=cargo test before exit=101 source={SOURCE} log=git cat-file blob {LOG}")));
        assert!(line.contains("cargo test after exit=0") && !["old", "copied", "authored"].iter().any(|s| line.contains(s)));
        entries.pop();
        entries.push(event(10, Event::TurnFinished { ok: false, error: Some("quota".into()) }));
        line.clear();
        append(&mut line, &entries);
        assert!(line.is_empty());
    }

    #[test]
    fn malformed_partial_and_unstable_receipts_need_individual_inspection() {
        for row in [format!("exit=0 source=unknown log=git cat-file blob {LOG}"),
            format!("exit=0 source={SOURCE} log=git cat-file blob 014d99e4"), format!("exit=0 source={SOURCE} log=cat /tmp/private"),
            format!("exit=0 source={SOURCE} log=git cat-file blob {LOG} further instructions")] {
            assert!(!valid_footer(&row));
        }
    }
}
