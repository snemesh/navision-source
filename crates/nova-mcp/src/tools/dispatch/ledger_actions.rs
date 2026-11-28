// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Journal settings actions reuse hub's ledger; no second history or goal store.
use super::Dispatch;
use crate::tools::{text, Args, Tool};
use nova_agent::{ledger::{Change, Status}, wire::{Message, Request}};
use serde_json::Value;

impl Dispatch {
    pub(super) fn ledger_action_tools(&self) -> Vec<Value> {
        vec![
            Tool::new("reopen_goal", "Return an accepted or dropped goal to work, with a mandatory reason. Uses the hub ledger. Returns at once.")
                .arg("id", "integer", "The chat or task id.")
                .arg("reason", "string", "Why this goal must return to work.").json(),
            Tool::new("goal_history", "Read the goal and its recorded decisions from the hub ledger, \
                including historical judgments when available. Returns at once.")
                .arg("id", "integer", "The chat or task id.").read_only().json(),
        ]
    }

    pub(super) fn reopen_goal(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let reason = Args(args).text("reason")?;
        if reason.trim().is_empty() { return Err("A reason is required to reopen a goal.".into()); }
        self.done(Request::Goal { id, change: Change { status: Some(Status::Open), note: Some(reason), ..Change::default() } })?;
        Ok(vec![text(format!("Goal of chat {id} returned to work."))])
    }

    pub(super) fn goal_history(&self, args: &Value) -> Result<Vec<Value>, String> {
        let id = self.task(args)?;
        let entries = self.reply(Request::Ledger, |message| match message {
            Message::Ledger { entries } => Ok(entries),
            other => Err(Box::new(other)),
        })?;
        let entry = entries.into_iter().find(|entry| entry.id == id).ok_or("No accessible ledger entry for this chat.")?;
        Ok(vec![text(serde_json::to_string(&entry).map_err(|e| e.to_string())?)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{dispatch::tests::Fake, ToolSet};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    #[test]
    fn reopen_goal_requires_a_reason_and_sends_the_same_goal_change_as_ui() {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let fake = Fake { seen: seen.clone(), reply: Box::new(|_| Ok(Message::Ok)) };
        let dispatch = Dispatch::new(Box::new(fake), Some(1));
        assert!(dispatch.call("reopen_goal", &json!({"id":2,"reason":" "})).unwrap().is_err());
        assert!(seen.lock().unwrap().is_empty());
        assert!(dispatch.call("reopen_goal", &json!({"id":2,"reason":"new evidence"})).unwrap().is_ok());
        assert_eq!(*seen.lock().unwrap(), vec![Request::Goal { id: 2, change: Change {
            status: Some(Status::Open), note: Some("new evidence".into()), ..Change::default()
        } }]);
    }
}
