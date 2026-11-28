// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The scene of the approved mockup (`design/brain/index.html`), with
//! `--mockup`: session 9, «Помощник: раскладка как у Claude Code», whose agent
//! is at work — the user's message, six commands done, an answer, a plan of
//! five steps three done and the fourth in progress, and an edit running
//! for 1 min 12 s — so a headless frame of the window can be laid beside
//! the mockup's.

use super::*;

/// How long the turn has gone when the scene is made: the mockup's
/// «1 мин 12 с».
const GONE_MS: i64 = 72_000;

pub(crate) fn with_mockup(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    w.sessions.insert(
        0,
        SessionInfo {
            plan: Some(Progress { done: 3, total: 5 }),
            ..session(9, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Помощник: раскладка как у Claude Code", State::Working)
        },
    );
    let began = now_ms() - GONE_MS;
    let mut items = vec![Item::user("Начни с шага 1: раскладка как у Claude Code — сессии по проектам слева, переписка, панель справа.")];
    let commands = ["ls design", "git log --oneline -5", "rg -n MAX_TEXT crates", "cargo test -p nova-brain tree", "wc -l design/brain/index.html", "git status --short"];
    for (k, command) in commands.iter().enumerate() {
        let id = format!("c{k}");
        items.push(agent(Event::ToolStarted { id: id.clone(), tool: Tool::Command { command: command.to_string(), cwd: None } }));
        items.push(agent(Event::ToolFinished { id, ok: true, output: String::new() }));
    }
    items.push(agent(Event::Text {
        id: "m1".into(),
        delta: "Раскладка — как у Claude Code: сессии по проектам, переписка шириной до 720 px, справа панели одна под другой. Вид — NovaOS: стекло, сияние агента вокруг окна, фиолетовая обводка поля ввода.\n\nРазмеры и ритм — из токенов Claude Code (`--cds-radius-composer`, строки 32 px), цвета — `design/tokens.json`. Макет — [design/brain/index.html](design/brain/index.html).".into(),
    }));
    let steps = ["Снять снимки Claude Code", "Снять снимок нынешнего Помощника", "Разобрать размеры, цвета и шрифты", "Сделать макет раскладки Помощника", "Показать сравнение и макет"];
    items.push(plan(&steps, 3));
    // Running, with no diff yet: the live line names it.
    items.push(agent(Event::ToolStarted { id: "e1".into(), tool: Tool::Edit { path: format!("{nova}/design/brain/index.html"), diff: None, files: Vec::new() } }));
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: began + k as i64 * 1000, item }).collect();
    w.journals.insert(9, journal);
}
