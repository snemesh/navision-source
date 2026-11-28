// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a call asks in words of its own: `start_task`'s task, whichever
//! way the model put it, and `answer_task`'s answers.

use serde_json::Value;

/// What `start_task` was asked to do. The dispatcher's CLI loads this
/// tool's schema only when it searches for it (Claude Code's deferred MCP
/// tools), and before that a model calls it the way it calls its own
/// subagents (`Agent`: `description`, `prompt`) — seen live 2026-10-27:
/// the first call failed and the task started on the retry. That shape
/// says the same thing, so it is taken: the prompt is the task, the
/// description its first line when the prompt does not have it.
pub(in crate::tools) fn task_of(args: &Value) -> Result<String, String> {
    let field = |key: &str| args[key].as_str().map(str::trim).filter(|t| !t.is_empty());
    let task = match (field("task"), field("prompt"), field("description")) {
        (Some(task), ..) => task.to_string(),
        (None, Some(prompt), Some(what)) if !prompt.contains(what) => format!("{what}\n\n{prompt}"),
        (None, Some(prompt), _) => prompt.to_string(),
        (None, None, Some(what)) => what.to_string(),
        (None, None, None) => return Err("task must say what to do: start_task takes `task` (text), complete and self-contained".into()),
    };
    Ok(task)
}

/// answer_task's `answer`: one answer per question of the task's question,
/// as a list or as lines of one text; `None` when there is none.
pub(in crate::tools) fn answers(value: &Value) -> Option<Vec<String>> {
    let answers: Vec<String> = match value {
        Value::String(s) => s.lines().map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect(),
        Value::Array(items) => items.iter().filter_map(Value::as_str).map(str::trim).filter(|a| !a.is_empty()).map(String::from).collect(),
        _ => return None,
    };
    (!answers.is_empty()).then_some(answers)
}
