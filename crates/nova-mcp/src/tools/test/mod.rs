// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Test sessions: an agent tests an app as a real user would and gets a
//! UX report. `test_start` opens a session folder, every gesture of the
//! hands is logged with a picture after it, `test_step` names the steps of
//! the scenario, `test_note` keeps what a person would feel (with a marked
//! picture), `test_finish` writes `report.md` and opens the folder in Files.
//!
//! - [`session`]: what is recorded (pure).
//! - [`report`]: the report and the event log from a session (pure).
//! - [`recorder`]: the running session, its pictures and files.
//! - [`desk`]: pictures and time, behind traits; NovaOS's adapters.
//! - [`folder`]: where sessions are kept and how their folders are named.
//! - [`video`]: the session's video, its player and markers.
//! - [`witness`]: others who saw the session add their sections to the
//!   report (the browser's console and network errors).

mod desk;
pub mod folder;
mod recorder;
mod report;
mod session;
mod video;
mod witness;

pub use recorder::Recorder;
pub use report::words;
pub use witness::{Section, Span, Witness};

use super::{text, Args, Tool, ToolSet};
use crate::host::target;
use serde_json::Value;
use session::{Capture, Kind, Plan};
use std::sync::Arc;

pub struct Test {
    recorder: Arc<Recorder>,
}

impl Test {
    pub fn new(recorder: Arc<Recorder>) -> Self {
        Self { recorder }
    }
}

const HOW: &str = "How to work: for each step of the scenario call test_step with its name (in the user's language); act only with the hands (click, type_text, press_keys, scroll, drag, pointer_move) at the human pace, as this person would — every gesture is logged with a picture after it; then wait_settled and screenshot to look before the next move, as a person looks (its caption names the step and what you see: the picture shows in your task's chat); test_note what a real user would feel there (hesitation, misclick, confusing, bug, slow, good, info; x, y point at the place); no shortcuts or tricks this person would not know. If the user takes over, wait. End with test_finish: a summary and a verdict in Russian.";

impl ToolSet for Test {
    fn tools(&self) -> Vec<Value> {
        let lang = nova_words::lang::current().english_name();
        vec![
            Tool::new("test_start", "Start a test session: you test an app as a real user would and get a UX report. On the user desktop this first opens the agent desktop on the testing workspace configured in System Brain; an already selected build stand is kept. Makes a session folder (in ~/Pictures/NovaOS Tests unless folder says otherwise) with session.json and a picture of the screen before, and records a video of the screen until test_finish. From now on every gesture of the hands is logged as a step with its time, result and a picture after it. One session at a time.")
                .arg("goal", "string", "What the user wants to get done, in their language, e.g. \"Купить зимнюю куртку\"")
                .optional("persona", "string", "Who the user is, e.g. \"пенсионерка, первый раз в этом магазине\"")
                .optional("app", "string", "The app or site under test")
                .optional("folder", "string", "Where to make the session folder (absolute or ~/…)")
                .optional("capture", "string", "every_step (default: a picture after every gesture, once the screen settles) or on_note (pictures only with notes)")
                .optional("video", "boolean", "Record a video of the active monitor (default true): frames only when the screen changes; test_finish makes player.html with the steps and notes on its timeline, and the report links each step's moment")
                .json(),
            Tool::new("test_step", "Name the next step of the scenario, e.g. \"Открыть корзину\": the gestures that follow belong to it and its time is measured until the next step or test_finish.")
                .arg("name", "string", "The step, in the user's language")
                .json(),
            Tool::new("test_note", "Note what a real user would feel at this moment: hesitation (where to go next was not obvious), misclick (hit the wrong thing), confusing, bug, slow, good, info. Keeps a picture of the screen, marked with a box and an arrow at x, y when given, and puts it in the report.")
                .arg("kind", "string", "hesitation, misclick, confusing, bug, slow, good or info")
                .arg("text", "string", "What happened and how it felt, in Russian, as the report's reader should read it")
                .optional("x", "number", "Desktop x of the place it is about (logical pixels, as for click)")
                .optional("y", "number", "Desktop y of the place")
                .json(),
            Tool::new("test_finish", "Finish the test session: takes a picture after, writes report.md in the user's language (goal, persona, time, actions, interruptions by the user, misclicks and notes with pictures per step, your summary and verdict) and steps.jsonl, opens the folder in Files. Returns the report's path and the numbers.")
                .optional("summary", "string", &format!("What it was like to use the app, in {lang}: what went well, what got in the way, what to fix first"))
                .optional("verdict", "string", &format!("One line, in {lang}, e.g. \"Ready to ship\" or \"Payment fails: a blocker\""))
                .json(),
            Tool::new("test_status", "The test session under way: goal, time, current step, actions, interruptions and notes so far, its folder; or that none is running.").read_only().json(),
        ]
    }

    fn switches_desk(&self, name: &str) -> bool { name == "test_start" }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "test_start" => self.start(args),
            "test_step" => Args(args).text("name").and_then(|n| self.step(&n)),
            "test_note" => self.note(args),
            "test_finish" => self.finish(args),
            "test_status" => Ok(self.recorder.status()),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

/// A text argument that may be missing; blank is missing.
fn optional(args: &Value, key: &str) -> Result<Option<String>, String> {
    match &args[key] {
        Value::Null => Ok(None),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => Ok(Some(s.trim().to_string())),
        _ => Err(format!("{key} must be text")),
    }
}

impl Test {
    fn start(&self, args: &Value) -> Result<String, String> {
        let goal = optional(args, "goal")?.ok_or("goal must be text: what the user wants to get done")?;
        let capture = match args["capture"].as_str() {
            None => Capture::EveryStep,
            Some(c) => Capture::parse(c).ok_or(format!("capture is every_step or on_note, not {c}"))?,
        };
        let video = match &args["video"] {
            Value::Null => true,
            Value::Bool(b) => *b,
            _ => return Err("video must be true or false".into()),
        };
        let plan = Plan { goal, persona: optional(args, "persona")?, app: optional(args, "app")?, capture, video };
        let parent = optional(args, "folder")?.map(|f| nova_paths::xdg::expand_tilde(&f));
        // The desktop this call acts on: the session keeps to it.
        if matches!(target(), crate::host::Target::Automatic | crate::host::Target::User) {
            if let Some(why) = super::agent_desk::Hold::held(self.recorder.as_ref()) { return Err(why); }
            super::agent_desk::open(None)?;
        }
        let started = self.recorder.start(plan, parent, target())?;
        let before = match started.before_failed {
            None => "a picture before is in it".to_string(),
            Some(why) => format!("no picture before ({why})"),
        };
        let video = match started.video {
            None => String::new(),
            Some(Ok(())) => ", the screen is being recorded".into(),
            Some(Err(why)) => format!(", no video ({why})"),
        };
        Ok(format!("Test session started: `{}`, {before}{video}.\n{HOW}", started.folder.display()))
    }

    fn step(&self, name: &str) -> Result<String, String> {
        if name.trim().is_empty() {
            return Err("name must say what the step is".into());
        }
        let n = self.recorder.step(name)?;
        Ok(format!("Step {n}: {}. Act as the person would, then wait_settled and screenshot to look, with this step in its caption.", name.trim()))
    }

    fn note(&self, args: &Value) -> Result<String, String> {
        let a = Args(args);
        let kind_name = a.text("kind")?;
        let kind = Kind::parse(&kind_name).ok_or(format!("kind is one of {}, not {kind_name}", Kind::ALL.map(Kind::name).join(", ")))?;
        let text = optional(args, "text")?.ok_or("text must say what happened")?;
        let at = match (&args["x"], &args["y"]) {
            (Value::Null, Value::Null) => None,
            _ => Some((a.number("x")?, a.number("y")?)),
        };
        let noted = self.recorder.note(kind, &text, at)?;
        Ok(match noted.picture {
            Ok(path) => {
                let marked = if noted.marked { ", marked at the place" } else if at.is_some() { " (the place is off the monitor it shows, not marked)" } else { "" };
                format!("Note {} ({}) kept with a picture `{}`{marked}.", noted.number, kind.name(), path.display())
            }
            Err(why) => format!("Note {} ({}) kept, without a picture: {why}.", noted.number, kind.name()),
        })
    }

    fn finish(&self, args: &Value) -> Result<String, String> {
        let f = self.recorder.finish(optional(args, "summary")?, optional(args, "verdict")?)?;
        let shown = if f.shown { "The folder is open in Files." } else { "Files could not show the folder." };
        Ok(format!("Report: `{}` (folder `{}`). {}\n{shown}", f.report.display(), f.folder.display(), f.brief))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn set() -> Test {
        Test::new(Arc::new(Recorder::nova()))
    }

    #[test]
    fn tools_are_described_and_status_is_read_only() {
        let tools = set().tools();
        let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["test_start", "test_step", "test_note", "test_finish", "test_status"]);
        for t in &tools {
            assert_eq!(t["annotations"]["readOnlyHint"] == true, t["name"] == "test_status", "{t}");
        }
        assert_eq!(tools[2]["inputSchema"]["required"], json!(["kind", "text"]));
    }

    #[test]
    fn arguments_are_checked_before_anything_happens() {
        let t = set();
        for (tool, args) in [
            ("test_start", json!({})),
            ("test_start", json!({ "goal": "  " })),
            ("test_start", json!({ "goal": "g", "capture": "always" })),
            ("test_start", json!({ "goal": "g", "persona": 5 })),
            ("test_start", json!({ "goal": "g", "video": "yes" })),
            ("test_step", json!({ "name": "" })),
            ("test_note", json!({ "kind": "rage", "text": "t" })),
            ("test_note", json!({ "kind": "bug" })),
            ("test_note", json!({ "kind": "bug", "text": "t", "x": 5 })),
        ] {
            assert!(t.call(tool, &args).unwrap().is_err(), "{tool} {args}");
        }
        assert!(t.call("windows", &json!({})).is_none());
    }

    #[test]
    fn without_a_session_they_say_so() {
        let t = set();
        assert_eq!(t.call("test_status", &json!({})).unwrap().unwrap()[0]["text"], "No test session is running.");
        for (tool, args) in [("test_step", json!({ "name": "a" })), ("test_note", json!({ "kind": "bug", "text": "t" })), ("test_finish", json!({}))] {
            let err = t.call(tool, &args).unwrap().unwrap_err();
            assert!(err.contains("test_start"), "{tool}: {err}");
        }
    }
}
