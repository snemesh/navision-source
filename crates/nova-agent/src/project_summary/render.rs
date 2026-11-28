// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Compact tool text shared by the dispatcher and secretary. Every evidence reference can be read on its own.

use super::{Evidence, ProjectSummary, Task};
use std::fmt::Write;

impl ProjectSummary {
    pub fn render(&self) -> String {
        let view = if self.full { "Full snapshot" } else { "Changes" };
        let scope = if self.project.is_some() { self.name.as_str() } else { "System dispatcher's tasks" };
        let mut out = format!("{view} · {scope} · as of {} Unix ms · version {}", self.as_of, self.version);
        if let Some(board) = &self.board {
            let _ = write!(out, "\nBoard revision {}", board.revision);
            field(&mut out, "goal", &board.goal);
            if board.hidden { out.push_str(" · goal hidden"); }
        }
        for w in &self.works {
            let _ = write!(out, "\n{} · {}", w.id, w.stand.english());
            field(&mut out, "title", &w.title);
            if let Some(id) = w.session { let _ = write!(out, " · task {id}"); }
            field(&mut out, "goal", &w.goal);
            field(&mut out, "accepted when", &w.done_when);
            field(&mut out, "after", &w.after.join(", "));
            field(&mut out, "owns", &w.owns.join(", "));
            if let Some(n) = &w.judgment { let _ = write!(out, " · archived ledger note at {}: {}", n.at, n.text); }
            if w.hidden { out.push_str(" · words hidden"); }
        }
        for n in &self.notes {
            let _ = write!(out, "\nBoard note #{} · {} · {}", n.id, n.kind.word(), n.at);
            field(&mut out, "for", &n.for_items.join(", "));
            if n.hidden { out.push_str(" · words hidden"); } else { field(&mut out, "note", &n.text); }
        }
        for t in &self.tasks { t.render(&mut out); }
        for id in &self.removed_tasks { let _ = write!(out, "\nTask {id} left this view"); }
        for id in &self.removed_works { let _ = write!(out, "\nWork {id} left the board"); }
        for id in &self.removed_notes { let _ = write!(out, "\nBoard note #{id} no longer stands"); }
        if !self.full && self.board.is_none() && self.works.is_empty() && self.notes.is_empty() && self.tasks.is_empty()
            && self.removed_tasks.is_empty() && self.removed_works.is_empty() && self.removed_notes.is_empty() {
            out.push_str("\nNo changes.");
        }
        out
    }
}

fn field(out: &mut String, label: &str, value: &str) {
    if !value.is_empty() { let _ = write!(out, " · {label}: {value}"); }
}

impl Task {
    fn render(&self, out: &mut String) {
        let _ = write!(out, "\nTask {} · {:?} · updated {} · journal #{}", self.id, self.state, self.updated, self.journal_seq);
        if let Some(s) = self.status { let _ = write!(out, " · ledger {}", s.word()); }
        if self.waits || self.pending != 0 { let _ = write!(out, " · waits for the user ({} pending cards)", self.pending); }
        if self.hidden {
            out.push_str(" · words hidden");
            return;
        }
        field(out, "title", &self.title);
        field(out, "worktree branch", &self.branch);
        field(out, "goal", &self.goal);
        field(out, "accepted when", &self.done_when);
        if let Some(n) = &self.judgment { let _ = write!(out, " · ledger note at {}: {}", n.at, n.text); }
        if let Some(q) = &self.ask { field(out, "asks", q); }
        field(out, "next", &self.next);
        for (name, record) in [("turn", &self.turn), ("command", &self.command), ("recorded edit", &self.diff)] {
            if let Some(e) = record { evidence(out, self.id, name, e); }
        }
        if self.turn.is_none() && self.command.is_none() && self.diff.is_none() && self.judgment.is_none() {
            out.push_str(" · result unknown");
        }
    }
}

fn evidence(out: &mut String, id: u64, name: &str, e: &Evidence) {
    let status = match e.ok { Some(true) => " succeeded", Some(false) => " failed", None => "" };
    let _ = write!(out, "\n  {name}{status} at {} [task_status(id={id}, seq={})] {}", e.at, e.seq, e.text);
}
