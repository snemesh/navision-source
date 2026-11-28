// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's hold on the user's own desktop ([`nova_agent::user_desk`]):
//! only when the user wrote down beforehand that it may, and on autopilot or
//! when the user asked for it in the conversation (a turn their own words
//! started), it lends the desktop to a task for a while (`grant_user_desk`),
//! takes it back (`revoke_user_desk`) and sees what is lent (`user_desk_grants`).
//! The service decides: these tools only ask it, and say its refusal as it is.

use super::{local_clock, Dispatch};
use crate::tools::{text, Args, Tool};
use nova_agent::{
    user_desk::{Act, State, DEFAULT_MINUTES, MAX_MINUTES},
    wire::{Message, Request},
};
use serde_json::Value;

impl Dispatch {
    /// The three tools, on and off autopilot: the service decides whether a lend goes ([`nova_agent::user_desk`]).
    pub(super) fn user_desk_tools(&self, id: &str) -> Vec<Value> {
        vec![
            Tool::new(
                "grant_user_desk",
                format!(
                    "Lend the user's own desktop to one of your tasks for a while, so its desk_use(\"user\") goes through without the \
                     consent window. Only when the user wrote down in Settings that you may (otherwise the service refuses and the task's \
                     desk_use(\"user\") asks the user in a window, as before), and either on autopilot or when the user asked in this \
                     conversation, in their own words of this turn, for something to be done or checked on their own desktop («проверь \
                     админку на моём столе») — the service lends off autopilot only in a turn the user's own words started, never on a \
                     task's report or the service's news. Without such a request checks and tests go on the testing desktop. While lent, \
                     the task sees and touches everything on the user's desktop, their signed-in apps too: lend for the work the user \
                     asked for, tell the task to do only that and come back. The lease ends by itself after ttl minutes (default \
                     {DEFAULT_MINUTES}, at most {MAX_MINUTES}), when the task closes, when your autopilot goes off or the user takes it \
                     back (the task's card, «Забрать»); every lend is written down for the user. Returns at once."
                ),
            )
            .arg("task", "integer", id)
            .arg("why", "string", "What the task will do on the user's desktop and what for, a sentence in the user's language: the user reads it")
            .optional("ttl", "integer", "Minutes the lease lasts")
            .json(),
            Tool::new(
                "revoke_user_desk",
                "Take the user's desktop back from a task of yours: its next desktop tool goes to its testing desktop. Returns at once.",
            )
                .arg("task", "integer", id)
                .json(),
            Tool::new(
                "user_desk_grants",
                "Whether the user allows lending their desktop, what is lent to your tasks now (until when, why) and the latest lends and their \
                 ends. Returns at once.",
            )
                .read_only()
                .json(),
        ]
    }

    /// `grant_user_desk`, `revoke_user_desk`, `user_desk_grants`; `None`: another tool.
    pub(super) fn user_desk_call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        let act = match name {
            "grant_user_desk" => self.lend(args),
            "revoke_user_desk" => Args(args).int("task").map(|task| Act::Revoke { task }),
            "user_desk_grants" => Ok(Act::List),
            _ => return None,
        };
        Some(act.and_then(|act| {
            let state = self.reply(Request::UserDesk { act }, |m| match m {
                Message::UserDesk { state } => Ok(state),
                other => Err(Box::new(other)),
            })?;
            Ok(vec![text(said(&state))])
        }))
    }

    fn lend(&self, args: &Value) -> Result<Act, String> {
        let a = Args(args);
        let task = a.int("task")?;
        if Some(task) == self.me {
            return Err("that is you, the dispatcher, not a task".into());
        }
        let minutes = match &args["ttl"] {
            Value::Null => None,
            v => Some(v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).ok_or("ttl must be whole minutes")? as u32),
        };
        Ok(Act::Grant { task, why: a.text("why")?, minutes })
    }
}

/// The state as the dispatcher reads it.
fn said(state: &State) -> String {
    let mut out = match &state.consent.since {
        _ if !state.consent.on => "The user does not allow lending their desktop now.".to_string(),
        Some(since) => format!("The user allows lending their desktop (since {}).", local_clock(*since)),
        None => "The user allows lending their desktop.".to_string(),
    };
    if state.leases.is_empty() {
        out.push_str(" Nothing is lent to your tasks now.");
    }
    for l in &state.leases {
        out.push_str(&format!("\nLent to task {} until {}: {}", l.task, local_clock(l.until), l.why));
    }
    let latest: Vec<_> = state.log.iter().rev().take(10).collect();
    if !latest.is_empty() {
        out.push_str("\nLatest, newest first:");
    }
    for e in latest {
        out.push_str(&format!("\n{} task {} — {} (until {}): {}", local_clock(e.at), e.task, e.event.words(), local_clock(e.until), e.why));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::tests::{world, Fake};
    use super::*;
    use nova_agent::user_desk::{Consent, Lease};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn the_tools_are_offered_on_and_off_autopilot_and_ask_the_service() {
        let (d, _) = world(vec![]);
        assert_eq!(d.user_desk_tools("id").len(), 3, "off autopilot too: the user may ask for it in the conversation");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let lease = Lease { task: 5, by: 1, why: "закрыть окно".into(), until: 0, since: 0 };
        let reply = move |_: &Request| Ok(Message::UserDesk { state: Box::new(State { consent: Consent { on: true, since: None }, leases: vec![lease.clone()], log: vec![] }) });
        let d = Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1)).with_autopilot(true);
        let names: Vec<String> = d.user_desk_tools("id").iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["grant_user_desk", "revoke_user_desk", "user_desk_grants"]);
        let out = d.user_desk_call("grant_user_desk", &json!({ "task": 5, "why": "закрыть окно", "ttl": "15" })).unwrap().unwrap();
        assert!(out[0]["text"].as_str().unwrap().contains("Lent to task 5"), "{out:?}");
        assert_eq!(seen.lock().unwrap()[0], Request::UserDesk { act: Act::Grant { task: 5, why: "закрыть окно".into(), minutes: Some(15) } });
        assert!(d.user_desk_call("grant_user_desk", &json!({ "task": 1, "why": "x" })).unwrap().is_err(), "not to itself");
        assert!(d.user_desk_call("grant_user_desk", &json!({ "task": 5 })).unwrap().is_err(), "why is asked");
        d.user_desk_call("revoke_user_desk", &json!({ "task": 5 })).unwrap().unwrap();
        assert_eq!(seen.lock().unwrap().last(), Some(&Request::UserDesk { act: Act::Revoke { task: 5 } }));
        assert!(d.user_desk_call("tasks", &json!({})).is_none());
    }
}
