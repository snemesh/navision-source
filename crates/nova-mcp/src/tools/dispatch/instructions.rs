// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `set_project_instructions`: a project's dispatcher rewrites its
//! project's instructions — what every agent of the project is told — and
//! nothing else of the project, which stays the user's. The service writes
//! only the asking dispatcher's own project and answers with what the text
//! was, so the call and its answer in the dispatcher's journal keep the old
//! text, the new one and why (`nova-agentd`'s `hub/project_instructions`).
//! The system's dispatcher has no project and no such tool.

use super::Dispatch;
use crate::tools::{text, Args, Tool};
use nova_agent::wire::{Message, Request};
use serde_json::Value;

/// The tool's name, as the service allows it without asking (`hub/dispatch_skills`).
pub(super) const NAME: &str = "set_project_instructions";

impl Dispatch {
    /// The tool, for a project's dispatcher only.
    pub(super) fn instructions_tools(&self) -> Vec<Value> {
        if self.project.is_none() {
            return Vec::new();
        }
        vec![Tool::new(
            NAME,
            "Rewrite your project's instructions: what every agent of the project — you, its tasks, the user's chats in it — is told \
             at its next start. Give the whole new text: it replaces the old one, which the answer quotes. Change them when the user \
             tells you how the project is to be run, or when a lesson should reach every task; a long way of working belongs in a \
             skill of the project instead, a detail of one task in that task. Nothing else of the project (folders, roles) changes. \
             Returns at once.",
        )
        .arg("text", "string", "The whole new instructions, short and in the project's language.")
        .arg("why", "string", "Why they change, in a sentence: kept with the change.")
        .json()]
    }

    /// `set_project_instructions`: what the service says changed.
    pub(super) fn set_instructions(&self, args: &Value) -> Result<Vec<Value>, String> {
        if self.project.is_none() {
            return Err("only a project's dispatcher has instructions of its project to set; you have none".into());
        }
        let args = Args(args);
        let new = args.text("text")?;
        let why = args.text("why").unwrap_or_default();
        self.reply(Request::ProjectInstructions { text: new, why }, |m| match m {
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
        let reply = |_: &Request| Ok(Message::Said { text: "The instructions of project «Веб» are changed (3 → 9 characters).".into() });
        let fake = Fake { seen: seen.clone(), reply: Box::new(reply) };
        (Dispatch::new(Box::new(fake), Some(1)).with_project(project.map(String::from)), seen)
    }

    #[test]
    fn only_a_projects_dispatcher_has_it() {
        let names = |d: &Dispatch| d.tools().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(!names(&dispatch(None).0).contains(&NAME.to_string()));
        assert!(names(&dispatch(Some("p1")).0).contains(&NAME.to_string()));
        let (d, seen) = dispatch(None);
        assert!(said(d.call(NAME, &json!({ "text": "x", "why": "y" }))).contains("only a project's dispatcher"));
        assert!(seen.lock().unwrap().is_empty(), "never asked");
    }

    #[test]
    fn the_whole_text_and_why_go_to_the_service_and_its_answer_back() {
        let (d, seen) = dispatch(Some("p1"));
        let out = said(d.call(NAME, &json!({ "text": "Приёмка по цели.", "why": "урок задачи 5" })));
        assert!(out.contains("are changed"), "{out}");
        assert_eq!(*seen.lock().unwrap(), [Request::ProjectInstructions { text: "Приёмка по цели.".into(), why: "урок задачи 5".into() }]);
        assert!(said(d.call(NAME, &json!({ "why": "y" }))).starts_with("error"), "no text, no change");
    }
}
