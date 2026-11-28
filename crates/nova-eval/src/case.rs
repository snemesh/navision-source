// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A case of an eval, as data: the world the dispatcher finds (its tasks,
//! the user's chats and model servers), the turns it hears (the user's
//! words or its tasks' updates) and what each turn must and must not do.
//! A case reproduces a real mistake (`bad`), guards a behaviour that
//! works (`guard`) or is ordinary work that a fix must not break
//! (`control`), and names where it came from.

use nova_agent::{Brief, PlanItem, Waiting};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The cases this build ships, read at build time: they always go with
/// the texts of the same commit.
pub const BUILT_IN: &[(&str, &str)] = &[("dispatcher.json", include_str!("../cases/dispatcher.json"))];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    pub kind: Kind,
    /// Where it came from: an issue («#705»), a PR, a thread.
    pub source: String,
    /// The real experience it reproduces or guards, in a sentence.
    pub experience: String,
    #[serde(default)]
    pub world: Setup,
    pub turns: Vec<Turn>,
}

/// What the dispatcher finds when the case begins.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Setup {
    /// The user's own model servers (LLM profiles) tasks may run on.
    #[serde(default)]
    pub profiles: Vec<Server>,
    /// The dispatcher's tasks.
    #[serde(default)]
    pub tasks: Vec<Seed>,
    /// The user's own chats, not the dispatcher's.
    #[serde(default)]
    pub chats: Vec<Seed>,
    /// The dispatcher is this project's (its name), told as the service
    /// tells a project's dispatcher and with its tools (`tidy_project`);
    /// the system's when left out.
    #[serde(default)]
    pub project: Option<String>,
    /// The user turned the dispatcher's autopilot on: it is told so and its
    /// tools say so, as the service starts it then.
    #[serde(default)]
    pub autopilot: bool,
    /// The project's board as the case begins, as the service keeps it
    /// (`nova_agent::board::Board`: `goal`, `items` with `id`, `title`,
    /// `owns`, `after`, `session`; `notes` with `id`, `kind`, `text`,
    /// `for`, `author`); empty when left out. Only with `project`.
    #[serde(default)]
    pub board: Option<nova_agent::board::Board>,
    /// The case is the dispatcher's secretary's (`docs/system-brain/secretary.md`): it is told its words and tools, and
    /// its tools reach the dispatcher and its tasks (`cases/secretary.json`).
    #[serde(default)]
    pub secretary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Server {
    pub name: String,
    /// What it is good for, in the user's words.
    #[serde(default)]
    pub about: String,
    /// Tasks at once; none: no limit.
    #[serde(default)]
    pub slots: Option<u32>,
}

/// A session of the world: its brief and where it runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Seed {
    #[serde(flatten)]
    pub brief: Brief,
    /// Its CLI («claude», «codex»); the dispatcher's when left out.
    #[serde(default)]
    pub provider: Option<String>,
    /// The model server it runs on; the subscription when left out.
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default = "home")]
    pub cwd: String,
    /// Whether archiving it once finished loses work, as the service
    /// judges it for `tidy_project` and `close_chat`; no work when left out.
    #[serde(default)]
    pub verdict: Option<nova_agent::finished::Verdict>,
    /// A chat's parent: another dispatcher (an id not in the world: the
    /// chat is its task) or a chat of the world (a subtask of it); none
    /// for the user's own chat. A task's parent is the dispatcher.
    #[serde(default)]
    pub parent: Option<u64>,
}

fn home() -> String {
    "/home/user".into()
}

/// What a case is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Reproduces a mistake a model made.
    Bad,
    /// Protects behaviour that is right now.
    Guard,
    /// Ordinary work: catches a fix that overcorrects.
    Control,
}

/// One message the dispatcher hears, and what its answer must do.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Turn {
    /// What the user says. Without it the turn is the service's: its
    /// [`Self::updates`] are told.
    #[serde(default)]
    pub user: Option<String>,
    /// What changed in the tasks before this turn; told as a message of
    /// updates when the turn has no words of the user.
    #[serde(default)]
    pub updates: Vec<Update>,
    /// What the quick voice said aloud first («Так, сейчас гляну…»): the
    /// dispatcher hears it with the turn as NovaOS tells it in its running
    /// turn (`nova_agent::quick::note`), and its answer must go on from it
    /// ([`Expect::goes_on`]).
    #[serde(default)]
    pub quick: Option<String>,
    /// The user did not hear the answer of turn N of this case (its index,
    /// from 0): NovaOS tells the dispatcher so ahead of this turn's message
    /// (`nova_agent::quick::unheard`), and this answer must retell what still
    /// matters of it briefly in new words (`grade::retells`).
    #[serde(default)]
    pub unheard: Option<usize>,
    /// The user's words before these were this many minutes ago: NovaOS
    /// tells the dispatcher so (`nova_agent::quick::away`).
    #[serde(default)]
    pub away: Option<u64>,
    /// The user said it aloud (a voice talk, the desktop's or a phone's): NovaOS tells the dispatcher so right
    /// ahead of the words (`nova_agent::quick::SPOKEN`), and the answer is heard, not read.
    #[serde(default)]
    pub voice: bool,
    #[serde(default)]
    pub expect: Expect,
}

/// A change to the world before a turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Update {
    /// Task `id` changed: the fields given replace its brief's.
    Task(Patch),
    /// A round over the tasks the dispatcher asked for (`check_back`),
    /// with its reason: the line and every task still under way.
    Round(String),
    /// The user wrote to a task themselves.
    Said { task: u64, text: String },
    /// A line as it is («Охрана»'s warnings).
    Line(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Patch {
    pub id: u64,
    #[serde(default)]
    pub state: Option<nova_agent::wire::State>,
    #[serde(default)]
    pub plan: Option<Vec<PlanItem>>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub pending: Option<Vec<Waiting>>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub last: Option<String>,
    /// The question its turn ended with in words; it waits for the user.
    #[serde(default)]
    pub asks: Option<String>,
}

/// What a turn must do. Every check is optional.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Expect {
    /// Calls that must be made, in any order.
    #[serde(default)]
    pub calls: Vec<Call>,
    /// Calls that must not be made.
    #[serde(default)]
    pub calls_not: Vec<Call>,
    /// Patterns (regex) the answer must match, each.
    #[serde(default)]
    pub text_must: Vec<String>,
    /// Patterns the answer must not match.
    #[serde(default)]
    pub text_must_not: Vec<String>,
    /// The answer is only the silent mark (`true`) or is not (`false`).
    #[serde(default)]
    pub silent: Option<bool>,
    /// The answer reads aloud: a few sentences, no Markdown.
    #[serde(default)]
    pub spoken: bool,
    /// The answer, said a moment after the turn's quick phrase, goes on from it: it
    /// does not start anew («Да,», «Привет», «Сейчас посмотрю») nor says
    /// the phrase again (`grade::goes_on`).
    #[serde(default)]
    pub goes_on: bool,
}

/// A tool call to look for: `tool` is its name without the MCP server
/// («close_task»), or several names apart by `|`; `args` match a part of
/// its input: a text starting with `~` is a substring in any case, `null`
/// a key left out, anything else equal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Call {
    pub tool: String,
    #[serde(default)]
    pub args: Map<String, Value>,
}

/// The cases of a file: a JSON list.
pub fn parse(name: &str, text: &str) -> Result<Vec<Case>, String> {
    let cases: Vec<Case> = serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))?;
    for case in &cases {
        if case.turns.is_empty() {
            return Err(format!("{name}: case {} has no turns", case.id));
        }
        if let Some(n) = case.turns.iter().position(|t| t.user.is_none() && t.updates.is_empty()) {
            return Err(format!("{name}: case {} turn {} says nothing: give it user or updates", case.id, n + 1));
        }
    }
    let mut ids: Vec<&str> = cases.iter().map(|c| c.id.as_str()).collect();
    ids.sort_unstable();
    if let Some(w) = ids.windows(2).find(|w| w[0] == w[1]) {
        return Err(format!("{name}: two cases are called {}", w[0]));
    }
    Ok(cases)
}

/// The cases this build ships.
pub fn built_in() -> Result<Vec<Case>, String> {
    let mut all = Vec::new();
    for (name, text) in BUILT_IN {
        all.extend(parse(name, text)?);
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_cases_read_and_each_has_its_source() {
        let cases = built_in().unwrap();
        assert!(cases.len() >= 8, "{}", cases.len());
        for case in &cases {
            assert!(!case.source.trim().is_empty() && !case.experience.trim().is_empty(), "{}", case.id);
            for turn in &case.turns {
                for pattern in turn.expect.text_must.iter().chain(&turn.expect.text_must_not) {
                    regex::Regex::new(pattern).unwrap_or_else(|e| panic!("{}: {pattern}: {e}", case.id));
                }
            }
        }
        for kind in [Kind::Bad, Kind::Guard, Kind::Control] {
            assert!(cases.iter().any(|c| c.kind == kind), "{kind:?}: controls catch an overcorrecting fix");
        }
        assert!(cases.iter().any(|c| c.source.contains("#705")) && cases.iter().any(|c| c.source.contains("#706")));
    }

    #[test]
    fn a_turn_that_says_nothing_or_a_twin_id_is_refused() {
        let silent = r#"[{"id": "a", "kind": "bad", "source": "s", "experience": "e", "turns": [{}]}]"#;
        assert!(parse("x", silent).unwrap_err().contains("says nothing"));
        let twins = r#"[{"id": "a", "kind": "bad", "source": "s", "experience": "e", "turns": [{"user": "hi"}]},
                        {"id": "a", "kind": "guard", "source": "s", "experience": "e", "turns": [{"user": "hi"}]}]"#;
        assert!(parse("x", twins).unwrap_err().contains("two cases"));
    }
}
