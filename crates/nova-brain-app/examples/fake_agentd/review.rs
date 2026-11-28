// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--review DIR`, session 15 is the scene of reviewing a session's
//! work (`scripts/brain-review-look`): it changed files in `DIR/work` (a
//! git repository the script made), its context is 62% full, and it
//! answers the line comments «Изменения» sends, `/compact`, a review asked
//! by «Ревью», the review of the pull request and a failed check as an
//! agent would.

use super::*;
use nova_agent::McpState;

/// The session of the scene.
pub(crate) const REVIEW: u64 = 15;
/// How full its context is: Claude's standard window.
const USED: u64 = 124_300;
const WINDOW: u64 = 200_000;

pub(crate) fn with_review(w: &mut World, dir: &str) {
    let cwd = format!("{dir}/work");
    w.sessions.insert(0, session(REVIEW, Provider::CLAUDE, &cwd, Some("claude-opus-4-5"), "Лимит подписки: окна 5 ч и неделя", State::Idle));
    let mut items = vec![Item::user("Покажи в шапке лимит подписки по окнам: 5 часов и неделя, бери самое загруженное."), agent(Event::TurnStarted)];
    // How its MCP servers went at its start («Настроить» shows it, `scripts/brain-p3-look`).
    let mcp = [("nova", McpState::Connected), ("github", McpState::Connected), ("linear", McpState::NeedsAuth), ("postgres", McpState::Failed)];
    let servers = mcp.into_iter().map(|(name, state)| nova_agent::McpServer { name: name.into(), state }).collect();
    items.push(agent(Event::Mcp { servers }));
    items.push(agent(Event::Thinking {
        id: "th1".into(),
        delta: "Шапка берёт лимит из `limits::current`, а он отдаёт первое окно, которое ещё не истекло. \
                Нужно самое загруженное: пройти по всем окнам аккаунта и взять максимум `used_percent`. \
                Подпись окна — в `window_label`; недельного окна там нет, добавлю «7 дн.». Сначала найду, где ещё читается rate_limit."
            .into(),
    }));
    for (k, command) in ["rg -n rate_limit crates", "cargo test -p nova-brain limits"].iter().enumerate() {
        let id = format!("r{k}");
        items.push(agent(Event::ToolStarted { id: id.clone(), tool: Tool::Command { command: command.to_string(), cwd: None } }));
        items.push(agent(Event::ToolFinished { id, ok: true, output: String::new() }));
    }
    items.push(agent(Event::Text {
        id: "v1".into(),
        delta: "Готово: `limits_of` берёт самое загруженное окно из `unifiedWindows`, шапка подписывает его «5 ч» или «7 дн.». Тесты `limits` проходят.".into(),
    }));
    items.push(agent(Event::Context(nova_agent::Context { used: USED, window: WINDOW, ..Default::default() })));
    items.push(agent(Event::TurnFinished { ok: true, error: None }));
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: busy(REVIEW) + k as i64 * 1000, item }).collect();
    w.journals.insert(REVIEW, journal);
}

/// The findings «Ревью» gets: three on lines of the diff, one on a line it folds.
const FINDINGS: &str = "Посмотрел `git diff main...HEAD` и тесты `limits`: одна ошибка, один риск, две мелочи.\n\n\
```nova-review\n\
crates/nova-brain/src/limits.rs:11 | bug | Пустой список окон даёт None, а шапка ниже покажет «0%» вместо прочерка\n\
crates/nova-brain/src/limits.rs:16 | risk | `window = 5` — константа: при недельном окне подпись всё равно скажет «5»\n\
crates/nova-brain/src/limits.rs:24 | nit | «7 дн.» не переводится: подписи окон лучше брать из words\n\
crates/nova-brain/src/limits.rs:1 | nit | Комментарий модуля не говорит, что берётся самое загруженное окно\n\
```";

/// Answer the comments, `/compact`, «Ревью» and the PR's checks and review; false for any other message.
pub(crate) fn review_reply(world: &Arc<Mutex<World>>, id: u64, text: &str) -> bool {
    if id != REVIEW {
        return false;
    }
    let (answer, used) = if text.trim() == "/compact" {
        (String::new(), 0)
    } else if text.contains("nova-review") {
        (FINDINGS.to_string(), USED + 9_800)
    } else if text.contains("CI") && text.contains("clippy") {
        ("Clippy ругается на `needless_return` в `limits.rs:27`: убрал `return`, закоммитил. Отправить — кнопкой «Отправить».".to_string(), USED + 4_200)
    } else if text.contains("**") {
        ("Ответил на ревью: переименовал `window_label` в `window_word`, константу убрал; закоммитил.".to_string(), USED + 3_900)
    } else {
        let n = text.matches("\n\n`").count();
        (format!("Принял {n} комментария, правлю: окно — из ответа CLI, а не константой; пустой ответ — не «0%»."), USED + 6_100)
    };
    let world = world.clone();
    std::thread::spawn(move || {
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        stream(&world, id, &answer, &format!("review{}", now_ms()));
        let mut w = world.lock().unwrap();
        // `/compact` tells no fill, as Claude Code's: the next turn does.
        let told = if used == 0 { Event::Compacted } else { Event::Context(nova_agent::Context { used, window: WINDOW, ..Default::default() }) };
        w.push(id, agent(told), false);
        w.push(id, agent(Event::TurnFinished { ok: true, error: None }), false);
        w.set_state(id, State::Idle);
    });
    true
}
