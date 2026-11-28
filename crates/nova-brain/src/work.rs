// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the shown session's agent does beside its own turn, as the window
//! shows it: its subagents (each call with its steps, state and time),
//! its jobs that run on their own (the «Фоновые задачи» pane), and the points its
//! files can go back to (an agent's [`Event::Checkpoint`]s and what going
//! back changes). Read from the journal, the same for every CLI.

use crate::words::chat as w;
use crate::{io::Req, BrainApp, Entry, Event, Item, Tool};
pub use nova_agent::Job;
use nova_agent::{wire::Request, JobState, Rewound};
use std::collections::HashMap;

/// A subagent as its row shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Subagent {
    /// The call that started it.
    pub call: String,
    /// Its type («general-purpose»); empty: the CLI's default.
    pub kind: String,
    pub description: String,
    pub state: JobState,
    /// Its steps: tool call id, tool, how it ended (`None`: running).
    pub steps: Vec<(String, Tool, Option<bool>)>,
    /// Steps the CLI counted (it may count ones it does not forward).
    pub counted: u32,
    /// The last thing it said (with the CLI's subagent text on).
    pub said: String,
    /// When it started and ended, Unix ms.
    pub started: i64,
    pub ended: Option<i64>,
}

impl Subagent {
    /// How many steps it took.
    pub fn step_count(&self) -> usize {
        self.steps.len().max(self.counted as usize)
    }
}

/// The subagents started in `entries`, by their call's id.
pub fn subagents(entries: &[Entry]) -> HashMap<String, Subagent> {
    let mut out: HashMap<String, Subagent> = HashMap::new();
    for e in entries {
        let Item::Agent { event } = &e.item else { continue };
        match event {
            Event::ToolStarted { id, tool } => {
                if let Some(s) = tool.subagent() {
                    let sub = Subagent { call: id.clone(), kind: s.kind.into(), description: s.description.into(), state: JobState::Running, steps: Vec::new(), counted: 0, said: String::new(), started: e.at, ended: None };
                    out.insert(id.clone(), sub);
                }
            }
            // A call ends when a subagent in the foreground hands back; one in
            // the background ends with its job.
            Event::ToolFinished { id, ok, .. } => {
                if let Some(s) = out.get_mut(id) {
                    if s.ended.is_none() && !has_job(entries, id) {
                        s.state = if *ok { JobState::Done } else { JobState::Failed };
                        s.ended = Some(e.at);
                    }
                }
            }
            Event::Job(job) => {
                if let Some(s) = job.call.as_ref().and_then(|c| out.get_mut(c)) {
                    s.state = job.state;
                    s.counted = s.counted.max(job.steps);
                    if !job.state.running() && s.ended.is_none() {
                        s.ended = Some(e.at);
                    }
                }
            }
            Event::Sub { parent, event } => {
                let Some(s) = out.get_mut(parent) else { continue };
                match &**event {
                    Event::ToolStarted { id, tool } => s.steps.push((id.clone(), tool.clone(), None)),
                    Event::ToolFinished { id, ok, .. } => {
                        if let Some(step) = s.steps.iter_mut().find(|(i, ..)| i == id) {
                            step.2 = Some(*ok);
                        }
                    }
                    Event::Text { delta, .. } => s.said = delta.clone(),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether a job of call `id` is in `entries`: its job, not the call,
/// says when it ends.
fn has_job(entries: &[Entry], id: &str) -> bool {
    entries.iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Job(j) } if j.call.as_deref() == Some(id)))
}

/// The jobs of `entries`, each as last told, in the order they started.
pub fn jobs(entries: &[Entry]) -> Vec<Job> {
    let mut out: Vec<Job> = Vec::new();
    for e in entries {
        if let Item::Agent { event: Event::Job(job) } = &e.item {
            match out.iter_mut().find(|j| j.id == job.id) {
                Some(known) => *known = job.clone(),
                None => out.push(job.clone()),
            }
        }
    }
    out
}

/// The checkpoint before each user message, by the message's index in
/// `entries`: the first one journaled after it and before the next.
pub fn checkpoints(entries: &[Entry]) -> HashMap<usize, String> {
    let mut out = HashMap::new();
    let mut user = None;
    for (i, e) in entries.iter().enumerate() {
        match &e.item {
            Item::User { .. } => user = Some(i),
            Item::Agent { event: Event::Checkpoint { id } } => {
                if let Some(at) = user.take() {
                    out.insert(at, id.clone());
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether the answer to a dry rewind at index `i` still waits for the
/// user: no rewind of its checkpoint came after it and it was not put
/// aside (`dismissed`).
pub fn rewind_waits(entries: &[Entry], i: usize, r: &Rewound, dismissed: bool) -> bool {
    r.dry && r.error.is_none() && !r.files.is_empty() && !dismissed && !entries[i + 1..].iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Rewound(later) } if later.checkpoint == r.checkpoint))
}

/// What the user does to the work beside the turn: a click on a job's
/// «Остановить», on «Вернуть к этому месту», on a rewind's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Act {
    StopJob(String),
    /// Go back to a checkpoint (`true`: first say which files change).
    Rewind(String, bool),
    /// Put a rewind's question about a checkpoint aside.
    Dismiss(String),
}

impl Act {
    /// Its name for people (the accessibility tree).
    pub fn label(&self) -> &'static str {
        match self {
            Act::StopJob(_) => w::stop_task(),
            Act::Rewind(_, true) => w::rewind_here(),
            Act::Rewind(_, false) => w::rewind_files(),
            Act::Dismiss(_) => w::keep_files(),
        }
    }
}

/// The key in `BrainApp::expanded` of a rewind's question put aside.
pub fn dismissed(checkpoint: &str) -> String {
    format!("rewind-dismissed:{checkpoint}")
}

impl BrainApp {
    /// Do what the user clicked.
    pub fn work_act(&mut self, act: Act) {
        match act {
            Act::StopJob(job) => self.stop_job(&job),
            Act::Rewind(checkpoint, dry) => {
                self.expanded.remove(&dismissed(&checkpoint));
                self.rewind(&checkpoint, dry);
            }
            Act::Dismiss(checkpoint) => {
                self.expanded.insert(dismissed(&checkpoint));
            }
        }
    }

    /// Stop job `job` of the shown session.
    pub fn stop_job(&mut self, job: &str) {
        if let Some(id) = self.current {
            self.ask(Req::Plain(Request::StopJob { id, job: job.into() }));
        }
    }

    /// Put the shown session's files back as they were at `checkpoint`;
    /// `dry`: first say which would change.
    pub fn rewind(&mut self, checkpoint: &str, dry: bool) {
        if let Some(id) = self.current {
            // Its card and its outcome come at the transcript's end, maybe
            // far below the message pressed: the view goes down to them
            // (seen live 2026-10-27: the card came off screen, nothing seemed to happen).
            self.scroll.stick = true;
            self.ask(Req::Plain(Request::Rewind { id, checkpoint: checkpoint.into(), dry }));
        }
    }

    /// The shown session's jobs, each as last told.
    pub fn jobs(&self) -> Vec<Job> {
        jobs(&self.transcript)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::JobKind;
    use serde_json::json;

    fn at(seq: u64, event: Event) -> Entry {
        Entry { seq, at: seq as i64 * 1000, item: Item::Agent { event } }
    }

    fn job(id: &str, call: Option<&str>, state: JobState, steps: u32) -> Event {
        Event::Job(Job { id: id.into(), kind: if call.is_some() { JobKind::Agent } else { JobKind::Command }, title: id.into(), state, call: call.map(String::from), steps, output: None })
    }

    fn sub(parent: &str, event: Event) -> Event {
        Event::Sub { parent: parent.into(), event: Box::new(event) }
    }

    #[test]
    fn a_subagent_gathers_its_steps_and_ends_with_its_job() {
        let call = Tool::Other { name: nova_agent::SUBAGENT_TOOL.into(), input: json!({ "subagent_type": "Explore", "description": "Найти тесты", "prompt": "…" }) };
        let entries = vec![
            Entry { seq: 1, at: 0, item: Item::user("найди") },
            at(2, Event::ToolStarted { id: "c1".into(), tool: call }),
            at(3, job("a1", Some("c1"), JobState::Running, 0)),
            at(4, Event::ToolFinished { id: "c1".into(), ok: true, output: "Async agent launched".into() }),
            at(5, sub("c1", Event::ToolStarted { id: "s1".into(), tool: Tool::Read { path: "/a".into() } })),
            at(6, sub("c1", Event::ToolFinished { id: "s1".into(), ok: true, output: String::new() })),
            at(7, sub("c1", Event::Text { id: "m".into(), delta: "Нашёл 3".into() })),
            at(8, job("a1", Some("c1"), JobState::Running, 2)),
        ];
        let s = &subagents(&entries)["c1"];
        assert_eq!((s.kind.as_str(), s.description.as_str(), s.state, s.ended), ("Explore", "Найти тесты", JobState::Running, None), "the launch's result is not its end");
        assert_eq!((s.steps.len(), s.step_count(), s.said.as_str(), s.steps[0].2), (1, 2, "Нашёл 3", Some(true)));
        let mut done = entries.clone();
        done.push(at(9, job("a1", Some("c1"), JobState::Done, 2)));
        let s = &subagents(&done)["c1"];
        assert_eq!((s.state, s.ended), (JobState::Done, Some(9000)));
        // In the foreground with no job: the call's end is its end.
        let fg = vec![at(1, Event::ToolStarted { id: "c2".into(), tool: Tool::Other { name: "Task".into(), input: json!({ "description": "x" }) } }), at(2, Event::ToolFinished { id: "c2".into(), ok: false, output: String::new() })];
        assert_eq!(subagents(&fg)["c2"].state, JobState::Failed);
    }

    #[test]
    fn jobs_are_as_last_told_and_checkpoints_belong_to_the_message_before() {
        let entries = vec![
            Entry { seq: 1, at: 0, item: Item::user("один") },
            at(2, Event::Checkpoint { id: "u1".into() }),
            at(3, job("b1", None, JobState::Running, 0)),
            Entry { seq: 4, at: 0, item: Item::user("два") },
            at(5, job("b1", None, JobState::Stopped, 0)),
            at(6, Event::Checkpoint { id: "u2".into() }),
            Entry { seq: 7, at: 0, item: Item::user("три") },
        ];
        let jobs = jobs(&entries);
        assert_eq!((jobs.len(), jobs[0].state), (1, JobState::Stopped));
        let cps = checkpoints(&entries);
        assert_eq!((cps.get(&0).map(String::as_str), cps.get(&3).map(String::as_str), cps.get(&6)), (Some("u1"), Some("u2"), None));
        let dry = Rewound { checkpoint: "u1".into(), dry: true, files: vec!["/a".into()], error: None, note: None };
        let mut rw = entries.clone();
        rw.push(at(8, Event::Rewound(dry.clone())));
        assert!(rewind_waits(&rw, 7, &dry, false));
        assert!(!rewind_waits(&rw, 7, &dry, true), "put aside");
        rw.push(at(9, Event::Rewound(Rewound { dry: false, ..dry.clone() })));
        assert!(!rewind_waits(&rw, 7, &dry, false), "done");
    }

    #[test]
    fn a_rewind_brings_the_view_down_to_its_card() {
        let mut a = crate::tests::app();
        a.scroll.stick = false;
        a.rewind("u1", true);
        assert!(a.scroll.stick, "the preview card comes at the end");
    }
}
