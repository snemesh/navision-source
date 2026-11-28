// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dispatcher's model is told, printed for evals
//! (`nova-agentd texts`): its instructions and the messages of task
//! updates, made by the same code the service tells them with, so an eval
//! (`nova-eval`) always tries the text of this build and never a copy.
//!
//! One request in JSON on stdin, the answer on stdout:
//! `{"dispatcher": {"machine": "This machine: …"}}` gives the dispatcher's
//! instructions with its tools and the names of those tools, in JSON
//! (`instructions`, `server`, `tools`); and
//! `{"updates": [{"task": Brief}, {"chat": Brief}, {"round": {"reason": "…", "open": 2}},
//! {"said": {"task": 5, "title": "…", "text": "…"}}, {"line": "…"}]}` the
//! message of updates, as text; `{"chat": {}}` the instructions of a chat
//! with NovaOS's tools (`instructions`, in JSON), for the desk eval.
//! The language is the process's (`NOVA_LANG`).

use crate::hub::{ledger, rounds, updates};
use nova_agent::Brief;
use serde::Deserialize;
use std::{io::Read, process::ExitCode};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ask {
    /// A dispatcher's secretary (`docs/system-brain/secretary.md`): its words and tools, for dispatcher `dispatcher`.
    Secretary {
        dispatcher: u64,
        /// Its Dispatcher's manner ([`nova_agent::soul::words`]), put as the service puts it (#1821).
        #[serde(default)]
        manner: Option<String>,
    },
    /// The dispatcher's instructions with its tools, on machine `machine`,
    /// and the tools it may use without asking; with `project` (its name),
    /// those of that project's dispatcher, its project told as the
    /// service tells it.
    Dispatcher {
        machine: String,
        #[serde(default)]
        project: Option<String>,
        /// The user turned its autopilot on ([`nova_agent::autopilot`]).
        #[serde(default)]
        autopilot: bool,
        /// The manner the user chose ([`nova_agent::soul::words`]), put as the service puts it.
        #[serde(default)]
        manner: Option<String>,
    },
    /// One message of task updates, its lines in this order.
    Updates(Vec<Line>),
    /// A chat's instructions with NovaOS's tools and no sudo (the desk
    /// eval's model acts through `nova-mcp` only).
    Chat {},
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    /// A task's progress, from its brief.
    Task(Brief),
    /// A chat of the user's own that waits for them, from its brief (`hub/decisions`).
    Chat(Brief),
    /// A round over the tasks the dispatcher asked for.
    Round {
        #[serde(default)]
        reason: String,
        open: usize,
    },
    /// What the user said to a task themselves.
    Said { task: u64, #[serde(default)] title: String, text: String },
    /// The dispatcher is on autopilot: its mode is said ahead of the lines.
    Autopilot,
    /// A line as it is («Охрана»'s warnings and the like).
    #[serde(rename = "line")]
    Raw(String),
}

/// `nova-agentd texts`: reads the request, prints the text.
pub fn print() -> ExitCode {
    let mut input = String::new();
    if let Err(err) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("nova-agentd texts: {err}");
        return ExitCode::FAILURE;
    }
    match told(&input) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("nova-agentd texts: {err}");
            ExitCode::FAILURE
        }
    }
}

/// The text `input` asks for.
pub(crate) fn told(input: &str) -> Result<String, String> {
    match serde_json::from_str::<Ask>(input).map_err(|e| e.to_string())? {
        Ask::Dispatcher { machine, project, autopilot, manner } => Ok(serde_json::json!({
            "instructions": dispatcher(&machine, project.as_deref(), autopilot, manner),
            "server": crate::dispatcher::SERVER,
            "tools": crate::dispatcher::tools(project.is_some()).collect::<Vec<_>>(),
            "tools_up_front": crate::dispatcher::TOOLS_UP_FRONT,
        })
        .to_string()),
        Ask::Secretary { dispatcher, manner } => Ok(serde_json::json!({
            "instructions": crate::secretary::told(dispatcher, true, manner, None),
            "server": crate::subtasks::SERVER,
            "tools": crate::secretary::TOOLS,
            "tools_up_front": true,
        })
        .to_string()),
        Ask::Chat {} => Ok(serde_json::json!({ "instructions": crate::instructions(false, true) }).to_string()),
        Ask::Updates(lines) => {
            let mut queue = updates::Updates::default();
            let autopilot = lines.iter().any(|l| matches!(l, Line::Autopilot));
            // Off, a card or a question that waits brings the line that only the user answers it (`hub::dispatch`).
            let waits = lines.iter().any(|l| matches!(l, Line::Task(b) | Line::Chat(b) if !b.pending.is_empty() || b.asks.is_some()));
            // On autopilot a chat of the user's that waits is told as the dispatcher's to decide (`Hub::line_for`).
            let users_chat = if autopilot { crate::words::autopilot::users_chat() } else { crate::words::decisions::users_chat() };
            for (n, line) in lines.into_iter().enumerate() {
                match line {
                    Line::Autopilot => {}
                    // A task speaks once a message: its later line replaces the earlier.
                    Line::Task(brief) => queue.note(brief.id, ledger::mark(updates::line(&brief), brief.state, brief.goal.as_ref())),
                    Line::Chat(brief) => {
                        let line = format!("{} ({users_chat})", updates::line(&brief));
                        queue.note(brief.id, ledger::mark(line, brief.state, brief.goal.as_ref()))
                    }
                    Line::Round { reason, open } => queue.round(rounds::line(&reason, open)),
                    Line::Said { task, title, text } => queue.heard(task, updates::said(task, &title, &text)),
                    // Raw lines keep their place among the tasks' (an id no task has).
                    Line::Raw(text) => queue.note(u64::MAX - n as u64, text),
                }
            }
            let told = queue.take(std::time::Instant::now()).ok_or_else(|| "no updates to tell".to_string())?;
            Ok(match (autopilot, waits) {
                (true, _) => crate::hub::autopilot::reminded(&told),
                (false, true) => crate::hub::autopilot::reminded_off(&told),
                (false, false) => told,
            })
        }
    }
}

/// What a dispatcher is told: the system's, or project `project`'s (in a
/// made-up folder), as `hub::dispatch::configure` and `Dispatch::give` put it.
fn dispatcher(machine: &str, project: Option<&str>, autopilot: bool, manner: Option<String>) -> String {
    let ours = crate::dispatcher::instructions_in(machine, true, project.is_some(), false, autopilot, manner.is_some());
    let told = project.map(|name| {
        let p = nova_agent::projects::Project { name: name.into(), folders: vec![format!("/home/user/projects/{name}")], ..Default::default() };
        p.context(nova_agent::projects::Role::Dispatcher)
    });
    crate::dispatcher::told(ours, manner, told)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_words::lang::{with, Lang};

    #[test]
    fn the_dispatcher_is_told_its_own_instructions_and_tools() {
        let said = with(Lang::En, || told(r#"{"dispatcher": {"machine": "This machine: box."}}"#)).unwrap();
        let said: serde_json::Value = serde_json::from_str(&said).unwrap();
        assert_eq!(said["instructions"], with(Lang::En, || crate::dispatcher::instructions("This machine: box.", true, false)));
        assert_eq!((said["server"].as_str(), said["tools"].as_array().map(Vec::len)), (Some("dispatch"), Some(crate::dispatcher::TOOLS.len())));
        assert_eq!(said["tools_up_front"], true, "#830: the eval starts it as the service does");
        let on = with(Lang::En, || told(r#"{"dispatcher": {"machine": "m", "autopilot": true}}"#)).unwrap();
        assert!(on.contains("Autopilot is on") && !said["instructions"].as_str().unwrap().contains("Autopilot is on"));
        let project = with(Lang::En, || told(r#"{"dispatcher": {"machine": "m", "project": "Сайт"}}"#)).unwrap();
        let project: serde_json::Value = serde_json::from_str(&project).unwrap();
        let text = project["instructions"].as_str().unwrap();
        assert!(text.contains("tidy_project") && text.contains("project «Сайт»") && text.contains("You are its dispatcher"), "{text}");
        assert_eq!(project["tools"].as_array().and_then(|t| t.last()).and_then(|t| t.as_str()), Some("tidy_project"));
    }

    #[test]
    fn a_chat_is_told_the_instructions_with_novas_tools() {
        let said: serde_json::Value = serde_json::from_str(&told(r#"{"chat": {}}"#).unwrap()).unwrap();
        assert_eq!(said["instructions"], crate::instructions(false, true));
        assert!(said["instructions"].as_str().unwrap().contains("`nova` MCP tools"));
    }

    #[test]
    fn updates_are_one_message_as_the_service_tells_it() {
        let input = r#"{"updates": [
            {"round": {"reason": "сборка", "open": 1}},
            {"task": {"id": 5, "title": "тесты", "state": "idle", "text": "Все 120 тестов прошли."}},
            {"said": {"task": 5, "title": "тесты", "text": "и линтер"}}
        ]}"#;
        let said = with(Lang::Ru, || told(input)).unwrap();
        let lines: Vec<&str> = said.lines().collect();
        assert_eq!(lines[0], with(Lang::Ru, nova_agent::words::updates));
        assert!(lines[1].starts_with(with(Lang::Ru, nova_agent::words::round)) && lines[1].contains("«сборка»"), "{said}");
        assert_eq!(lines[2], "Задача 5 «тесты»: человек сам написал ей: «и линтер»", "what the user said goes before the task's line");
        assert_eq!(lines[3], "Задача 5 «тесты»: закончила, ответ: «Все 120 тестов прошли.»; цели в журнале нет", "as the hub marks it");
        let judged = r#"{"updates": [{"task": {"id": 5, "title": "тесты", "state": "idle", "text": "Да.", "goal": {"goal": "Зелёный CI", "done_when": "CI на main зелёный"}}}]}"#;
        let said = with(Lang::Ru, || told(judged)).unwrap();
        assert!(said.ends_with("цель по журналу: «Зелёный CI», достигнута, когда: «CI на main зелёный»"), "{said}");
        assert!(told(r#"{"updates": []}"#).is_err());
        assert!(told("{}").is_err());
    }
}
