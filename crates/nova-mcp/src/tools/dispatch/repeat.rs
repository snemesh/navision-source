// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Repeating tasks: the dispatcher makes a task run again on a schedule,
//! in the same chat ([`nova_agent::repeat`]), changes or stops that, or
//! starts a run at once. The user says it in words («искать баги каждый
//! час», «смотри каждый новый PR»); the window's settings panel sets the
//! same thing. A task may run by GitHub events instead of the clock
//! (`every: event`, `on`: [`nova_agent::trigger::Trigger`]).

use super::Dispatch;
use crate::tools::{schedule, text, Tool};
use nova_agent::wire::Request;
use serde_json::Value;

impl Dispatch {
    /// `repeat_task`: the task's schedule set, changed or taken off. What
    /// the call leaves out stays as it was.
    pub(super) fn repeat_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        if schedule::off(args) {
            self.done(Request::Repeat { id, repeat: None })?;
            return Ok(vec![text(format!("Task {id} repeats no more; its chat and the runs it made are kept."))]);
        }
        let had = self.sessions()?.into_iter().find(|s| s.id == id).ok_or_else(|| format!("there is no task {id}"))?.repeat;
        let repeat = schedule::read(args, had)?;
        let said = schedule::said(&format!("Task {id}"), &repeat, "run_task_now");
        self.done(Request::Repeat { id, repeat: Some(repeat) })?;
        Ok(vec![text(said)])
    }

    /// `run_task_now`: a run of a repeating task at once.
    pub(super) fn run_task_now(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        self.done(Request::RunNow { id })?;
        Ok(vec![text(format!("Task {id} runs now, unless a run of it already goes on; the schedule goes on from this run."))])
    }

    pub(super) fn repeat_tools(&self) -> Vec<Value> {
        let repeat = Tool::new("repeat_task", "Make a task repeat on a schedule — «каждый час», «каждый день в 3», «по будням», «без остановки» — or by GitHub events \
                       («когда упадёт CI на main», «на каждый новый PR», «на issue с меткой bug»: every event with on) — or change or stop that. Each run is the same task told again in the same chat, so the user reads every run in one conversation and can step in; a run due while the last still goes is skipped. Start the task first (start_task), then call this with its id: the work it does now counts as the first run. What you leave out stays as it was. Returns at once.")
            .arg("id", "integer", "The task's id (from start_task or tasks).");
        let repeat = schedule::args(repeat, "What each run does, complete and self-contained; the task's current one if left out (needed the first time).");
        vec![
            repeat.json(),
            Tool::new("run_task_now", "Run a repeating task now, out of its schedule (when the user asks to); nothing happens while a run of it goes on. Returns at once.")
                .arg("id", "integer", "The task's id.")
                .json(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{said, world};
    use crate::tools::ToolSet;
    use nova_agent::{
        repeat::{Every, Hours, Output, Repeat},
        trigger::Trigger,
        wire::Request,
    };
    use serde_json::json;

    fn sent(seen: &std::sync::Mutex<Vec<Request>>) -> Option<Repeat> {
        seen.lock().unwrap().iter().rev().find_map(|r| match r {
            Request::Repeat { repeat, .. } => Some(repeat.clone()),
            _ => None,
        })?
    }

    #[test]
    fn repeat_task_sets_a_schedule_in_words_the_model_gives() {
        let (d, seen) = world(vec![]);
        let reply = said(d.call("repeat_task", &json!({ "id": 5, "every": "Hour", "hours": "9-18", "prompt": " Найди баги. " })));
        assert!(reply.contains("Каждый час · с 9 до 18"), "{reply}");
        let mut want = Repeat::new(Every::Hour, "Найди баги.");
        want.hours = Some(Hours { from: 9, to: 18 });
        assert_eq!(sent(&seen), Some(want));
        said(d.call("repeat_task", &json!({ "id": "5", "every": "week", "weekday": "Friday", "at": "3:30", "prompt": "x", "save": "new_file", "path": "~/отчёты" })));
        let r = sent(&seen).unwrap();
        assert_eq!((r.every, r.output), (Every::Week { day: 4, at: 210 }, Output::NewFile { dir: "~/отчёты".into() }));
    }

    #[test]
    fn repeat_task_says_what_is_wrong_and_turns_off() {
        let (d, seen) = world(vec![]);
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "every": "day" }))).contains("prompt is missing"));
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "prompt": "x" }))).contains("every is missing"));
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "every": "day", "at": "25:00", "prompt": "x" }))).contains("HH:MM"));
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "every": "week", "prompt": "x" }))).contains("weekday is missing"));
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "every": "day", "prompt": "x", "save": "append" }))).contains("path is missing"));
        assert!(said(d.call("repeat_task", &json!({ "id": 1, "every": "off" }))).contains("that is you"));
        assert!(said(d.call("repeat_task", &json!({ "id": 6, "every": "off" }))).contains("no more"));
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Repeat { id: 6, repeat: None }));
        said(d.call("run_task_now", &json!({ "id": 6 })));
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::RunNow { id: 6 }));
    }

    #[test]
    fn repeat_task_makes_a_task_run_by_github_events() {
        let (d, seen) = world(vec![]);
        let reply = said(d.call("repeat_task", &json!({ "id": 5, "every": "event", "on": "pull_opened, issue:bug, pr", "prompt": "Посмотри." })));
        assert!(reply.contains("По событию: новый PR, issue с меткой bug"), "{reply}");
        let r = sent(&seen).unwrap();
        assert_eq!((r.every, r.on), (Every::Event, vec![Trigger::PullOpened, Trigger::Issue { label: Some("bug".into()) }]));
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "every": "event", "prompt": "x" }))).contains("on is missing"));
        assert!(said(d.call("repeat_task", &json!({ "id": 5, "every": "event", "on": "release", "prompt": "x" }))).contains("on must name"));
        said(d.call("repeat_task", &json!({ "id": 5, "every": "hour", "on": "ci", "prompt": "x" })));
        assert!(sent(&seen).unwrap().on.is_empty(), "the clock: no triggers kept");
    }
}
