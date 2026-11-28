// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `settle_item`: a project's dispatcher closes an item of its scribe's
//! journal with its reason, or puts it off until the user speaks
//! (`nova-agentd`'s `hub/scribe_items`, [`Request::SettleItem`]).
//!
//! Why (#2003): the scribe holds an item open until a step its calls show
//! closes it, and an item of no task («Работа: писарь, пункт 3 — …») had
//! none — `note_goal` needs a task. An observer's concern found false, a
//! question already answered or one that waits until the user comes back
//! was told to the dispatcher at every turn.

use super::Dispatch;
use crate::tools::{text, Args, Tool};
use nova_agent::wire::{Message, Request};
use serde_json::Value;

/// The tool's name.
pub const NAME: &str = "settle_item";

impl Dispatch {
    pub(super) fn settle_item_tools(&self) -> Vec<Value> {
        if self.project.is_none() {
            return Vec::new();
        }
        vec![Tool::new(
            NAME,
            "Settle an item of your scribe's journal yourself, by its number («писарь, пункт 3» / «scribe, item 3»), when no step of \
             a task closes it: an observer's concern you checked and found false, a question you already answered, something that \
             waits until the user comes back to it, an item of no task («Работа») that you decided. «closed»: it is not told to you \
             again; «later»: not until the user next speaks to you, then it comes back once. Your reason is kept and shown to the \
             scribe instead of the item. Not to quiet an item that waits on a real step: tell, start or stop its task, put the \
             question to the user, or write the goal (note_goal) instead. Returns at once.",
        )
        .arg("item", "integer", "The item's number, as its line gives it.")
        .arg("how", "string", "closed, or later (until the user speaks to you).")
        .arg("why", "string", "Why, in a sentence, with the fact that shows it.")
        .json()]
    }

    pub(super) fn settle_item(&self, args: &Value) -> Result<Vec<Value>, String> {
        let Some(id) = self.me else { return Err("there is no dispatcher whose journal to settle".into()) };
        if self.project.is_none() {
            return Err("only a project's dispatcher has a scribe; you have none".into());
        }
        let a = Args(args);
        let item = match &args["item"] {
            Value::String(s) => s.trim().parse().map_err(|_| format!("item must be a whole number, not {s}"))?,
            _ => a.int("item")?,
        };
        let later = match a.text("how")?.trim().to_lowercase().as_str() {
            "closed" | "close" => false,
            "later" => true,
            other => return Err(format!("how must be closed or later, not {other}")),
        };
        let why = a.text("why")?.trim().to_string();
        if why.is_empty() {
            return Err("why is empty: say why, with the fact that shows it".into());
        }
        self.reply(Request::SettleItem { id, item, later, why }, |m| match m {
            Message::Said { text: said } => Ok(vec![text(said)]),
            other => Err(Box::new(other)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dispatch::tests::{said, Fake};
    use crate::tools::ToolSet;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn dispatch(project: Option<&str>) -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let reply = |_: &Request| Ok(Message::Said { text: "Item 3 is closed: not told to you again.".into() });
        let fake = Fake { seen: seen.clone(), reply: Box::new(reply) };
        (Dispatch::new(Box::new(fake), Some(1)).with_project(project.map(String::from)), seen)
    }

    #[test]
    fn a_projects_dispatcher_settles_an_item_by_its_number() {
        let names = |d: &Dispatch| d.tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(!names(&dispatch(None).0).contains(&NAME.to_string()), "the system's dispatcher has no scribe");
        let (d, seen) = dispatch(Some("p1"));
        assert!(names(&d).contains(&NAME.to_string()));
        assert!(said(d.call(NAME, &json!({ "item": "3", "how": "closed", "why": " ответ есть в журнале " }))).contains("closed"));
        assert!(said(d.call(NAME, &json!({ "item": 4, "how": "Later", "why": "ждём пользователя" }))).contains("Item 3"));
        assert!(said(d.call(NAME, &json!({ "item": 4, "how": "drop", "why": "x" }))).contains("closed or later"));
        assert!(said(d.call(NAME, &json!({ "item": 4, "how": "closed", "why": " " }))).contains("why is empty"));
        assert_eq!(
            *seen.lock().unwrap(),
            [
                Request::SettleItem { id: 1, item: 3, later: false, why: "ответ есть в журнале".into() },
                Request::SettleItem { id: 1, item: 4, later: true, why: "ждём пользователя".into() },
            ]
        );
    }
}
