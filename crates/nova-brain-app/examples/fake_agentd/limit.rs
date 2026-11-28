// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--limit`, session 16 is a chat the subscription's limit stopped
//! twice: the first time the service went on by itself once it reset (its
//! mark), the second it will at the next reset — the scene of «Продолжу в
//! … · Отменить». «Отменить» (`Request::CancelResume`) drops it.

use super::*;
use nova_agent::wire::RESUMED;

pub(crate) fn with_limit(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    let (now, hour, min) = (now_ms(), 3_600_000, 60_000);
    // The next reset on a whole minute, two hours and a quarter on.
    let at = (now + 2 * hour + 15 * min) / min * min + min;
    w.sessions.insert(0, SessionInfo { resume_at: Some(at), updated: now, ..session(16, Provider::CLAUDE, &nova, None, "Почини падающие тесты nova-files", State::Idle) });
    let stopped = |id: &str| agent(Event::TurnFinished { ok: false, error: Some(format!("You've hit your limit · resets {id}")) });
    let items = [
        (now - 5 * hour, Item::user("Почини падающие тесты nova-files и прогони их.")),
        (now - 5 * hour + min, agent(Event::Text { id: "l1".into(), delta: "Смотрю `cargo test -p nova-files`: падают три теста архивов.".into() })),
        (now - 5 * hour + 2 * min, agent(Event::Limited { resets_at: Some((now - 2 * hour) / 1000) })),
        (now - 5 * hour + 2 * min, stopped("10am")),
        (now - 2 * hour + min, Item::said_by(RESUMED, "Лимит подписки сбросился. Продолжай с того места, где остановился.")),
        (now - 2 * hour + 3 * min, agent(Event::Text { id: "l2".into(), delta: "Починил два из трёх: `ops/archive` терял права файлов. Остался `zip_with_links`.".into() })),
        (now - 10 * min, agent(Event::Limited { resets_at: Some(at / 1000 - 60) })),
        (now - 10 * min, stopped("3pm")),
    ];
    let journal = items.into_iter().enumerate().map(|(k, (at, item))| Entry { seq: k as u64 + 1, at, item }).collect();
    w.journals.insert(16, journal);
}

/// «Отменить»: the chat waits for the user.
pub(crate) fn cancel(w: &mut World, id: u64) -> Message {
    match w.info(id) {
        Some(s) => {
            s.resume_at = None;
            Message::Ok
        }
        None => Message::Error { message: format!("no session {id}") },
    }
}
