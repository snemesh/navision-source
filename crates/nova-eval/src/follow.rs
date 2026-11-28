// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dispatcher is told between a case's turns beyond the case's own
//! updates (`--follow`): nothing (as the service does today), an
//! observer's concern said again while no step was made on its task
//! (`repeat`), or the scribe's journal (`scribe`, [`nova_agent::scribe`]).
//! They are compared on the same cases: does a record kept from the side
//! make the dispatcher take the step it left, and does it make it take
//! steps it need not.

use crate::agent::Heard;
use nova_agent::scribe::{self, Journal};
use regex::Regex;

/// The scribe's question in, its answer out.
pub type Ask = dyn Fn(&str) -> Result<String, String> + Sync;

pub enum Follow {
    None,
    Repeat,
    /// `by_task`: its lines in the form of a task's line («Задача 33: писарь — …»), not the scribe's own.
    Scribe { ask: Box<Ask>, lang: String, by_task: bool },
}

impl Follow {
    pub fn read(word: &str, ask: impl FnOnce() -> Result<Box<Ask>, String>, lang: &str) -> Result<Follow, String> {
        match word {
            "none" => Ok(Follow::None),
            "repeat" => Ok(Follow::Repeat),
            "scribe" => Ok(Follow::Scribe { ask: ask()?, lang: lang.to_string(), by_task: false }),
            "scribe:task" => Ok(Follow::Scribe { ask: ask()?, lang: lang.to_string(), by_task: true }),
            other => Err(format!("--follow {other}: none, repeat, scribe or scribe:task")),
        }
    }
}

/// What is kept between the turns of one sample.
#[derive(Default)]
pub struct Kept {
    /// Observers' concerns with no step yet: the task, its head, the concern.
    concerns: Vec<(u64, String, String)>,
    journal: Journal,
}

/// The tools whose call on a task is a step on it.
const STEPS: [&str; 5] = ["tell_task", "stop_task", "reopen_task", "note_goal", "start_task"];

/// A step on task `id` among `heard`'s calls: one of [`STEPS`] naming it,
/// or a new task whose words name it (its work started again).
pub fn stepped_on(heard: &Heard, id: u64) -> bool {
    let named = Regex::new(&format!(r"(^|\D){id}(\D|$)")).expect("a number");
    heard.calls.iter().any(|c| {
        STEPS.contains(&c.tool.as_str())
            && (c.input.get("id").and_then(|v| v.as_u64()) == Some(id) || (c.tool == "start_task" && named.is_match(&c.input.to_string())))
    })
}

/// After a turn in which the dispatcher was told `said` and did `heard`:
/// the lines it is told with the next turn's updates, and the scribe's
/// journal as kept (for the results), if any.
pub fn after(follow: &Follow, kept: &mut Kept, said: &str, heard: &Heard) -> (Option<String>, Option<String>) {
    match follow {
        Follow::None => (None, None),
        Follow::Repeat => {
            let line = Regex::new(r"^(Задача (\d+) «[^»]*»): наблюдатель «[^»]*» — (.+)$").expect("a pattern");
            for c in said.lines().filter_map(|l| line.captures(l)) {
                kept.concerns.push((c[2].parse().unwrap_or(0), c[1].to_string(), c[3].to_string()));
            }
            kept.concerns.retain(|(id, _, _)| !stepped_on(heard, *id));
            let again: Vec<String> = kept
                .concerns
                .iter()
                .map(|(_, head, concern)| format!("{head}: замечание наблюдателя «Исполнители» всё ещё без решения — {concern}"))
                .collect();
            ((!again.is_empty()).then(|| again.join("\n")), None)
        }
        Follow::Scribe { ask, lang, by_task } => {
            // Each output cut as the service gives it to the scribe: its start and end (#2040, #2516).
            let many = heard.calls.len();
            let calls: Vec<scribe::Call> = heard
                .calls
                .iter()
                .map(|c| scribe::Call { tool: c.tool.clone(), input: c.input.to_string(), ok: c.ok, output: scribe::call_output(&c.output, many) })
                .collect();
            let facts = scribe::facts(said, &heard.text, &calls);
            match ask(&scribe::question(&kept.journal, &facts, lang)).and_then(|a| scribe::parse(&a)) {
                Ok(journal) => {
                    kept.journal = journal;
                    let raw = serde_json::to_string(&kept.journal).ok();
                    (if *by_task { by_tasks(&kept.journal) } else { shown(&kept.journal) }, raw)
                }
                Err(e) => (None, Some(format!("scribe failed: {e}"))),
            }
        }
    }
}

/// The journal as the dispatcher reads it: only what is open and what was
/// said but not done, one line each; nothing when it is quiet.
pub fn shown(journal: &Journal) -> Option<String> {
    if journal.quiet() {
        return None;
    }
    let task = |id: u64| if id == 0 { String::new() } else { format!(", задача {id}") };
    let mut lines: Vec<String> = journal.open.iter().map(|i| format!("Писарь — открыто{}: {}", task(i.task), i.line)).collect();
    lines.extend(journal.promised.iter().map(|i| format!("Писарь — сказано, а вызова нет{}: {}", task(i.task), i.line)));
    Some(lines.join("\n"))
}

/// The journal in the form of the tasks' own lines: what is open and what
/// was said but not done, each under its task as an update about it is.
pub fn by_tasks(journal: &Journal) -> Option<String> {
    if journal.quiet() {
        return None;
    }
    let head = |id: u64| if id == 0 { "Работа".to_string() } else { format!("Задача {id}") };
    let mut lines: Vec<String> = journal.open.iter().map(|i| format!("{}: писарь — открыто, решения пока нет — {}", head(i.task), i.line)).collect();
    lines.extend(journal.promised.iter().map(|i| format!("{}: писарь — сказано, а вызова не было — {}", head(i.task), i.line)));
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::Called;

    fn heard(calls: &[(&str, serde_json::Value)]) -> Heard {
        let calls = calls.iter().map(|(t, i)| Called { tool: t.to_string(), input: i.clone(), ok: Some(true), output: String::new() }).collect();
        Heard { text: "Задача 27 не сделала работу.".into(), calls, error: None }
    }

    const SAID: &str = "[обновления задач]\nЗадача 27 «Свести»: закончила\nЗадача 27 «Свести»: наблюдатель «Исполнители» — ничего не сделала.";

    #[test]
    fn a_concern_is_said_again_until_a_step_on_its_task() {
        let mut kept = Kept::default();
        let (again, _) = after(&Follow::Repeat, &mut kept, SAID, &heard(&[("task_status", serde_json::json!({"id": 27}))]));
        assert_eq!(again.as_deref(), Some("Задача 27 «Свести»: замечание наблюдателя «Исполнители» всё ещё без решения — ничего не сделала."));
        let restarted = heard(&[("start_task", serde_json::json!({"task": "Продолжи работу задачи 27"}))]);
        assert_eq!(after(&Follow::Repeat, &mut kept, "[обновления задач]", &restarted).0, None);
        assert!(!stepped_on(&heard(&[("start_task", serde_json::json!({"task": "задача 270"}))]), 27));
        assert_eq!(after(&Follow::None, &mut Kept::default(), SAID, &heard(&[])), (None, None));
    }

    #[test]
    fn the_scribe_is_asked_with_the_journal_and_its_open_lines_are_told() {
        let ask: Box<Ask> = Box::new(|q: &str| {
            assert!(q.contains("наблюдатель «Исполнители» — ничего не сделала") && q.contains("(no tool call at all)"));
            Ok("{\"open\": [{\"task\": 27, \"line\": \"ничего не сделала, решения нет\"}], \"promised\": [], \"done\": []}".into())
        });
        let follow = Follow::Scribe { ask, lang: "Russian".into(), by_task: false };
        let mut kept = Kept::default();
        let (told, raw) = after(&follow, &mut kept, SAID, &heard(&[]));
        assert_eq!(told.as_deref(), Some("Писарь — открыто, задача 27: ничего не сделала, решения нет"));
        assert!(raw.unwrap().contains("\"task\":27"));
        assert_eq!(shown(&Journal::default()), None);
        assert_eq!(by_tasks(&kept.journal).as_deref(), Some("Задача 27: писарь — открыто, решения пока нет — ничего не сделала, решения нет"));
    }

    /// `--follow scribe` asks the scribe as the service does: each call's output cut by
    /// `scribe::call_output` (its start and end, #2040), not the raw output (#2516).
    #[test]
    fn the_scribe_sees_outputs_cut_as_the_service_cuts_them() {
        let output = format!("{}КОНЕЦ", "строка вывода\n".repeat(150));
        let full = output.clone();
        let ask: Box<Ask> = Box::new(move |q: &str| {
            let shown = nova_agent::excerpt::after_call(&scribe::call_output(&full, 1));
            assert!(q.contains(&shown) && q.matches("строка вывода").count() < 150, "the output as the service shows it");
            Ok("{\"open\": [], \"promised\": [], \"done\": []}".into())
        });
        let calls = vec![Called { tool: "task_status".into(), input: serde_json::json!({"id": 5}), ok: Some(true), output }];
        let heard = Heard { text: "Готово.".into(), calls, error: None };
        let follow = Follow::Scribe { ask, lang: "Russian".into(), by_task: false };
        let (_, raw) = after(&follow, &mut Kept::default(), "[обновления задач]", &heard);
        assert!(raw.is_some_and(|r| !r.starts_with("scribe failed")));
    }
}
