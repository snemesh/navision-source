// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--remote`, sessions 16 and 17 run on other computers over SSH
//! (`nova_brain::remote`): 16 on «build-node» in its NovaOS, its chat a
//! test run there, 17 on «mac-mini» — the scene of the folder menu's
//! «Компьютер» and of a host's chat (`scripts/brain-ssh-look`).

use super::*;

/// The chat on «build-node».
pub(crate) const ON_HOST: u64 = 16;

pub(crate) fn with_remote(w: &mut World) {
    let nova = "ssh://build-node/~/projects/NovaOS";
    w.sessions.insert(0, session(ON_HOST, Provider::CLAUDE, nova, Some("claude-opus-4-5"), "Прогони тесты nova-brain на сервере", State::Idle));
    w.sessions.insert(1, session(17, Provider::CLAUDE, "ssh://mac-mini/~/projects/site", None, "Собери сайт и проверь ссылки", State::Idle));
    let now = now_ms();
    let command = "cargo test -p nova-brain";
    let items = [
        Item::user("Прогони тесты nova-brain на сервере и скажи, что упало."),
        agent(Event::TurnStarted),
        agent(Event::ToolStarted { id: "t1".into(), tool: Tool::Command { command: "hostname && git -C ~/projects/NovaOS log --oneline -1".into(), cwd: None } }),
        agent(Event::ToolFinished { id: "t1".into(), ok: true, output: "build-node\nac2ee0a Merge pull request #784".into() }),
        agent(Event::ToolStarted { id: "t2".into(), tool: Tool::Command { command: command.into(), cwd: None } }),
        agent(Event::ToolFinished { id: "t2".into(), ok: true, output: "test result: ok. 269 passed; 0 failed; 2 ignored".into() }),
        agent(Event::Text {
            id: "v1".into(),
            delta: "На build-node всё зелёное: 269 тестов nova-brain прошли, 2 пропущены (им нужен PipeWire). \
                    Запускал в `~/projects/NovaOS` на последнем main."
                .into(),
        }),
        agent(Event::TurnFinished { ok: true, error: None }),
    ];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: now - 60_000 + k as i64 * 1000, item }).collect();
    w.journals.insert(ON_HOST, journal);
}
