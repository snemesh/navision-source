// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Архивировать завершённые», a review subtask and «Проверить и закрыть»
//! in the canned world: two finished tasks in every project and one held
//! back by commits not pushed, a subtask
//! that reads (the sizes are made up), and a close check that finds no
//! live check and hands the chat to a subtask.

use super::*;
use nova_agent::finished::{Checked, Done, Verdict};

pub(crate) fn handle(w: &mut World, req: Request) -> Message {
    match req {
        Request::Finished { project } => Message::Finished {
            sessions: [Done { root: None, id: 9001, title: "Тесты рабочего дерева".into(), bytes: 4_200_000_000 }, Done { root: None, id: 9002, title: "Ревизия архива".into(), bytes: 1_800_000_000 }]
                .into_iter().filter(|s| !w.finished_archived.contains(&(project.clone(), s.id))).collect(),
            kept: vec![Checked { id: 9003, title: "Миграция с chrono".into(), bytes: 0, verdict: Verdict::Unpushed { branch: "nova/s9003".into(), commits: 2 } }],
        },
        Request::ArchiveFinished { project, id: id @ (9001 | 9002), subtasks } if subtasks.is_empty() => {
            if w.finished_archived.insert((project, id)) { Message::Ok } else { Message::Error { message: "already archived".into() } }
        }
        Request::ArchiveFinished { .. } => Message::Error { message: "unknown task".into() },
        Request::Subtask { parent, task, plan, .. } => {
            let Some(cwd) = w.info(parent).map(|s| s.cwd.clone()) else { return Message::Error { message: format!("no session {parent}") } };
            let id = w.next_id;
            w.next_id += 1;
            let mut s = session(id, Provider::CLAUDE, &cwd, None, "Ревизия", State::Asleep);
            s.parent = Some(parent);
            s.autonomy = if plan { Autonomy::Plan } else { Autonomy::Ask };
            s.title = task.chars().take(40).collect();
            w.sessions.insert(0, s);
            Message::Created { id }
        }
        Request::CloseCheck { id } => {
            let task = "Доведи недостающее".to_string();
            let created = handle(w, Request::Subtask { parent: id, task, provider: None, profile: None, model: None, cwd: None, plan: false, key: None, closes: false });
            let Message::Created { id: sub } = created else { return created };
            let missing = vec!["Нет живой проверки последней версии работы".into()];
            let facts = vec!["PR #7 влит".into()];
            Message::CloseChecked { check: nova_agent::finished::Closing { id, subtask: Some(sub), missing, facts, archived: false } }
        }
        _ => Message::Ok,
    }
}
