// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--question`, session 41 is a dispatcher's task waiting on a
//! question with options (#1782): its card shows in the dispatcher's chat
//! (`ui::waiting`), its options answer it there. The dispatcher (6) is
//! made if `--dispatcher` did not.

use super::*;

const TASK: u64 = 41;

pub(crate) fn with_question(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    if !w.sessions.iter().any(|s| s.id == 6) {
        w.sessions.insert(0, dispatcher::dispatcher_session(6));
    }
    let now = now_ms();
    let task = SessionInfo { parent: Some(6), updated: now, ..session(TASK, Provider::CLAUDE, &home, None, "Макет экрана задач", State::Waiting) };
    w.sessions.insert(1, task);
    let input = serde_json::json!({"questions": [{"question": "Карточку задачи делаем как в макете или проще, одной строкой?",
        "header": "Макет", "options": [{"label": "Как в макете"}, {"label": "Проще"}]}]});
    let card = Approval { id: "q41".into(), tool: Tool::Other { name: nova_agent::QUESTION_TOOL.into(), input }, reason: None };
    let items = [Item::user("Сверстай карточку задачи"), agent(Event::TurnStarted), agent(Event::Approval(card))];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: now - 60_000 + k as i64 * 1000, item }).collect();
    w.journals.insert(TASK, journal);
    w.pending.insert(TASK, vec!["q41".into()]);
}
