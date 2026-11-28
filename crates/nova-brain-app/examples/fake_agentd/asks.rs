// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--asks`, session 40 is a dispatcher's task that ended its turn
//! asking the user in words (#1280) — the scene of «ждёт вашего ответа»:
//! the sidebar's yellow mark, the count «ждут» at the top, its group and
//! line on «Задачи». The dispatcher (6) is made if `--dispatcher` did not.

use super::*;

const TASK: u64 = 40;
const ASKED: &str = "По #1209 жду вашего решения: чинить ли тест nova-remote-link здесь.";

pub(crate) fn with_asks(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    if !w.sessions.iter().any(|s| s.id == 6) {
        w.sessions.insert(0, dispatcher::dispatcher_session(6));
    }
    let now = now_ms();
    let title = "Починка открытых багов CI";
    let task = SessionInfo { parent: Some(6), updated: now, asks: Some(ASKED.into()), ..session(TASK, Provider::CLAUDE, &nova, None, title, State::Asleep) };
    w.sessions.insert(1, task);
    let answer = format!("Починил #1201 и #1205, PR 1266 в поезде.\n\n| Баг | Итог |\n|---|---|\n| #1201 | починен |\n| #1205 | починен |\n\n{ASKED}");
    let items = [
        Item::user("Почини открытые баги CI с меткой bug"),
        agent(Event::TurnStarted),
        agent(Event::Text { id: "a1".into(), delta: answer }),
        agent(Event::TurnFinished { ok: true, error: None }),
    ];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: now - 60_000 + k as i64 * 1000, item }).collect();
    w.journals.insert(TASK, journal);
}
