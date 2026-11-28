// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the agent acts now: at work — straight through NovaOS (commands,
//! settings by name, an element pressed by its id, the browser through
//! DevTools) with input that lands at once — or as a person — the hands at
//! the human pace, the pointer visible, a person's rhythm in the browser.
//!
//! Work is the default. The human manner is for when a person's experience
//! is the point: a test session or a screen recording runs (each says so
//! through [`Human`]), the user asked for it (`work_mode`), or the
//! process was started for it (`NOVA_AGENT_MODE=human`). A call can still
//! ask for its own pace (`pace` of the hands).

use super::{text, Tool, ToolSet};
use nova_ipc::Pace;
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// How the agent acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Straight through NovaOS; input at once.
    Work,
    /// As a person: the hands at the human pace.
    Human,
}

impl Mode {
    pub fn parse(word: &str) -> Option<Mode> {
        match word.trim() {
            "work" | "instant" => Some(Mode::Work),
            "human" => Some(Mode::Human),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Work => "work",
            Mode::Human => "human",
        }
    }

    /// The pace of the hands when a call does not name one.
    pub fn pace(self) -> Pace {
        match self {
            Mode::Work => Pace::Instant,
            Mode::Human => Pace::Human,
        }
    }
}

/// Something under way that needs the human manner while it lasts: a test
/// session, a screen recording.
pub trait Human: Send + Sync {
    /// Why the human manner is needed now, in a few words; `None`: it is not.
    fn needs_human(&self) -> Option<String>;
}

/// The manner of this process: what was asked, and who may need a person.
pub struct Manner {
    /// Asked by `work_mode` (or the environment); `None`: decide by itself.
    asked: Mutex<Option<Mode>>,
    reasons: Mutex<Vec<Arc<dyn Human>>>,
}

/// The environment variable that starts the process in a manner.
pub const ENV: &str = "NOVA_AGENT_MODE";

impl Manner {
    /// Work unless `asked` says otherwise.
    pub fn new(asked: Option<Mode>) -> Self {
        Self { asked: Mutex::new(asked), reasons: Mutex::new(Vec::new()) }
    }

    /// As the environment asks ([`ENV`]): `human` or `work`; anything else
    /// or nothing — decide by itself.
    pub fn from_env() -> Self {
        Self::new(std::env::var(ENV).ok().as_deref().and_then(Mode::parse))
    }

    /// `reason` needs a person while it says so.
    pub fn heeding(self, reason: Arc<dyn Human>) -> Self {
        self.reasons.lock().unwrap_or_else(|e| e.into_inner()).push(reason);
        self
    }

    /// The manner now, and why.
    pub fn now(&self) -> (Mode, String) {
        if let Some(m) = *self.asked.lock().unwrap_or_else(|e| e.into_inner()) {
            return (m, "asked for (work_mode)".into());
        }
        let reasons = self.reasons.lock().unwrap_or_else(|e| e.into_inner());
        match reasons.iter().find_map(|r| r.needs_human()) {
            Some(why) => (Mode::Human, why),
            None => (Mode::Work, "the default: nothing needs a person's manner".into()),
        }
    }

    pub fn mode(&self) -> Mode {
        self.now().0
    }

    /// The manner asked for (`work_mode`, the environment), if any.
    pub fn asked(&self) -> Option<Mode> {
        *self.asked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ask for a manner; `None` lets it decide by itself again.
    pub fn ask(&self, mode: Option<Mode>) {
        *self.asked.lock().unwrap_or_else(|e| e.into_inner()) = mode;
    }
}

impl Default for Manner {
    fn default() -> Self {
        Self::new(None)
    }
}

/// `work_mode`: say or change the manner.
pub struct Modes(pub Arc<Manner>);

const ABOUT: &str = "How you act on NovaOS now. work (the default): straight through NovaOS — how_to finds the command, \
settings change by name, ui_act presses an element by its id, browser_go/browser_click/browser_fill act through DevTools, \
the hands land at once (pace instant). human: as a person — the hands move and type at the human pace with the halo seen, \
the browser gets a person's rhythm; for when a person's experience is the point: a test session or a screen recording \
(both switch it on by themselves while they run), a demo, or when the user asks you to act like a person. \
auto lets it decide by itself again. Without mode: only tells the manner and why.";

impl ToolSet for Modes {
    fn tools(&self) -> Vec<Value> {
        vec![Tool::new("work_mode", ABOUT).optional("mode", "string", "work, human or auto").json()]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        if name != "work_mode" {
            return None;
        }
        let answer = match &args["mode"] {
            Value::Null => Ok(()),
            Value::String(w) if w == "auto" => {
                self.0.ask(None);
                Ok(())
            }
            Value::String(w) => Mode::parse(w).map(|m| self.0.ask(Some(m))).ok_or_else(|| format!("mode is work, human or auto, not {w}")),
            _ => Err("mode must be text: work, human or auto".to_string()),
        };
        Some(answer.map(|()| {
            let (mode, why) = self.0.now();
            vec![text(format!("Manner: {} ({why}); the hands' pace when a call names none: {}.", mode.name(), pace_name(mode.pace())))]
        }))
    }
}

fn pace_name(p: Pace) -> &'static str {
    match p {
        Pace::Human => "human",
        Pace::Fast => "fast",
        Pace::Instant => "instant",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Testing(AtomicBool);

    impl Human for Testing {
        fn needs_human(&self) -> Option<String> {
            self.0.load(Ordering::SeqCst).then(|| "a test session runs".into())
        }
    }

    #[test]
    fn work_is_the_default_and_its_hands_land_at_once() {
        let m = Manner::default();
        assert_eq!(m.mode(), Mode::Work);
        assert_eq!(m.mode().pace(), Pace::Instant);
        assert_eq!(Mode::Human.pace(), Pace::Human);
    }

    #[test]
    fn a_test_session_needs_a_person_while_it_runs() {
        let testing = Arc::new(Testing(AtomicBool::new(true)));
        let m = Manner::default().heeding(testing.clone());
        assert_eq!(m.now(), (Mode::Human, "a test session runs".into()));
        testing.0.store(false, Ordering::SeqCst);
        assert_eq!(m.mode(), Mode::Work);
    }

    #[test]
    fn what_is_asked_wins_until_auto() {
        let m = Arc::new(Manner::default().heeding(Arc::new(Testing(AtomicBool::new(true)))));
        let tools = Modes(m.clone());
        tools.call("work_mode", &json!({ "mode": "work" })).unwrap().unwrap();
        assert_eq!(m.mode(), Mode::Work, "asked for work during a test");
        tools.call("work_mode", &json!({ "mode": "auto" })).unwrap().unwrap();
        assert_eq!(m.mode(), Mode::Human);
        assert!(tools.call("work_mode", &json!({ "mode": "slow" })).unwrap().is_err());
        assert!(tools.call("windows", &json!({})).is_none());
        let said = tools.call("work_mode", &json!({})).unwrap().unwrap();
        assert!(said[0]["text"].as_str().unwrap().contains("human"));
    }

    #[test]
    fn the_environment_names_a_manner() {
        assert_eq!(Mode::parse("human"), Some(Mode::Human));
        assert_eq!(Mode::parse(" work "), Some(Mode::Work));
        assert_eq!(Mode::parse("whatever"), None);
        assert_eq!(Manner::new(Some(Mode::Human)).now().0, Mode::Human);
    }
}
