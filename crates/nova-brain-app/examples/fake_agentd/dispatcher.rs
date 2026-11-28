// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher's part of the canned world: its session, its
//! `start_task` calls and the world with it and its two tasks.

use super::*;

/// The dispatcher's session: «Диспетчер», in the home folder, on haiku.
pub(crate) fn dispatcher_session(id: u64) -> SessionInfo {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    SessionInfo {
        role: Role::Dispatcher,
        ..session(
            id,
            Provider::CLAUDE,
            &home,
            Some("haiku"),
            "Диспетчер",
            State::Idle,
        )
    }
}

/// A tool call of the dispatcher's own: `start_task`.
pub(crate) fn start_task(task: &str) -> Tool {
    Tool::Other {
        name: "dispatch · start_task".into(),
        input: serde_json::json!({ "task": task }),
    }
}

/// The dispatcher there from the start, with two tasks and a conversation.
pub(crate) fn with_dispatcher(w: &mut World) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    w.sessions.insert(0, dispatcher_session(6));
    w.sessions.insert(
        1,
        SessionInfo {
            parent: Some(6),
            project: None,
            plan: Some(Progress { done: 3, total: 5 }),
            ..session(
                7,
                Provider::CLAUDE,
                &nova,
                None,
                "Прогони тесты NovaOS",
                State::Working,
            )
        },
    );
    w.sessions.insert(
        2,
        SessionInfo {
            parent: Some(6),
            project: None,
            ..session(
                8,
                Provider::CLAUDE,
                &home,
                None,
                "Обнови пакеты системы",
                State::Waiting,
            )
        },
    );
    // One the dispatcher archived (`close_task`): «Задачи» shows it under «Архив».
    w.archived.push(SessionInfo {
        parent: Some(6),
        ..session(90, Provider::CLAUDE, &home, None, "Скачивание приложения Vox", State::Idle)
    });
    w.next_id = 9;
    w.push(
        6,
        Item::user("Поставь две задачи: прогони тесты NovaOS и обнови пакеты"),
        false,
    );
    w.push(
        6,
        agent(Event::Started {
            session: "d6".into(),
            model: "haiku".into(),
            cwd: home.clone(),
        }),
        false,
    );
    w.push(6, agent(Event::TurnStarted), false);
    w.push(
        6,
        agent(Event::ToolStarted {
            id: "s1".into(),
            tool: start_task("прогони тесты NovaOS"),
        }),
        false,
    );
    w.push(
        6,
        agent(Event::ToolFinished {
            id: "s1".into(),
            ok: true,
            output: "задача 7".into(),
        }),
        false,
    );
    w.push(
        6,
        agent(Event::ToolStarted {
            id: "s2".into(),
            tool: start_task("обнови пакеты"),
        }),
        false,
    );
    w.push(
        6,
        agent(Event::ToolFinished {
            id: "s2".into(),
            ok: true,
            output: "задача 8".into(),
        }),
        false,
    );
    w.push(
        6,
        agent(Event::Text {
            id: "d1".into(),
            delta: "Запустила две задачи: тесты NovaOS и обновление пакетов. Расскажу, как пойдут."
                .into(),
        }),
        false,
    );
    w.push(
        6,
        agent(Event::TurnFinished {
            ok: true,
            error: None,
        }),
        false,
    );
    let update = "[обновления задач]\nЗадача 7 «Прогони тесты NovaOS»: план 3/5, шаг: cargo test -p nova-comp\nЗадача 8 «Обнови пакеты системы»: ждёт разрешения: $ sudo apt upgrade -y";
    w.push(6, Item::said_by(UPDATES, update), false);
    w.push(6, agent(Event::TurnStarted), false);
    w.push(6, agent(Event::Text { id: "d2".into(), delta: "Тесты идут, три шага из пяти. Обновлению пакетов нужно разрешение на sudo apt upgrade — разрешить?".into() }), false);
    w.push(
        6,
        agent(Event::TurnFinished {
            ok: true,
            error: None,
        }),
        false,
    );
    w.push(7, Item::user("Прогони тесты NovaOS"), false);
    w.push(
        7,
        plan(
            &["Собрать", "nova-core", "nova-comp", "nova-brain", "Отчёт"],
            3,
        ),
        false,
    );
    w.push(8, Item::user("Обнови пакеты системы"), false);
    let tool = Tool::Command {
        command: "sudo apt upgrade -y".into(),
        cwd: None,
    };
    w.push(
        8,
        agent(Event::Approval(Approval {
            id: "a8".into(),
            tool,
            reason: Some("Обновление меняет систему".into()),
        })),
        false,
    );
    w.pending.insert(8, vec!["a8".into()]);
}

/// With `--rounds`: the dispatcher's morning goes on as a real one does: rounds and updates it keeps silent on
/// («`[молчу]`»), a step that failed, then the result said — the work between two replies, folded to one line in the
/// window (`ui/transcript/work.rs`).
pub(crate) fn with_rounds(w: &mut World) {
    let done = || agent(Event::TurnFinished { ok: true, error: None });
    let say = |id: &str, t: &str| agent(Event::Text { id: id.into(), delta: t.into() });
    let tool = |name: &str| Tool::Other { name: name.into(), input: serde_json::json!({ "task": 7 }) };
    let step = |id: &str, name: &str| agent(Event::ToolStarted { id: id.into(), tool: tool(name) });
    let ended = |id: &str, ok: bool| agent(Event::ToolFinished { id: id.into(), ok, output: if ok { "ок" } else { "задача ещё работает" }.into() });
    let items = [
        Item::said_by(UPDATES, "[обновления задач]\nОбход задач\nЗадача 7 «Прогони тесты NovaOS»: план 4/5, шаг: cargo test -p nova-brain"),
        agent(Event::TurnStarted), say("r1", "[молчу]"), done(),
        Item::said_by(UPDATES, "[обновления задач]\nЗадача 8 «Обнови пакеты системы»: готово, 37 пакетов обновлено"),
        agent(Event::TurnStarted), step("c1", "dispatch · close_task"), ended("c1", false), step("c2", "dispatch · check_back"), ended("c2", true),
        say("r2", "[молчу]"), done(),
        Item::said_by(UPDATES, "[обновления задач]\nОбход задач\nЗадача 7 «Прогони тесты NovaOS»: готово, 412 тестов из 412"),
        agent(Event::TurnStarted),
        say("r3", "Готово. Тесты прошли: 412 из 412. Пакеты обновлены — 37 штук, перезагрузка не нужна."), done(),
    ];
    for item in items {
        w.push(6, item, false);
    }
}
