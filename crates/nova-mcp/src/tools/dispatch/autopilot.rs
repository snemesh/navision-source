// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's tools on autopilot ([`nova_agent::autopilot`]): the
//! user handed it their own decisions, and the service started its agent
//! so ([`nova_agent::autopilot::VAR`]). `answer_task` says the decision is
//! its own, `task_mode` sets how freely a task acts, and what it asks to
//! archive it also answers. Off autopilot none of this is offered, and the
//! service's door refuses it whatever the tools say (`hub/autopilot`).

use super::{Ask, Failure, Dispatch};
use crate::tools::{text, Args, Tool};
use nova_agent::{
    archive_ask::{self, Asked},
    words,
    wire::Request,
    Autonomy, Decision,
};
use serde_json::Value;

/// `task_mode`'s modes, by the names the wire knows them.
const MODES: [(&str, Autonomy); 5] =
    [("plan", Autonomy::Plan), ("ask", Autonomy::Ask), ("accept_edits", Autonomy::AcceptEdits), ("reviewed", Autonomy::Reviewed), ("auto", Autonomy::Auto)];

impl Dispatch {
    /// The same, on autopilot or off.
    pub fn with_autopilot(self, autopilot: bool) -> Self {
        Self { autopilot, ..self }
    }

    /// What `answer_task` says of itself: the user's word passed on, or,
    /// on autopilot, the dispatcher's own decision.
    pub(super) fn answer_task_about(&self) -> String {
        let question = words::question(&words::choices("…", "…"));
        match self.autopilot {
            false => format!(
                "Answer a task's permission request, or its question with options («{question}»), in the user's place — only while the \
                 user has your autopilot on. It is off now: the service refuses this, also after the user said yes or an option to you, \
                 for their words to you are no answer to a card. The user answers a task's card themselves, on the card NovaOS shows \
                 them in your chat (and reads aloud in a voice talk): tell them which task asks what. Returns at once."
            ),
            true => format!(
                "Answer a task's permission request, or its question with options («{question}»). The user turned your autopilot on: \
                 you decide in their place, at once and without asking them — after you looked with task_status at what exactly the \
                 task wants to do or asks. A command out of the sandbox is yours to allow too. The service writes your decision down \
                 for the user. Returns at once."
            ),
        }
    }

    /// `task_mode`, on autopilot only.
    pub(super) fn autopilot_tools(&self, id: &str) -> Vec<Value> {
        if !self.autopilot {
            return Vec::new();
        }
        let modes = MODES.map(|(name, _)| name).join(", ");
        vec![Tool::new(
            "task_mode",
            "Set how freely a task of yours acts from now on (its permission mode), in the user's place while your autopilot is on: \
             plan — it only looks and plans; ask — it asks before every change and command; accept_edits — it edits files alone, \
             commands still ask; reviewed — a model reviews each action; auto — it asks nothing. Never freer than your own mode: \
             the service refuses that. The service writes the change down for the user. Returns at once.",
        )
        .arg("id", "integer", id)
        .arg("mode", "string", &format!("One of: {modes}."))
        .json()]
    }

    /// `task_mode`: task `id` acts in `mode`.
    pub(super) fn task_mode(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let name = Args(args).text("mode")?;
        let wanted = name.trim().to_lowercase().replace(['-', ' '], "_");
        let Some((name, mode)) = MODES.into_iter().find(|(n, _)| *n == wanted) else {
            return Err(format!("mode must be one of {}, not {name}", MODES.map(|(n, _)| n).join(", ")));
        };
        self.done(Request::Configure { id, model: None, autonomy: Some(mode) })?;
        Ok(vec![text(format!("Task {id} acts in mode {name} from now on."))])
    }

    /// The ask to archive `tasks` (card `approval` in this dispatcher's
    /// chat) is its own to answer: what to tell the model. `None`: the
    /// service refused (an older service, which leaves the card to the
    /// person): the card waits for them. A service
    /// that did not answer is said as it is: whether it took the answer is
    /// not known, and «the card waits» may be untrue (#1594).
    pub(super) fn archive_asked(&self, me: u64, approval: String, tasks: &[Asked]) -> Result<Option<String>, String> {
        match self.service.done(Request::Answer { id: me, approval, decision: Decision::Allow }) {
            Ok(()) => {}
            Err(Failure::Refused(_)) => return Ok(None),
            Err(lost @ Failure::Unreachable(_)) => return Err(lost.into()),
        }
        let named: Vec<String> = tasks.iter().map(archive_ask::named).collect();
        Ok(Some(format!(
            "You answered the card yourself: {} go to the archive now, those still idle (reopen_task brings one back). \
             You hear in your updates what became of each; say it is archived only once an update says so.",
            named.join(", ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{said, world, Fake};
    use super::*;
    use crate::tools::ToolSet;
    use nova_agent::wire::Message;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn off_autopilot_the_tools_are_as_before_and_on_it_they_are_its_own_decisions() {
        let (off, _) = world(vec![]);
        let about = |d: &Dispatch, name: &str| d.tools().into_iter().find(|t| t["name"] == name).map(|t| t["description"].as_str().unwrap().to_string());
        assert!(about(&off, "answer_task").unwrap().contains("the service refuses this"));
        assert!(about(&off, "task_mode").is_none(), "not offered");
        let (on, seen) = world(vec![]);
        let on = on.with_autopilot(true);
        let answer = about(&on, "answer_task").unwrap();
        assert!(answer.contains("you decide in their place") && !answer.contains("never decide on your own"), "{answer}");
        assert!(about(&on, "task_mode").unwrap().contains("Never freer than your own mode"));
        assert_eq!(said(on.call("task_mode", &json!({ "id": "5", "mode": "Accept-Edits" }))), "Task 5 acts in mode accept_edits from now on.");
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::Configure { id: 5, model: None, autonomy: Some(Autonomy::AcceptEdits) }));
        assert!(said(on.call("task_mode", &json!({ "id": 5, "mode": "god" }))).starts_with("error: mode must be one of"));
        assert!(said(on.call("task_mode", &json!({ "id": 1, "mode": "ask" }))).starts_with("error"), "never the dispatcher itself");
    }

    #[test]
    fn a_mode_is_said_set_only_when_the_service_said_ok() {
        let wrong = |_: &Request| Ok(Message::Sessions { sessions: vec![], limits: vec![] });
        let d = Dispatch::new(Box::new(Fake { seen: Default::default(), reply: Box::new(wrong) }), Some(1)).with_autopilot(true);
        let out = said(d.call("task_mode", &json!({ "id": 5, "mode": "ask" })));
        assert!(out.starts_with("error: unexpected reply"), "{out}");
    }

    /// The card is made, then the service is gone (`lost`) or says no.
    struct Gone {
        lost: bool,
    }

    impl super::super::Service for Gone {
        fn request(&self, req: Request) -> Result<Message, Failure> {
            match (req, self.lost) {
                (Request::AskArchive { tasks, .. }, _) => Ok(Message::ArchiveAsked {
                    approval: "archive-1".into(),
                    tasks: tasks.iter().map(|&id| Asked { id, title: format!("Задача {id}") }).collect(),
                }),
                (_, true) => Err(Failure::Unreachable("nova-agentd does not answer at /run/agentd.sock (Connection refused)".into())),
                (_, false) => Err(Failure::Refused("the autopilot is off: the card is the user's".into())),
            }
        }
    }

    #[test]
    fn a_lost_service_is_no_autopilot_turned_off() {
        let d = Dispatch::new(Box::new(Gone { lost: true }), Some(1)).with_autopilot(true);
        let out = said(d.call("close_task", &json!({ "id": 5 })));
        assert!(out.starts_with("error: nova-agentd does not answer"), "never «the card waits for the user»: {out}");
        let d = Dispatch::new(Box::new(Gone { lost: false }), Some(1)).with_autopilot(true);
        let out = said(d.call("close_task", &json!({ "id": 5 })));
        assert!(out.starts_with("Not archived yet: one card in your chat"), "refused: the card waits for the user: {out}");
    }

    #[test]
    fn on_autopilot_what_it_asks_to_archive_it_answers_itself() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::AskArchive { tasks, .. } => {
                    Message::ArchiveAsked { approval: "archive-1".into(), tasks: tasks.iter().map(|&id| Asked { id, title: format!("Задача {id}") }).collect() }
                }
                _ => Message::Ok,
            })
        };
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1)).with_autopilot(true);
        let out = said(d.call("close_task", &json!({ "id": 5 })));
        let asked = [Request::AskArchive { id: 1, tasks: vec![5] }, Request::Answer { id: 1, approval: "archive-1".into(), decision: Decision::Allow }];
        assert_eq!(*seen.lock().unwrap(), asked, "the card, then its own answer: never a plain Close");
        assert!(out.starts_with("You answered the card yourself: 5 «Задача 5»"), "{out}");
    }
}
