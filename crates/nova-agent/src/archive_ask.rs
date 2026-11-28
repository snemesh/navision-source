// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's ask to archive (#1102). A dispatcher never archives by
//! itself — not tasks, not chats, not projects: on 2026-11-11 one archived
//! some forty unfinished tasks, judging by git alone and by nothing at all.
//! Its tools propose a list ([`crate::wire::Request::AskArchive`]); the
//! service shows it in the dispatcher's chat as an approval card of its own,
//! and only the user's «В архив» there archives them. Here: how such a card
//! is named and read, so the service that makes it and the window that
//! keeps it answerable past the dispatcher's turn say the same.

use crate::{words, Tool};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The ids of these approvals start so; the CLIs' own never do.
pub const PREFIX: &str = "archive-";

/// The ids of the commands out of the cage the service asks the user about
/// (`nova-agentd`'s `hub/host`); the CLIs' own never start so.
pub const HOST_PREFIX: &str = "host-";

/// The card's tool, as its approval names it.
pub const TOOL: &str = "archive_tasks";

/// A task the card asks to archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub id: u64,
    #[serde(default)]
    pub title: String,
}

/// Whether `approval` is a dispatcher's ask to archive.
pub fn is(approval: &str) -> bool {
    approval.starts_with(PREFIX)
}

/// Whether `approval` is the service's question, not the agent's CLI's: it
/// stays answerable after the agent's turn ends (and, an ask to archive,
/// after its agent sleeps).
pub fn outlives_turn(approval: &str) -> bool {
    is(approval) || approval.starts_with(HOST_PREFIX)
}

/// The card's tool for `tasks`.
pub fn tool(tasks: &[Asked]) -> Tool {
    Tool::Other { name: TOOL.into(), input: serde_json::json!({ "tasks": tasks }) }
}

/// The tasks `tool` asks to archive; none when it is no such card.
pub fn tasks(tool: &Tool) -> Vec<Asked> {
    match tool {
        Tool::Other { name, input } if name == TOOL => input.get("tasks").cloned().and_then(|t| serde_json::from_value(t).ok()).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// «5 «README»», or the id alone without a title.
pub fn named(t: &Asked) -> String {
    match t.title.trim() {
        "" => t.id.to_string(),
        title => format!("{} «{title}»", t.id),
    }
}

/// The card in a line, as a brief's waiting approval says it: «В архив: 5 «README», 7 «Обзор»».
pub fn line(input: &Value) -> Option<String> {
    let tasks: Vec<Asked> = input.get("tasks").cloned().and_then(|t| serde_json::from_value(t).ok())?;
    (!tasks.is_empty()).then(|| words::to_archive(&tasks.iter().map(named).collect::<Vec<_>>().join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_names_its_tasks_and_reads_back() {
        let asked = [Asked { id: 5, title: "README".into() }, Asked { id: 7, title: " ".into() }];
        let card = tool(&asked);
        assert_eq!(tasks(&card), asked);
        assert_eq!(card.summary(), words::to_archive("5 «README», 7"));
        assert!(tasks(&Tool::Command { command: "ls".into(), cwd: None }).is_empty());
    }

    #[test]
    fn the_services_questions_outlive_the_turn_and_the_clis_do_not() {
        assert!(is("archive-3") && outlives_turn("archive-3") && outlives_turn("host-1"));
        assert!(!is("host-1") && !outlives_turn("toolu_01") && !outlives_turn("a1"));
    }
}
