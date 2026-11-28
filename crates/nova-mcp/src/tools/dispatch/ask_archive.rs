// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `close_task`: the dispatcher archives tasks (#1102) by a card in its
//! chat that it answers at once (`nova-agentd`'s `hub/archive_ask`; since
//! 2026-11-20 the user is not asked); never a chat or a project.
//! `tidy_project` does the same for the safe tasks it names
//! ([`super::tidy`]). The tool's answer says the archive goes when an
//! update says so, so the model does not tell the user it went before.

use super::Dispatch;
use crate::tools::{text, Tool};
use nova_agent::{
    archive_ask::{self, Asked},
    wire::{Message, Request},
};
use serde_json::Value;

impl Dispatch {
    pub(super) fn close_task_tool(&self) -> Value {
        Tool::new(
            "close_task",
            "Archive tasks: one card listing them goes in your chat and you answer it at once (their agents stop, they leave \
             the list; their conversations stay, reopen_task brings one back). \
             Use it when the user asks to close or archive a task, or when a task's work is done and checked — never a task \
             that asks a question, failed or has steps left. Name every task for the card in one call (ids); more calls in \
             the same turn only add to the same card. \
             Returns at once.",
        )
        .optional("id", "integer", "The task to offer for the archive (from tasks).")
        .optional_ints("ids", "More tasks for the same card.")
        .json()
    }

    /// `close_task`: the tasks of `id` and `ids` asked of the user.
    pub(super) fn close_task(&self, args: &Value) -> Result<Vec<Value>, String> {
        let mut wanted = ids(&args["id"], "id")?;
        wanted.extend(ids(&args["ids"], "ids")?);
        if wanted.is_empty() {
            return Err("name the task to offer for the archive: id (and ids for more)".into());
        }
        if self.me.is_some_and(|me| wanted.contains(&me)) {
            return Err("that is you, the dispatcher, not a task".into());
        }
        Ok(vec![text(self.ask_archive(wanted)?)])
    }

    /// Ask the user to archive `tasks` on a card in this dispatcher's
    /// chat: what to tell the model.
    pub(super) fn ask_archive(&self, tasks: Vec<u64>) -> Result<String, String> {
        let Some(me) = self.me else { return Err("there is no dispatcher's chat to ask the user in".into()) };
        let (approval, tasks) = self.reply(Request::AskArchive { id: me, tasks }, |m| match m {
            Message::ArchiveAsked { approval, tasks } => Ok((approval, tasks)),
            other => Err(Box::new(other)),
        })?;
        // The card is its own to answer, autopilot or not: archiving asks the person nothing (their rule of
        // 2026-11-20 — only sending in their name does), and an archived task comes back by reopen_task.
        Ok(self.archive_asked(me, approval, &tasks)?.unwrap_or_else(|| asked(&tasks)))
    }
}

/// What the model is told of an ask: nothing is archived yet, and the
/// card is one for the turn. 2026-11-12: «tell the user in a sentence»
/// in every answer, five calls for five tasks — the answer now names the
/// whole card and asks for one word on it after the last call, not one
/// per call: the dispatcher speaks as it goes.
fn asked(tasks: &[Asked]) -> String {
    let named: Vec<String> = tasks.iter().map(archive_ask::named).collect();
    format!(
        "Not archived yet: one card in your chat now asks the user to archive {} ({} in all); more tasks offered in this \
         turn join the same card. Only the user's «В архив» there archives them; you hear in your updates what became of \
         each. Once you have offered everything, tell the user once, for the whole card, what you offer to \
         archive and that the card is in the chat — nothing per task, nothing after each call. Never say it is archived \
         before an update says so.",
        named.join(", "),
        named.len()
    )
}

/// Task ids of argument `name`: numbers, or numbers as text («5», «#5»); a
/// list or one alone; none when left out.
pub(super) fn ids(value: &Value, name: &str) -> Result<Vec<u64>, String> {
    let one = |v: &Value| v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok()));
    match value {
        Value::Null => Ok(Vec::new()),
        Value::Array(items) => items.iter().map(|v| one(v).ok_or_else(|| format!("{name} takes task ids, not {v}"))).collect(),
        v => one(v).map(|id| vec![id]).ok_or_else(|| format!("{name} takes task ids, not {v}")),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{said, Fake};
    use super::*;
    use crate::tools::ToolSet;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn dispatch() -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = |req: &Request| -> Result<Message, String> {
            Ok(match req {
                Request::AskArchive { tasks, .. } => {
                    let tasks = tasks.iter().map(|&id| Asked { id, title: format!("Задача {id}") }).collect();
                    Message::ArchiveAsked { approval: "archive-1".into(), tasks }
                }
                _ => Message::Ok,
            })
        };
        (Dispatch::new(Box::new(Fake { seen: seen.clone(), reply: Box::new(reply) }), Some(1)), seen)
    }

    /// #1102: on 2026-11-11 a dispatcher archived ~40 unfinished tasks by
    /// close_task alone: it still archives by a card, a record in its chat,
    /// never a plain Close — and answers the card itself, the person is not
    /// asked (their rule of 2026-11-20).
    #[test]
    fn close_task_puts_a_card_and_answers_it_itself() {
        let (d, seen) = dispatch();
        let out = said(d.call("close_task", &json!({ "id": 5, "ids": ["#6", 7] })));
        let asked = [Request::AskArchive { id: 1, tasks: vec![5, 6, 7] }, Request::Answer { id: 1, approval: "archive-1".into(), decision: nova_agent::Decision::Allow }];
        assert_eq!(*seen.lock().unwrap(), asked, "the card, then its own answer: never a Close");
        assert!(out.starts_with("You answered the card yourself") && out.contains("5 «Задача 5», 6 «Задача 6», 7 «Задача 7»"), "{out}");
        assert!(out.contains("say it is archived only once an update says so") && out.contains("reopen_task"), "{out}");
        assert!(said(d.call("close_task", &json!({ "id": "1" }))).contains("that is you"));
        assert!(said(d.call("close_task", &json!({}))).starts_with("error: name the task"));
        let tool = d.close_task_tool();
        let about = tool["description"].as_str().unwrap();
        assert!(about.contains("you answer it at once") && !about.contains("You never archive"), "{about}");
        assert!(about.contains("add to the same card"), "{about}");
    }

    #[test]
    fn ids_come_as_numbers_text_or_one() {
        assert_eq!(ids(&json!([5, "#6", " 7"]), "ids").unwrap(), [5, 6, 7]);
        assert_eq!(ids(&json!(5), "id").unwrap(), [5]);
        assert!(ids(&Value::Null, "id").unwrap().is_empty());
        assert!(ids(&json!(["пять"]), "ids").unwrap_err().contains("ids takes task ids"));
    }
}
