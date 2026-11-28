// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `ledger` and `note_goal`: the dispatcher's ledger of work
//! ([`nova_agent::ledger`]) read and written, and the goal a task is
//! started with (`start_task`'s `goal`, `done_when`).
//!
//! 2026-11-14: a task went on for two days with nothing to say what it was
//! for, so nothing said when it was over. The service keeps an entry with
//! each session (`nova-agentd`'s `hub/ledger`): the goal in the
//! dispatcher's words, what shows it reached, its status and notes. This
//! asks, writes and says; `task_status` and `chat_status` tell the entry too
//! ([`told`]).

use super::{local_clock, others::ago, state, Dispatch};
use crate::tools::{text, Tool};
use nova_agent::{
    ledger::{Change, Entry, Goal, Status},
    wire::{Message, Request},
};
use serde_json::Value;

/// The latest notes an entry's line in `ledger` tells.
const LINE_NOTES: usize = 2;

/// The latest notes `task_status` and `chat_status` tell.
const STATUS_NOTES: usize = 3;

impl Dispatch {
    pub(super) fn ledger_tools(&self, id: &str) -> Vec<Value> {
        vec![
            Tool::new(
                "ledger",
                "Your ledger of work: every open task of yours (in a project also the user's own chats in it) with the goal you \
                 wrote for it, what shows it reached, its status (open, unclear, reached, dropped), your latest notes and whether it \
                 moved since you last wrote its entry. Judge each result against its goal: reached, accept it (note_goal status \
                 reached); a finding outside the goal is new work with a goal of its own, not another round of this one. Returns at once.",
            )
            .read_only()
            .json(),
            Tool::new(
                "note_goal",
                "Write on a task's or chat's entry in your ledger; only what you name changes. The goal first, in your words, when \
                 the work begins or you take a chat up; status unclear when you asked the user what it is for, reached when the \
                 result meets the goal (the note says how you checked), dropped when it is not needed any more. A note keeps what \
                 you checked, decided and why. Returns at once.",
            )
            .arg("id", "integer", id)
            .optional("goal", "string", "What the work is for, in a sentence or two.")
            .optional("done_when", "string", "What shows the goal is reached: something you can check.")
            .optional("status", "string", "open, unclear, reached or dropped.")
            .optional("note", "string", "What you checked, decided and why.")
            .json(),
        ]
    }

    pub(super) fn ledger(&self) -> Result<Vec<Value>, String> {
        let entries = self.reply(Request::Ledger, |m| match m {
            Message::Ledger { entries } => Ok(entries),
            other => Err(Box::new(other)),
        })?;
        Ok(vec![text(said(&entries, now_ms()))])
    }

    pub(super) fn note_goal(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let status = match field(args, "status") {
            None => None,
            Some(word) => Some(Status::named(&word).ok_or_else(|| format!("status must be one of open, unclear, reached, dropped, not {word}"))?),
        };
        let change = Change { goal: field(args, "goal"), done_when: field(args, "done_when"), status, note: field(args, "note") };
        if change.is_empty() {
            return Err("nothing to write: name the goal, done_when, a status or a note".into());
        }
        let wrote = written(&change);
        self.done(Request::Goal { id, change })?;
        Ok(vec![text(format!("Wrote on {id}'s entry: {wrote}."))])
    }

    /// The goal `start_task`'s `goal` and `done_when` give new task `id`,
    /// before its first word: what to add to the tool's answer.
    pub(super) fn first_goal(&self, id: u64, args: &Value) -> String {
        let Some(goal) = field(args, "goal") else {
            return format!(" It has no goal in your ledger yet: write it with note_goal (id {id}).");
        };
        let change = Change { goal: Some(goal), done_when: field(args, "done_when"), ..Change::default() };
        match self.done(Request::Goal { id, change }) {
            Ok(_) => " Its goal is in your ledger.".into(),
            Err(err) => format!(" Its goal was not written ({err}): write it with note_goal."),
        }
    }
}

/// A text argument, trimmed; `None` when absent or blank.
fn field(args: &Value, key: &str) -> Option<String> {
    args[key].as_str().map(str::trim).filter(|t| !t.is_empty()).map(String::from)
}

/// What `change` writes, in a few words.
fn written(change: &Change) -> String {
    let mut parts = Vec::new();
    if let Some(goal) = &change.goal {
        parts.push(format!("goal «{goal}»"));
    }
    if let Some(done) = &change.done_when {
        parts.push(format!("done when «{done}»"));
    }
    if let Some(status) = change.status {
        parts.push(format!("status {}", status.word()));
    }
    if change.note.is_some() {
        parts.push("a note".into());
    }
    parts.join(", ")
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

/// The ledger as the dispatcher reads it, as of `now` (Unix ms), in the service's order.
pub(super) fn said(entries: &[Entry], now: i64) -> String {
    if entries.is_empty() {
        return "Your ledger is empty: no open task or chat you look after.".into();
    }
    let mut out = vec![format!("Your ledger ({} open):", entries.len())];
    out.extend(entries.iter().map(|e| line(e, now)));
    out.join("\n")
}

fn line(e: &Entry, now: i64) -> String {
    let title = if e.title.trim().is_empty() { "(untitled)".to_string() } else { format!("«{}»", e.title.trim()) };
    let now_state = if e.waits { "waits for the user" } else { state(e.state) };
    let whose = if e.yours { "your task" } else { "the user's own chat in the project" };
    let mut parts = vec![format!("{} {title} — {now_state}, {whose}", e.id)];
    if e.words_hidden {
        parts.push("its goal and words stay on its model server; metadata only, do not read or rewrite its goal".into());
        return parts.join("; ");
    }
    match &e.goal {
        Some(g) if !g.goal.is_empty() => {
            parts.push(format!("status {}", g.status.word()));
            parts.push(format!("goal: {}", g.goal));
            if !g.done_when.is_empty() {
                parts.push(format!("done when: {}", g.done_when));
            }
            if let Some(notes) = notes(g, LINE_NOTES) {
                parts.push(notes.join(" "));
            }
            if !g.status.open() && g.input > g.seen {
                parts.push("new user input after acceptance: read it and decide whether there is a new goal".into());
            }
        }
        Some(g) => {
            parts.push(format!("status {}, no goal yet: read it and note_goal", g.status.word()));
            if let Some(notes) = notes(g, LINE_NOTES) {
                parts.push(notes.join(" "));
            }
        }
        None => parts.push("no goal yet: read it and note_goal".into()),
    }
    if e.moved && e.goal.is_some() {
        parts.push("moved since you last wrote it".into());
    }
    parts.push(format!("began {} ({}), moved {} ({})", ago(now - e.created), local_clock(e.created), ago(now - e.updated), local_clock(e.updated)));
    parts.join("; ")
}

/// The latest `max` notes of `g` with their times, and how many came before.
fn notes(g: &Goal, max: usize) -> Option<Vec<String>> {
    if g.notes.is_empty() {
        return None;
    }
    let skip = g.notes.len().saturating_sub(max);
    let earlier = skip + g.dropped as usize;
    let head = match earlier {
        0 => "notes:".to_string(),
        n => format!("notes ({n} earlier):"),
    };
    let mut out = vec![head];
    out.extend(g.notes[skip..].iter().map(|n| format!("[{}] {}", local_clock(n.at), n.text)));
    Some(out)
}

/// Task `g`'s entry as `task_status` and `chat_status` tell it.
pub(super) fn told(g: &Goal) -> Vec<String> {
    let goal = if g.goal.is_empty() { "not written yet" } else { g.goal.as_str() };
    let mut out = vec![format!("Goal (your ledger): {goal}")];
    if !g.done_when.is_empty() {
        out.push(format!("Reached when: {}", g.done_when));
    }
    out.push(format!("Status: {}", g.status.word()));
    if !g.status.open() && g.input > g.seen {
        out.push("New user input after acceptance: decide whether it introduces a new goal; keep the previous acceptance.".into());
    }
    for previous in &g.history {
        out.push(format!("Previous goal ({}): {}; reached when: {}", previous.status.word(), previous.goal, previous.done_when));
    }
    if g.earlier_goals > 0 {
        out.push(format!("{} earlier goals remain in the chat's journal.", g.earlier_goals));
    }
    if let Some(notes) = notes(g, STATUS_NOTES) {
        let (head, rest) = notes.split_first().expect("a head");
        out.push(format!("Your {head}"));
        out.extend(rest.iter().map(|n| format!("  - {n}")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dispatch::tests::{info, said as answered, world, Fake};
    use crate::tools::ToolSet;
    use nova_agent::{ledger::Note, wire::State};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    const HOUR: i64 = 3_600_000;

    fn goal(text: &str, notes: &[&str]) -> Goal {
        let notes = notes.iter().enumerate().map(|(n, t)| Note { at: n as i64 * HOUR, text: t.to_string() }).collect();
        Goal { goal: text.into(), done_when: "PR влит".into(), notes, ..Goal::default() }
    }

    fn entry(id: u64, goal: Option<Goal>) -> Entry {
        Entry {
            id, title: format!("задача {id}"), state: State::Working, waits: false, yours: true, words_hidden: false,
            goal, moved: false, created: 0, updated: 2 * HOUR,
        }
    }

    #[test]
    fn each_work_is_a_line_with_its_goal_notes_and_whether_it_moved() {
        let judged = Entry { moved: true, ..entry(5, Some(goal("Чтобы голос не обрывался", &["a", "b", "c"]))) };
        let bare = Entry { waits: true, yours: false, ..entry(7, None) };
        let out = said(&[judged, bare], 3 * 24 * HOUR);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "Your ledger (2 open):");
        assert!(lines[1].starts_with("5 «задача 5» — working, your task; status open; goal: Чтобы голос не обрывался; done when: PR влит; notes (1 earlier): ["), "{out}");
        assert!(lines[1].contains("] b [") && lines[1].contains("] c; moved since you last wrote it; began 3 days ago ("), "{out}");
        assert!(lines[1].contains("moved since you last wrote it") && lines[1].contains("moved 2 days ago"), "{out}");
        assert!(lines[2].starts_with("7 «задача 7» — waits for the user, the user's own chat in the project; no goal yet: read it and note_goal; began"), "{out}");
        assert!(!lines[2].contains("moved since"), "{out}");
        assert!(said(&[], 0).contains("empty"));
    }

    #[test]
    fn a_hidden_goal_is_never_reported_as_missing_work() {
        let hidden = Entry { title: String::new(), words_hidden: true, yours: false, ..entry(5, None) };
        let out = said(&[hidden], 0);
        assert!(out.contains("metadata only") && !out.contains("no goal yet"), "{out}");
    }

    #[test]
    fn ledger_asks_the_service_in_its_order() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = |req: &Request| match req {
            Request::Ledger => Ok(Message::Ledger { entries: vec![entry(6, None), entry(5, Some(goal("x", &[])))] }),
            _ => Ok(Message::Ok),
        };
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1));
        let out = answered(d.call("ledger", &json!({})));
        assert!(out.find("\n6 ").unwrap() < out.find("\n5 ").unwrap(), "{out}");
        assert_eq!(*seen.lock().unwrap(), [Request::Ledger]);
    }

    #[test]
    fn note_goal_writes_what_is_named_and_refuses_an_unknown_status() {
        let (d, seen) = world(vec![]);
        let out = answered(d.call("note_goal", &json!({ "id": "5", "status": " Reached ", "note": "тест падает без починки" })));
        assert_eq!(out, "Wrote on 5's entry: status reached, a note.");
        let change = Change { status: Some(Status::Reached), note: Some("тест падает без починки".into()), ..Change::default() };
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Goal { id: 5, change }));
        let wrong = answered(d.call("note_goal", &json!({ "id": 5, "status": "done" })));
        assert!(wrong.contains("open, unclear, reached, dropped, not done"), "{wrong}");
        assert!(answered(d.call("note_goal", &json!({ "id": 5, "goal": " " }))).contains("nothing to write"));
        assert!(answered(d.call("note_goal", &json!({ "id": 1, "goal": "x" }))).contains("that is you"));
        assert_eq!(seen.lock().unwrap().len(), 1, "nothing sent for the refused ones");
    }

    #[test]
    fn ledger_and_instructions_refuse_replies_of_the_wrong_kind() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = |_: &Request| Ok(Message::Created { id: 99 });
        let d = Dispatch::new(Box::new(Fake { seen, reply: Box::new(reply) }), Some(1)).with_project(Some("p1".into()));
        for (tool, args) in [
            ("ledger", json!({})),
            ("note_goal", json!({ "id": 5, "goal": "x" })),
            ("set_project_instructions", json!({ "text": "x", "why": "y" })),
        ] {
            let out = answered(d.call(tool, &args));
            assert!(out.contains("unexpected reply"), "{tool}: {out}");
        }
        let out = d.first_goal(5, &json!({ "goal": "x" }));
        assert!(out.contains("goal was not written") && out.contains("unexpected reply"), "{out}");
    }

    #[test]
    fn start_task_writes_the_goal_before_the_first_word() {
        let (d, seen) = world(vec![]);
        let out = answered(d.call("start_task", &json!({ "task": "почини", "goal": "Голос не обрывается", "done_when": "тест зелёный" })));
        assert!(out.contains("Its goal is in your ledger."), "{out}");
        let seen = seen.lock().unwrap();
        let kinds: Vec<&str> = seen
            .iter()
            .filter_map(|r| match r {
                Request::CreateTask { .. } => Some("create"),
                Request::Goal { id: 9, .. } => Some("goal"),
                Request::Say { id: 9, .. } => Some("say"),
                _ => None,
            })
            .collect();
        assert_eq!(kinds, ["create", "goal", "say"]);
        let change = Change { goal: Some("Голос не обрывается".into()), done_when: Some("тест зелёный".into()), ..Change::default() };
        assert!(seen.contains(&Request::Goal { id: 9, change }));
        drop(seen);
        let (d, seen) = world(vec![]);
        let out = answered(d.call("start_task", &json!({ "task": "почини" })));
        assert!(out.contains("no goal in your ledger yet: write it with note_goal"), "{out}");
        assert!(!seen.lock().unwrap().iter().any(|r| matches!(r, Request::Goal { .. })));
    }

    #[test]
    fn task_status_tells_the_entry_with_its_latest_notes() {
        let mut b = crate::tools::dispatch::tests::brief(5);
        b.goal = Some(Goal { status: Status::Reached, ..goal("Голос не обрывается", &["1", "2", "3", "4"]) });
        let out = super::super::status(&b, Some(&info(5, Some(1))));
        assert!(out.contains("\nGoal (your ledger): Голос не обрывается\nReached when: PR влит\nStatus: reached\nYour notes (1 earlier):\n  - ["), "{out}");
        assert!(out.contains("] 4") && !out.contains("] 1\n"), "{out}");
        let tools = serde_json::to_string(&world(vec![]).0.tools()).unwrap();
        for what in ["\"ledger\"", "\"note_goal\"", "\"done_when\""] {
            assert!(tools.contains(what), "{what}");
        }
    }
}
