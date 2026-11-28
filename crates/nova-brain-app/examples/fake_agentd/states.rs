// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--states`, the marks of the sidebar as Claude Code's: session 18
//! works, 19 waits for an approval, and 20 and 21 work until 60 s after
//! start, then stop — 20 with its answer, 21 with an API error — so a
//! window that shows another chat marks them «готово» and «не получилось»
//! (`scripts/brain-states-look`).

use super::*;

/// The chats that stop, and when, after the service starts: long enough
/// for a software-rendered window to open and be shot busy first.
const WELL: u64 = 20;
const WRONG: u64 = 21;
pub(crate) const STOP_AFTER: Duration = Duration::from_secs(60);

pub(crate) fn with_states(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    let chats = [
        (18, "Собери release и прогони check-hitch", State::Working),
        (19, "Удали старые снимки из out-live", State::Waiting),
        (WELL, "Найди, кто держит порт 8080", State::Working),
        (WRONG, "Обнови зависимости в Cargo.lock", State::Working),
    ];
    for (k, (id, title, state)) in chats.into_iter().enumerate() {
        w.sessions.insert(k, session(id, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), title, state));
        let items = vec![Item::user(title), agent(Event::TurnStarted)];
        let journal = items.into_iter().enumerate().map(|(j, item)| Entry { seq: j as u64 + 1, at: now_ms() - 60_000 + j as i64 * 1000, item }).collect();
        w.journals.insert(id, journal);
    }
}

/// After [`STOP_AFTER`]: 20 answers and stops, 21 stops on an error.
pub(crate) fn stop_later(world: Arc<Mutex<World>>) {
    std::thread::spawn(move || {
        std::thread::sleep(STOP_AFTER);
        let mut w = world.lock().unwrap();
        w.push(WELL, agent(Event::Text { id: "s1".into(), delta: "Порт 8080 держит `python3 -m http.server` (pid 41213), запущенный из ~/projects/site.".into() }), false);
        w.push(WELL, agent(Event::TurnFinished { ok: true, error: None }), false);
        w.set_state(WELL, State::Idle);
        let error = "API Error: 529 Overloaded".to_string();
        w.push(WRONG, agent(Event::TurnFinished { ok: false, error: Some(error) }), false);
        w.set_state(WRONG, State::Idle);
    });
}
