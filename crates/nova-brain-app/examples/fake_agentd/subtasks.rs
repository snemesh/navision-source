// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--subtasks`, the scene of a chat's own subtasks
//! (`docs/system-brain/subtasks.md`): session 30 is the user's chat with
//! Claude, «Добавь экспорт истории в CSV», whose turn is over while its
//! subtasks go on — 31, the review by Codex in «План», waits for a
//! permission; 32, the bug hunt on Local agent, works on its plan; 33,
//! the check of the format, is done and its news woke 30 once already.

use super::*;

/// The subtasks' own tool, as the chat's transcript shows it.
fn start_subtask(task: &str) -> Tool {
    Tool::Other { name: "subtasks · start_task".into(), input: serde_json::json!({ "task": task }) }
}

pub(crate) fn with_subtasks(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    // In the project's folder, as the window groups it.
    let tree = nova.clone();
    let min = 60_000;
    let at = |ago: i64| now_ms() - ago * min;
    let chat = SessionInfo { autonomy: Autonomy::AcceptEdits, created: at(40), updated: at(12), ..session(30, Provider::CLAUDE, &tree, Some("claude-opus-4-5"), "Добавь экспорт истории в CSV", State::Idle) };
    let review = SessionInfo {
        parent: Some(30),
        autonomy: Autonomy::Plan,
        created: at(14),
        updated: at(2),
        ..session(31, Provider::CODEX, &tree, Some("gpt-6"), "Ревью экспорта в CSV", State::Waiting)
    };
    let bugs = SessionInfo {
        parent: Some(30),
        autonomy: Autonomy::AcceptEdits,
        profile: Some("Local agent".into()),
        plan: Some(Progress { done: 2, total: 4 }),
        created: at(14),
        updated: at(1),
        ..session(32, Provider::CLAUDE, &tree, None, "Найди баги в экспорте CSV", State::Working)
    };
    let format = SessionInfo { parent: Some(30), autonomy: Autonomy::Plan, created: at(30), updated: at(20), ..session(33, Provider::CODEX, &tree, Some("gpt-6"), "Проверь формат CSV для Excel", State::Idle) };
    for s in [chat, review, bugs, format] {
        w.sessions.push(s);
    }
    let said = |text: &str| agent(Event::Text { id: "t".into(), delta: text.into() });
    let tool = |id: &str, t: Tool| agent(Event::ToolStarted { id: id.into(), tool: t });
    let done = |id: &str, out: &str| agent(Event::ToolFinished { id: id.into(), ok: true, output: out.into() });
    let over = || agent(Event::TurnFinished { ok: true, error: None });
    let journal = |items: Vec<(i64, Item)>| items.into_iter().enumerate().map(|(k, (ago, item))| Entry { seq: k as u64 + 1, at: at(ago), item }).collect::<Vec<_>>();
    let check = "Проверь, что CSV из crates/nova-brain/src/export.rs открывается в Excel: разделитель, кавычки, BOM для кириллицы. Код не меняй, ответь списком.";
    let review_task = "Сделай независимое ревью изменений в этом worktree (экспорт истории в CSV, crates/nova-brain/src/export.rs): ошибки, крайние случаи, тесты. Код не меняй.";
    let bugs_task = "Найди баги в экспорте истории в CSV: пустая история, переводы строк и кавычки в сообщениях, очень длинные ответы. Каждую находку: файл, строка, как воспроизвести.";
    let update = "[обновления задач]\nЗадача 33 «Проверь формат CSV для Excel»: закончила, ответ: «Excel откроет файл правильно, если добавить BOM и разделитель «;» для русской локали.»";
    w.journals.insert(
        30,
        journal(vec![
            (40, Item::user("Добавь в Помощник экспорт истории чата в CSV. Пусть Codex потом посмотрит код, а Local agent поищет баги.")),
            (39, agent(Event::TurnStarted)),
            (38, said("Сначала проверю формат, который ждёт Excel, — отдам это Codex, а сам начну писать экспорт.")),
            (37, tool("s1", start_subtask(check))),
            (37, done("s1", "подзадача 33 «Проверь формат CSV для Excel»")),
            (25, said("Экспорт готов: `crates/nova-brain/src/export.rs`, тесты проходят. Жду, что скажет Codex о формате.")),
            (25, over()),
            (20, Item::said_by(UPDATES, update)),
            (20, agent(Event::TurnStarted)),
            (16, said("Добавил BOM и разделитель «;». Теперь независимое ревью — Codex в режиме «План», и поиск багов — Local agent.")),
            (14, tool("s2", start_subtask(review_task))),
            (14, done("s2", "подзадача 31 «Ревью экспорта в CSV»")),
            (14, tool("s3", start_subtask(bugs_task))),
            (14, done("s3", "подзадача 32 «Найди баги в экспорте CSV»")),
            (12, said("Запустил ревью и поиск багов. Продолжу, когда они ответят: служба разбудит меня их новостями.")),
            (12, over()),
        ]),
    );
    w.journals.insert(33, journal(vec![(30, Item::user(check)), (21, said("Excel откроет файл правильно, если добавить BOM и разделитель «;» для русской локали.")), (20, over())]));
    let approval = Approval { id: "a31".into(), tool: Tool::Command { command: "cargo test -p nova-brain export".into(), cwd: None }, reason: Some("Прогнать тесты экспорта".into()) };
    w.journals.insert(31, journal(vec![(14, Item::user(review_task)), (13, agent(Event::TurnStarted)), (2, agent(Event::Approval(approval)))]));
    w.pending.insert(31, vec!["a31".into()]);
    w.journals.insert(
        32,
        journal(vec![(14, Item::user(bugs_task)), (13, agent(Event::TurnStarted)), (1, plan(&["Пустая история", "Кавычки и переводы строк", "Длинные ответы", "Отчёт"], 2))]),
    );
}
