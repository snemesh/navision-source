// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex's subagents in the common model (app-server schema of 0.164).
//!
//! The agent works with subagents through `collabAgentToolCall` items:
//! `spawnAgent` starts one (its `prompt`, the threads it made in
//! `receiverThreadIds`, each thread's status in `agentsStates`), `wait`,
//! `sendInput`, `closeAgent`… talk to them. A spawn becomes the common
//! subagent call ([`SUBAGENT_TOOL`]), each subagent thread a [`Job`] of it,
//! and what arrives for that thread (its `item/*` notifications carry its
//! `threadId`) [`crate::Event::Sub`]s of the spawn. Its turns are its own:
//! they never start or end the main agent's turn, and stopping the job
//! interrupts the turn it runs.
//!
//! Not recorded live yet (Codex spawns subagents only when its
//! multi-agent feature is on): built from the schema, tested on lines
//! written from it.

use crate::event::{Event, Job, JobKind, JobState, Tool, SUBAGENT_TOOL};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// The subagent threads of a session.
#[derive(Default)]
pub(super) struct Collab {
    /// Subagent thread → the spawn call that made it, and its title.
    threads: HashMap<String, (String, String)>,
    /// Subagent thread → the turn it runs now.
    turns: HashMap<String, String>,
}

impl Collab {
    /// A collab item's tool, as the call starts.
    pub(super) fn tool(item: &Value) -> Tool {
        let prompt = item["prompt"].as_str().unwrap_or("");
        match item["tool"].as_str().unwrap_or("") {
            "spawnAgent" => Tool::Other { name: SUBAGENT_TOOL.into(), input: json!({ "subagent_type": "", "description": title(prompt), "prompt": prompt }) },
            other => Tool::Other { name: format!("subagents · {other}"), input: json!({ "prompt": prompt }) },
        }
    }

    /// A collab item as it ends: the jobs of the threads it names, whole.
    pub(super) fn ended(&mut self, item: &Value) -> Vec<Event> {
        let call = item["id"].as_str().unwrap_or("");
        let spawn = item["tool"].as_str() == Some("spawnAgent");
        let mut events = Vec::new();
        let states = item["agentsStates"].as_object();
        let threads = item["receiverThreadIds"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from);
        // Each thread once, in the order first named: by its id and its state alike.
        let mut seen = HashSet::new();
        let named: Vec<String> = threads.chain(states.into_iter().flat_map(|s| s.keys().cloned())).filter(|t| seen.insert(t.clone())).collect();
        for thread in named {
            if spawn && !self.threads.contains_key(&thread) {
                self.threads.insert(thread.clone(), (call.into(), title(item["prompt"].as_str().unwrap_or(""))));
            }
            let Some((call, title)) = self.threads.get(&thread) else { continue };
            let status = states.and_then(|s| s.get(&thread)).and_then(|s| s["status"].as_str()).unwrap_or("running");
            events.push(Event::Job(Job { id: thread.clone(), kind: JobKind::Agent, title: title.clone(), state: state(status), call: Some(call.clone()), steps: 0, output: None }));
        }
        events
    }

    /// The spawn call whose subagent runs in `thread`.
    pub(super) fn parent_of(&self, thread: &str) -> Option<&str> {
        self.threads.get(thread).map(|(call, _)| call.as_str())
    }

    /// Subagent `thread` runs `turn` now (`None`: its turn ended).
    pub(super) fn turn(&mut self, thread: &str, turn: Option<String>) {
        match turn {
            Some(turn) => self.turns.insert(thread.into(), turn),
            None => self.turns.remove(thread),
        };
    }

    /// The thread and turn to interrupt to stop job `job`.
    pub(super) fn running(&self, job: &str) -> Option<(&str, &str)> {
        self.turns.get_key_value(job).map(|(t, turn)| (t.as_str(), turn.as_str()))
    }
}

/// A subagent's title: the first line of its prompt, cut to a few words.
fn title(prompt: &str) -> String {
    let line = prompt.trim().lines().next().unwrap_or("");
    match line.char_indices().nth(60) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.into(),
    }
}

/// A subagent thread's status.
fn state(status: &str) -> JobState {
    match status {
        "pendingInit" | "running" => JobState::Running,
        "completed" => JobState::Done,
        "errored" => JobState::Failed,
        "interrupted" | "shutdown" => JobState::Stopped,
        _ => JobState::Ended,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spawn_is_a_subagent_call_and_its_threads_are_its_jobs() {
        let item = json!({ "type": "collabAgentToolCall", "id": "c1", "tool": "spawnAgent", "prompt": "Count the lines of a.txt\nthen report", "status": "completed",
            "receiverThreadIds": ["th-sub"], "agentsStates": { "th-sub": { "status": "running" } } });
        let tool = Collab::tool(&item);
        let sub = tool.subagent().expect("the common subagent call");
        assert_eq!((sub.description, sub.prompt.lines().count()), ("Count the lines of a.txt", 2));
        let mut c = Collab::default();
        let events = c.ended(&item);
        let Event::Job(job) = &events[0] else { panic!("{events:?}") };
        assert_eq!((job.id.as_str(), job.call.as_deref(), job.state, job.kind), ("th-sub", Some("c1"), JobState::Running, JobKind::Agent));
        assert_eq!(c.parent_of("th-sub"), Some("c1"));
        // A later wait reports it done: the same job, of the same spawn.
        let wait = json!({ "id": "c2", "tool": "wait", "agentsStates": { "th-sub": { "status": "completed", "message": "2" } } });
        assert!(matches!(Collab::tool(&wait), Tool::Other { name, .. } if name == "subagents · wait"));
        let Event::Job(job) = &c.ended(&wait)[0] else { panic!() };
        assert_eq!((job.state, job.call.as_deref()), (JobState::Done, Some("c1")));
        c.turn("th-sub", Some("t9".into()));
        assert_eq!(c.running("th-sub"), Some(("th-sub", "t9")));
        c.turn("th-sub", None);
        assert_eq!(c.running("th-sub"), None);
    }

    #[test]
    fn a_wait_on_two_subagents_tells_each_job_once() {
        let mut c = Collab::default();
        for (call, thread) in [("c1", "th-a"), ("c2", "th-b")] {
            c.ended(&json!({ "id": call, "tool": "spawnAgent", "prompt": "p", "receiverThreadIds": [thread], "agentsStates": { thread: { "status": "running" } } }));
        }
        // Each thread named twice, a, b, a, b: by its id and by its state.
        let wait = json!({ "id": "c3", "tool": "wait", "receiverThreadIds": ["th-a", "th-b"],
            "agentsStates": { "th-a": { "status": "completed" }, "th-b": { "status": "completed" } } });
        let events = c.ended(&wait);
        let ids: Vec<&str> = events.iter().filter_map(|e| if let Event::Job(j) = e { Some(j.id.as_str()) } else { None }).collect();
        assert_eq!(ids, ["th-a", "th-b"], "each job once");
    }
}
