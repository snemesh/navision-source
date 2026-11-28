// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The canned world as it starts: the sessions of the sidebar, their
//! journals and the conversation each tells ([`world`]).

use super::*;

pub(crate) fn world(piece: Duration) -> World {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let projects = format!("{home}/projects");
    let mut w = World {
        sessions: vec![
            session(
                1,
                Provider::CLAUDE,
                &projects,
                Some("claude-opus-4-5"),
                "Поставь Docker и проверь, что он работает",
                State::Waiting,
            ),
            session(
                2,
                Provider::CODEX,
                &format!("{projects}/NovaOS"),
                None,
                "Что изменилось в git за сегодня?",
                State::Idle,
            ),
            session(
                3,
                Provider::CLAUDE,
                &home,
                None,
                "Почисти старые логи",
                State::Waiting,
            ),
            SessionInfo {
                plan: Some(Progress { done: 2, total: 4 }),
                ..session(
                    4,
                    Provider::CLAUDE,
                    &format!("{projects}/NovaOS"),
                    Some("claude-opus-4-5"),
                    "Почини тест копирования в nova-agentd",
                    State::Waiting,
                )
            },
            session(
                5,
                Provider::CLAUDE,
                &projects,
                Some("claude-opus-4-5"),
                "Скажи, пожалуйста, какие у меня проекты?",
                State::Idle,
            ),
        ],
        journals: HashMap::new(),
        pending: HashMap::new(),
        clients: HashMap::new(),
        next_id: 6,
        piece,
        rhythm: Vec::new(),
        live: false,
        watchers: HashSet::new(),
        listing: Default::default(),
        pasts: history::pasts(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)),
        projects: Vec::new(),
        made: 0,
        limits_read: 0,
        archived: Vec::new(),
        finished_archived: HashSet::new(),
    };
    w.push(
        1,
        Item::user("Поставь Docker и проверь, что он работает"),
        false,
    );
    w.push(
        1,
        agent(Event::Started {
            session: "s1".into(),
            model: "claude-opus-4-5".into(),
            cwd: projects.clone(),
        }),
        false,
    );
    w.push(1, agent(Event::TurnStarted), false);
    w.push(
        1,
        agent(Event::ToolStarted {
            id: "t1".into(),
            tool: Tool::Command {
                command: "docker --version".into(),
                cwd: None,
            },
        }),
        false,
    );
    w.push(
        1,
        agent(Event::ToolFinished {
            id: "t1".into(),
            ok: false,
            output: "bash: docker: command not found".into(),
        }),
        false,
    );
    w.push(
        1,
        agent(Event::ToolStarted {
            id: "t2".into(),
            tool: Tool::Read {
                path: "/etc/os-release".into(),
            },
        }),
        false,
    );
    w.push(
        1,
        agent(Event::ToolFinished {
            id: "t2".into(),
            ok: true,
            output: "PRETTY_NAME=\"Ubuntu 26.04 LTS\"\nVERSION_ID=\"26.04\"".into(),
        }),
        false,
    );
    w.push(
        1,
        agent(Event::Text {
            id: "m1".into(),
            delta: ANSWER.into(),
        }),
        false,
    );
    w.push(
        1,
        agent(Event::Limits(Limits {
            used_percent: 37.0,
            resets_at: None,
            window: "seven_day".into(),
        })),
        false,
    );
    let tool = Tool::Command {
        command: "sudo apt install -y docker.io".into(),
        cwd: None,
    };
    w.push(
        1,
        agent(Event::Approval(Approval {
            id: "a1".into(),
            tool,
            reason: Some("Установка пакета меняет систему".into()),
        })),
        false,
    );
    w.pending.insert(1, vec!["a1".into()]);
    w.push(2, Item::user("Что изменилось в git за сегодня?"), false);
    w.push(
        2,
        agent(Event::Text {
            id: "m1".into(),
            delta: "Три коммита в `main`: Files стал отдельным приложением.".into(),
        }),
        false,
    );
    // A file change as Codex gives one (an added file and an update),
    // for the «Изменения» pane.
    let nova = format!("{projects}/NovaOS");
    w.push(
        2,
        agent(Event::ToolStarted {
            id: "c1".into(),
            tool: Tool::Edit {
                path: format!("{nova}/docs/TODAY.md, {nova}/crates/nova-files/src/lib.rs"),
                diff: None,
                files: vec![
                    FileDiff::whole(&format!("{nova}/docs/TODAY.md"), ChangeKind::Add, "# Сегодня в main\n\n- Files — отдельное приложение\n- три коммита\n", DIFF_LIMIT),
                    FileDiff::unified(&format!("{nova}/crates/nova-files/src/lib.rs"), ChangeKind::Update, "@@ -10,4 +10,5 @@\n pub mod app;\n-pub mod pane;\n+pub mod pane;\n+pub mod window;\n pub mod ops;\n \n", DIFF_LIMIT),
                ],
            },
        }),
        false,
    );
    w.push(2, agent(Event::ToolFinished { id: "c1".into(), ok: true, output: String::new() }), false);
    w.push(
        2,
        agent(Event::TurnFinished {
            ok: true,
            error: None,
        }),
        false,
    );
    // A turn that failed: the window offers to send it again.
    w.push(2, Item::user("А что в ветке sn/wifi?"), false);
    w.push(
        2,
        agent(Event::TurnFinished {
            ok: false,
            error: Some("API Error: 429 rate limit exceeded".into()),
        }),
        false,
    );
    // A dangerous approval: the card is red and ⏎ does not allow it.
    w.push(3, Item::user("Почисти старые логи"), false);
    w.push(
        3,
        agent(Event::ToolStarted {
            id: "t1".into(),
            tool: Tool::Command {
                command: "du -sh ~/.cache/*/logs".into(),
                cwd: None,
            },
        }),
        false,
    );
    w.push(
        3,
        agent(Event::ToolFinished {
            id: "t1".into(),
            ok: true,
            output: "2.1G\t/home/user/.cache/app/logs".into(),
        }),
        false,
    );
    w.push(
        3,
        agent(Event::ToolStarted {
            id: "t2".into(),
            tool: Tool::Other {
                name: "ToolSearch".into(),
                input: serde_json::Value::Null,
            },
        }),
        false,
    );
    w.push(
        3,
        agent(Event::Text {
            id: "m1".into(),
            delta: "Старые логи занимают 2,1 ГБ. Удалю папку целиком.".into(),
        }),
        false,
    );
    let tool = Tool::Command {
        command: "rm -rf ~/.cache/app/logs".into(),
        cwd: None,
    };
    w.push(
        3,
        agent(Event::Approval(Approval {
            id: "a3".into(),
            tool,
            reason: None,
        })),
        false,
    );
    w.pending.insert(3, vec!["a3".into()]);
    let nova = format!("{projects}/NovaOS");
    let steps = [
        "Найти падающий тест",
        "Понять причину",
        "Исправить копирование",
        "Прогнать тесты nova-agentd",
    ];
    w.push(
        4,
        Item::User { relayed: false, aloud: None, delivery: None,
            text: "Почини тест копирования в nova-agentd, вот что падает".into(),
            attachments: vec![picture()],
            source: None,
            aside: None,
            reaction: None,
        },
        false,
    );
    w.push(
        4,
        agent(Event::Started {
            session: "s4".into(),
            model: "claude-opus-4-5".into(),
            cwd: nova.clone(),
        }),
        false,
    );
    w.push(4, agent(Event::TurnStarted), false);
    w.push(4, plan(&steps, 0), false);
    w.push(
        4,
        agent(Event::ToolStarted {
            id: "t1".into(),
            tool: Tool::Command {
                command: "cargo test -p nova-agentd files".into(),
                cwd: None,
            },
        }),
        false,
    );
    w.push(
        4,
        agent(Event::ToolFinished {
            id: "t1".into(),
            ok: false,
            output: "test files::tests::copies_keep_the_name ... FAILED".into(),
        }),
        false,
    );
    w.push(4, plan(&steps, 2), false);
    let file = format!("{nova}/crates/nova-agentd/src/files.rs");
    w.push(
        4,
        agent(Event::ToolStarted {
            id: "t2".into(),
            tool: edit(&file, OLD_RS, NEW_RS),
        }),
        false,
    );
    w.push(
        4,
        agent(Event::ToolFinished {
            id: "t2".into(),
            ok: true,
            output: String::new(),
        }),
        false,
    );
    let fix = "fn free_name(dir: &Path, name: &OsStr) -> PathBuf {\n    let path = dir.join(name);\n    path\n}";
    let fixed = "fn free_name(dir: &Path, name: &OsStr) -> PathBuf {\n    let path = dir.join(name);\n    if !path.exists() {\n        return path;\n    }\n    next_free(dir, name)\n}";
    w.push(4, agent(Event::Text { id: "m1".into(), delta: "Тест падал: второе копирование того же файла **перезаписывало** первое. Добавил выбор свободного имени (`a-2.txt`) и проверку в тесте.".into() }), false);
    let tool = edit(&file, fix, fixed);
    w.push(
        4,
        agent(Event::Approval(Approval {
            id: "a4".into(),
            tool,
            reason: None,
        })),
        false,
    );
    w.pending.insert(4, vec!["a4".into()]);
    w.push(5, Item::user("Какие у меня проекты?"), false);
    w.push(
        5,
        agent(Event::Started {
            session: "s5".into(),
            model: "claude-opus-4-5".into(),
            cwd: projects.clone(),
        }),
        false,
    );
    w.push(5, agent(Event::TurnStarted), false);
    w.push(
        5,
        agent(Event::ToolStarted {
            id: "t1".into(),
            tool: Tool::Command {
                command: LS.into(),
                cwd: None,
            },
        }),
        false,
    );
    w.push(
        5,
        agent(Event::ToolFinished {
            id: "t1".into(),
            ok: true,
            output: LISTED.into(),
        }),
        false,
    );
    w.push(
        5,
        agent(Event::Text {
            id: "m1".into(),
            delta: RICH.into(),
        }),
        false,
    );
    w.push(
        5,
        agent(Event::TurnFinished {
            ok: true,
            error: None,
        }),
        false,
    );
    w
}
