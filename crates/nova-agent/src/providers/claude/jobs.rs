// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code's background jobs as [`Job`]s: commands run with
//! `run_in_background` and subagents (which 2.1.311 runs in the background
//! unless told not to). Its `system` messages tell each job's life:
//! `task_started` (what, and the tool call that started it),
//! `task_progress` (a subagent's steps so far), `task_updated` (a patch of
//! its status) and `task_notification` (how it ended). Recorded in
//! `tests/fixtures/claude-subagents.jsonl` and `claude-plan-mode.jsonl`.

use crate::event::{Event, Job, JobKind, JobState};
use serde_json::Value;
use std::collections::HashMap;

/// The jobs of a session so far, by the CLI's id.
#[derive(Default)]
pub(super) struct Jobs {
    known: HashMap<String, Job>,
    /// A job's end was told since the last `result` (one of an earlier
    /// session's too, which `known` lacks).
    told: bool,
}

impl Jobs {
    /// A `system` message of subtype `subtype`: the job it changes, whole,
    /// or `None` when it is not about a job.
    pub(super) fn read(&mut self, subtype: &str, msg: &Value) -> Option<Event> {
        self.told |= subtype == "task_notification";
        let id = msg["task_id"].as_str()?;
        let job = match subtype {
            "task_started" => {
                let kind = match str_of(&msg["task_type"]) {
                    "local_bash" => JobKind::Command,
                    "local_agent" => JobKind::Agent,
                    _ => JobKind::Other,
                };
                let job = Job { id: id.into(), kind, title: str_of(&msg["description"]).into(), state: JobState::Running, call: msg["tool_use_id"].as_str().map(String::from), steps: 0, output: None };
                self.known.insert(id.into(), job);
                self.known.get_mut(id)?
            }
            "task_progress" => {
                let job = self.known.get_mut(id)?;
                if let Some(steps) = msg["usage"]["tool_uses"].as_u64() {
                    job.steps = steps as u32;
                }
                job
            }
            "task_updated" => {
                let job = self.known.get_mut(id)?;
                job.state = state(msg["patch"]["status"].as_str()?);
                job
            }
            "task_notification" => {
                let job = self.known.get_mut(id)?;
                job.state = state(str_of(&msg["status"]));
                job.output = msg["output_file"].as_str().map(String::from);
                job
            }
            _ => return None,
        };
        Some(Event::Job(job.clone()))
    }
}

impl Jobs {
    /// Whether `result` ends no turn: Claude Code, resuming a conversation
    /// whose job did not end before the previous session did, tells that
    /// end, then writes a `result` with no model turn and nothing said
    /// before it reads the user's message (2.1, #1147). Taken for the
    /// turn's end, it left «Итог» and `/btw` empty. Asked of every
    /// `result`: it forgets the told end.
    pub(super) fn only_told(&mut self, result: &Value) -> bool {
        let told = std::mem::take(&mut self.told);
        let success = str_of(&result["subtype"]) == "success" && !result["is_error"].as_bool().unwrap_or(false);
        told && success && result["num_turns"].as_u64() == Some(0) && str_of(&result["result"]).is_empty()
    }
}

/// A job's status as Claude Code writes it.
fn state(status: &str) -> JobState {
    match status {
        "running" | "pending" => JobState::Running,
        "completed" => JobState::Done,
        "failed" => JobState::Failed,
        "killed" | "stopped" => JobState::Stopped,
        _ => JobState::Ended,
    }
}

fn str_of(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(jobs: &mut Jobs, line: &str) -> Option<Job> {
        let msg: Value = serde_json::from_str(line).unwrap();
        match jobs.read(msg["subtype"].as_str().unwrap(), &msg) {
            Some(Event::Job(job)) => Some(job),
            _ => None,
        }
    }

    #[test]
    fn a_job_is_told_whole_from_its_start_to_its_end() {
        let mut jobs = Jobs::default();
        let started = read(&mut jobs, r#"{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_9","description":"Count lines","subagent_type":"general-purpose","task_type":"local_agent"}"#).unwrap();
        assert_eq!((started.kind, started.state, started.call.as_deref(), started.title.as_str()), (JobKind::Agent, JobState::Running, Some("toolu_9"), "Count lines"));
        let progress = read(&mut jobs, r#"{"type":"system","subtype":"task_progress","task_id":"a1","usage":{"total_tokens":38741,"tool_uses":2,"duration_ms":2064}}"#).unwrap();
        assert_eq!((progress.steps, progress.title.as_str()), (2, "Count lines"), "the title stays what the agent asked");
        let ended = read(&mut jobs, r#"{"type":"system","subtype":"task_notification","task_id":"a1","status":"completed","output_file":"/tmp/a1.output"}"#).unwrap();
        assert_eq!((ended.state, ended.output.as_deref(), ended.steps), (JobState::Done, Some("/tmp/a1.output"), 2));
        assert_eq!(read(&mut jobs, r#"{"type":"system","subtype":"task_updated","task_id":"zz","patch":{"status":"killed"}}"#), None, "a job never started here");
        let bash = read(&mut jobs, r#"{"type":"system","subtype":"task_started","task_id":"b2","task_type":"local_bash","description":"Sleep"}"#).unwrap();
        assert_eq!(bash.kind, JobKind::Command);
        assert_eq!(read(&mut jobs, r#"{"type":"system","subtype":"task_updated","task_id":"b2","patch":{"status":"killed","end_time":1}}"#).unwrap().state, JobState::Stopped);
    }
}
