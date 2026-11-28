// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a step of an agent is called, in words, wherever the person reads it: the Помощник's transcript and its
//! live line (`nova-brain-app`, `ui/transcript/steps.rs`) and the phone's activity (`nova-agentd`, `phone/activity.rs`).
//! A command as typed (its first line), a file by its path, NovaOS's and the dispatcher's tools by what they do; the
//! agent's own bookkeeping (`ToolSearch`) is not a step the person sees at all ([`hidden`]).

pub use crate::words::steps as words;
use crate::Tool;
use words as w;

/// The agent's own bookkeeping, which does nothing the user would see.
pub fn hidden(tool: &Tool) -> bool {
    let bookkeeping = ["ToolSearch", "TodoWrite", "TaskCreate", "TaskUpdate", "TaskList", "TaskGet", "ExitPlanMode"];
    matches!(tool, Tool::Other { name, .. } if bookkeeping.contains(&name.as_str()))
}

/// What a step does, in words: a command as typed (its first line), a
/// file by its path, NovaOS's and the dispatcher's tools by what they do.
pub fn label(tool: &Tool) -> String {
    match tool {
        Tool::Command { command, .. } => {
            let first = command.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            let more = if command.trim().lines().count() > 1 { " …" } else { "" };
            format!("$ {first}{more}")
        }
        Tool::Edit { path, .. } => w::edit(&nova_paths::xdg::tilde(path)),
        Tool::Read { path } => w::read(&nova_paths::xdg::tilde(path)),
        Tool::Search { query } => w::find(query),
        Tool::Web { query } => w::web(query),
        Tool::Other { name, input } => other(name, input),
    }
}

/// A tool of NovaOS (`nova · …`), of the dispatcher (`dispatch · …`), or
/// any other by its name.
fn other(name: &str, input: &serde_json::Value) -> String {
    let arg = |key: &str| input.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let Some((server, tool)) = name.split_once(" · ") else { return name.to_string() };
    let said = match (server, tool) {
        ("dispatch", "start_task") => arg("task").map_or(w::start_task().into(), |t| w::start_named(&short(&t))),
        // A task's own subtasks (`docs/system-brain/subtasks.md`).
        ("subtasks", "start_task") => arg("task").map_or(w::start_subtask().into(), |t| w::start_subtask_named(&short(&t))),
        ("subtasks", "answer_question") => w::answer_task().into(),
        ("dispatch" | "subtasks", "tasks") => w::see_tasks().into(),
        ("dispatch" | "subtasks", "task_status") => w::task_status().into(),
        ("dispatch" | "subtasks", "project_summary") => w::project_summary().into(),
        ("dispatch", "project_status") => w::project_status().into(),
        ("dispatch" | "subtasks", crate::PAUSE_MICROPHONE) => w::pause_microphone().into(),
        ("dispatch" | "subtasks", "tell_task") => w::tell_task().into(),
        ("dispatch", "answer_task") => match arg("decision").as_deref() {
            Some("allow") => w::allow_task().into(),
            Some("allow_session") => w::allow_task_all().into(),
            Some("deny") => w::refuse_task().into(),
            _ => w::answer_task().into(),
        },
        ("dispatch" | "subtasks", "stop_task") => w::stop_task().into(),
        ("dispatch", "close_task") => w::archive_task().into(),
        ("dispatch", "check_back") => match input.get("minutes").and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok())) {
            Some(0) => w::no_round().into(),
            Some(m) => w::round_in(&m.to_string()),
            None => w::set_round().into(),
        },
        ("dispatch", "allow" | "allow_session") => w::allow_task().into(),
        ("dispatch", "deny") => w::deny_task().into(),
        ("nova", "screenshot" | "pick_screenshot") => w::screenshot().into(),
        ("nova", "windows") => w::see_windows().into(),
        ("nova", "apps") => w::see_apps().into(),
        ("nova", "projects") => w::see_projects().into(),
        ("nova", "system_status") => w::check_system().into(),
        ("nova", "launch_app") => arg("name").map_or(w::open_app().into(), |n| w::open_named(&n)),
        ("nova", "open_folder") => arg("path").map_or(w::open_folder().into(), |p| w::open_folder_at(&nova_paths::xdg::tilde(&p))),
        ("nova", "click") => w::click().into(),
        ("nova", "type_text") => w::type_text().into(),
        ("nova", "press_keys") => arg("combo").map_or(w::press_keys().into(), |k| w::press(&k)),
        ("nova", "scroll") => w::scroll().into(),
        ("nova", "drag") => w::drag().into(),
        ("nova", "pointer_move") => w::pointer_move().into(),
        ("nova", "wait_settled") => w::wait_settled().into(),
        ("nova", "say") => w::say().into(),
        ("nova", "restart_novaos") => match arg("act").as_deref() {
            Some("now") => w::restart_now().into(),
            Some("cancel") => w::restart_cancel().into(),
            Some("status") => w::restart_status().into(),
            _ => w::restart_later().into(),
        },
        ("nova", "browser_open") => w::open_browser().into(),
        ("nova", "web_page") => w::read_page().into(),
        ("nova", "ui_tree" | "ui_find" | "ui_focused") => w::study_window().into(),
        ("nova", t) => format!("NovaOS: {}", t.replace('_', " ")),
        (s, t) => format!("{s}: {}", t.replace('_', " ")),
    };
    said
}

/// The first line of `text`, cut to a few words.
fn short(text: &str) -> String {
    let line = text.trim().lines().next().unwrap_or("");
    match line.char_indices().nth(48) {
        // Cut at a space, not inside a word.
        Some((at, _)) => format!("{}…", line[..at].rsplit_once(' ').map_or(&line[..at], |(head, _)| head).trim_end_matches([' ', ','])),
        None => line.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_told_as_the_transcript_tells_it() {
        let cmd = |c: &str| Tool::Command { command: c.into(), cwd: None };
        assert_eq!(label(&cmd("git push origin HEAD\ngh pr create --draft")), "$ git push origin HEAD …", "the first line of a command");
        assert_eq!(label(&Tool::Search { query: "fn label".into() }), "Найти «fn label»");
        let start = Tool::Other { name: "dispatch · start_task".into(), input: serde_json::json!({"task": "Прогони тесты"}) };
        assert_eq!(label(&start), "Поставить задачу «Прогони тесты»");
        assert!(hidden(&Tool::Other { name: "ToolSearch".into(), input: serde_json::Value::Null }));
        assert!(!hidden(&cmd("ls")));
    }
}
