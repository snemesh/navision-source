// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--switch`, the scene of another agent taking a chat over
//! (`docs/system-brain/switch-agent.md`, `scripts/brain-switch-look`):
//! session 23 is a Claude chat whose turn ended on the subscription's
//! limit, where «Кто делает» offers Codex; session 22 is a chat Codex took
//! over from Claude: Claude's turns, the mark of the handoff, the user's
//! message and Codex's answer.

use super::*;
use nova_agent::handoff::Handed;

pub(crate) fn with_switch(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    let now = now_ms();
    let min = 60_000;
    let edit = |path: &str| Tool::Edit { path: path.into(), diff: None, files: Vec::new() };
    let cargo = |command: &str| Tool::Command { command: command.into(), cwd: None };

    // 23: Claude ran out of its limit mid-work.
    w.sessions.insert(0, session(23, Provider::CLAUDE, &nova, Some("opus"), "Почини падающий тест nova-files", State::Idle));
    let limit = "Claude AI usage limit reached · сброс в 18:00".to_string();
    let items = vec![
        (now - 30 * min, Item::user("Почини падающий тест nova-files: copy_keeps_times.")),
        (now - 29 * min, agent(Event::ToolStarted { id: "t1".into(), tool: cargo("cargo test -p nova-files copy_keeps_times") })),
        (now - 28 * min, agent(Event::ToolFinished { id: "t1".into(), ok: false, output: "test ops::copy::tests::copy_keeps_times ... FAILED".into() })),
        (now - 27 * min, agent(Event::Text { id: "a1".into(), delta: "Тест падает: при копировании через `copy_file_range` время изменения не переносится. Переношу его после копирования.".into() })),
        (now - 26 * min, agent(Event::TurnFinished { ok: false, error: Some(limit) })),
    ];
    w.journals.insert(23, numbered(items));

    // 22: the same work, Codex took it over.
    w.sessions.insert(0, session(22, Provider::CODEX, &nova, Some("gpt-5.5"), "Обнови иконки в Dock", State::Idle));
    let handed = Handed { from: Provider::CLAUDE, to: Provider::CODEX, profile: None, kept: 7, total: 9, file: Some(format!("{home}/.local/state/nova/agents/22/files/handoff-1.md")), lost: false, compacted: None };
    let items = vec![
        (now - 50 * min, Item::user("Обнови иконки в Dock: новые лежат в design/icons/dock.")),
        (now - 49 * min, agent(Event::ToolStarted { id: "c1".into(), tool: edit("crates/nova-apps/src/icons.rs") })),
        (now - 48 * min, agent(Event::ToolFinished { id: "c1".into(), ok: true, output: String::new() })),
        (now - 47 * min, agent(Event::Text { id: "a1".into(), delta: "Заменил 14 иконок, осталось проверить тёмную тему и собрать.".into() })),
        (now - 46 * min, agent(Event::TurnFinished { ok: false, error: Some("Claude AI usage limit reached · сброс в 18:00".into()) })),
        (now - 10 * min, Item::Handoff { handed }),
        (now - 10 * min, Item::user("Доделай: проверь тёмную тему и собери.")),
        (now - 9 * min, agent(Event::ToolStarted { id: "c2".into(), tool: cargo("cargo build --release -p nova-comp") })),
        (now - 6 * min, agent(Event::ToolFinished { id: "c2".into(), ok: true, output: "Finished `release` profile".into() })),
        (now - 5 * min, agent(Event::Text { id: "a2".into(), delta: "Собрал. В тёмной теме две иконки были без светлой обводки — поправил `terminal.svg` и `files.svg`.".into() })),
        (now - 5 * min, agent(Event::TurnFinished { ok: true, error: None })),
    ];
    w.journals.insert(22, numbered(items));
}

fn numbered(items: Vec<(i64, Item)>) -> Vec<Entry> {
    items.into_iter().enumerate().map(|(k, (at, item))| Entry { seq: k as u64 + 1, at, item }).collect()
}
