// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A test session as it is recorded: the plan (goal, persona, app), the
//! scenario steps the agent names, every gesture of the hands and every
//! observation, times in milliseconds from the start. Pure data and the
//! rules of recording — no clock, disk or compositor.

use serde::Serialize;
use serde_json::Value;

/// What an observation of the agent is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Hesitation,
    Misclick,
    Confusing,
    Bug,
    Slow,
    Good,
    Info,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Hesitation, Kind::Misclick, Kind::Confusing, Kind::Bug, Kind::Slow, Kind::Good, Kind::Info];

    pub fn parse(name: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    /// The name the tools take: `misclick`.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Hesitation => "hesitation",
            Kind::Misclick => "misclick",
            Kind::Confusing => "confusing",
            Kind::Bug => "bug",
            Kind::Slow => "slow",
            Kind::Good => "good",
            Kind::Info => "info",
        }
    }

    /// As the report names it.
    pub fn label(self) -> &'static str {
        let at = match self {
            Kind::Hesitation => 0,
            Kind::Misclick => 1,
            Kind::Confusing => 2,
            Kind::Bug => 3,
            Kind::Slow => 4,
            Kind::Good => 5,
            Kind::Info => 6,
        };
        crate::words::report::KINDS[at].get()
    }
}

/// When a session takes pictures by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capture {
    /// After every gesture, once the screen settles, and with every note.
    EveryStep,
    /// Only with notes (and before and after the session).
    OnNote,
}

impl Capture {
    pub fn parse(name: &str) -> Option<Capture> {
        match name {
            "every_step" => Some(Capture::EveryStep),
            "on_note" => Some(Capture::OnNote),
            _ => None,
        }
    }
}

/// How a gesture ended.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "result", content = "why", rename_all = "snake_case")]
pub enum Outcome {
    Completed,
    /// The user touched the mouse or the keyboard.
    TookOver,
    /// Stopped for another reason (the screen locked…).
    Interrupted(String),
    /// It never ran: no compositor, a refused gesture.
    Failed(String),
}

/// A scenario step the agent named; following actions belong to it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Step {
    /// Empty for the opening step, before the agent named any.
    pub name: String,
    pub at_ms: u64,
}

/// One gesture of the hands.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Action {
    /// When it started.
    pub at_ms: u64,
    pub took_ms: u64,
    pub step: usize,
    pub tool: String,
    pub args: Value,
    #[serde(flatten)]
    pub outcome: Outcome,
    /// The picture after it, a file name in the session folder.
    pub shot: Option<String>,
}

impl Action {
    pub fn end_ms(&self) -> u64 {
        self.at_ms + self.took_ms
    }

    /// Where a click went, logical desktop pixels.
    pub fn click_at(&self) -> Option<(f64, f64)> {
        (self.tool == "click").then(|| Some((self.args["x"].as_f64()?, self.args["y"].as_f64()?))).flatten()
    }
}

/// An observation of the agent: what a person would feel there.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Note {
    pub at_ms: u64,
    pub step: usize,
    pub kind: Kind,
    pub text: String,
    /// The place it is about, logical desktop pixels.
    pub at: Option<(f64, f64)>,
    pub shot: Option<String>,
}

/// What the agent set out to test.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Plan {
    pub goal: String,
    pub persona: Option<String>,
    pub app: Option<String>,
    pub capture: Capture,
    /// Record a video of the active monitor.
    pub video: bool,
}

/// The agent's conclusion.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ending {
    pub at_ms: u64,
    pub summary: Option<String>,
    pub verdict: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub plan: Plan,
    /// Local time of the start, `2026-10-25 14:03:12`.
    pub started: String,
    /// Never empty: the first is the opening step.
    pub steps: Vec<Step>,
    pub actions: Vec<Action>,
    pub notes: Vec<Note>,
    pub ending: Option<Ending>,
    /// The session's video, once it is made (or why there is none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video: Option<super::video::Video>,
}

impl Session {
    pub fn new(plan: Plan, started: String) -> Self {
        Self { plan, started, steps: vec![Step { name: String::new(), at_ms: 0 }], actions: Vec::new(), notes: Vec::new(), ending: None, video: None }
    }

    /// The step actions go to now.
    pub fn current(&self) -> usize {
        self.steps.len() - 1
    }

    /// A new step from `now`: its number from 1.
    pub fn step(&mut self, name: &str, now: u64) -> usize {
        self.steps.push(Step { name: name.trim().to_string(), at_ms: now });
        self.current()
    }

    /// A gesture that ended at `now` after `took` ms: its index.
    pub fn act(&mut self, tool: &str, args: &Value, took: u64, outcome: Outcome, now: u64) -> usize {
        let step = self.current();
        self.actions.push(Action { at_ms: now.saturating_sub(took), took_ms: took, step, tool: tool.into(), args: args.clone(), outcome, shot: None });
        self.actions.len() - 1
    }

    /// An observation at `now`: its index.
    pub fn note(&mut self, kind: Kind, text: &str, at: Option<(f64, f64)>, now: u64) -> usize {
        let step = self.current();
        self.notes.push(Note { at_ms: now, step, kind, text: text.trim().to_string(), at, shot: None });
        self.notes.len() - 1
    }

    pub fn end(&mut self, now: u64, summary: Option<String>, verdict: Option<String>) {
        self.ending = Some(Ending { at_ms: now, summary, verdict });
    }

    /// How long it lasted: to the end, else to `now`.
    pub fn duration(&self, now: u64) -> u64 {
        self.ending.as_ref().map_or(now, |e| e.at_ms)
    }

    /// Step `i` from its start to the next one's (or the end).
    pub fn span(&self, i: usize, end: u64) -> (u64, u64) {
        let start = self.steps[i].at_ms;
        (start, self.steps.get(i + 1).map_or(end, |s| s.at_ms).max(start))
    }

    /// Gestures the user stopped by taking over.
    pub fn took_over(&self) -> usize {
        self.actions.iter().filter(|a| a.outcome == Outcome::TookOver).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plan() -> Plan {
        Plan { goal: "Купить".into(), persona: None, app: None, capture: Capture::EveryStep, video: false }
    }

    #[test]
    fn actions_and_notes_go_to_the_current_step() {
        let mut s = Session::new(plan(), "2026-10-25 10:00:00".into());
        let a = s.act("click", &json!({ "x": 1, "y": 2 }), 300, Outcome::Completed, 1000);
        assert_eq!((s.actions[a].at_ms, s.actions[a].step, s.actions[a].end_ms()), (700, 0, 1000));
        assert_eq!(s.step(" Корзина ", 2000), 1);
        assert_eq!(s.steps[1].name, "Корзина");
        s.act("type_text", &json!({ "text": "a" }), 50, Outcome::TookOver, 2500);
        let n = s.note(Kind::Bug, "Кнопка не нажимается", Some((5.0, 6.0)), 2600);
        assert_eq!((s.notes[n].step, s.took_over()), (1, 1));
        assert_eq!(s.span(0, 3000), (0, 2000));
        assert_eq!(s.span(1, 3000), (2000, 3000));
        assert_eq!(s.duration(4000), 4000);
        s.end(3500, None, Some("ok".into()));
        assert_eq!(s.duration(9000), 3500);
        assert_eq!(s.actions[a].click_at(), Some((1.0, 2.0)));
        assert_eq!(s.actions[1].click_at(), None);
    }

    #[test]
    fn a_gesture_longer_than_the_session_starts_at_zero() {
        let mut s = Session::new(plan(), String::new());
        let a = s.act("type_text", &json!({}), 5000, Outcome::Failed("no".into()), 1000);
        assert_eq!(s.actions[a].at_ms, 0);
    }

    #[test]
    fn kinds_and_captures_by_name() {
        for k in Kind::ALL {
            assert_eq!(Kind::parse(k.name()), Some(k));
        }
        assert_eq!(Kind::parse("rage"), None);
        assert_eq!(Capture::parse("on_note"), Some(Capture::OnNote));
        assert_eq!(Capture::parse("never"), None);
    }

    #[test]
    fn an_action_serializes_flat() {
        let mut s = Session::new(plan(), String::new());
        s.act("click", &json!({ "x": 1 }), 10, Outcome::Interrupted("locked".into()), 20);
        let v = serde_json::to_value(&s.actions[0]).unwrap();
        assert_eq!((v["result"].as_str(), v["why"].as_str(), v["tool"].as_str()), (Some("interrupted"), Some("locked"), Some("click")));
    }
}
