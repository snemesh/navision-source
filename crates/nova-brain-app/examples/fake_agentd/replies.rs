// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How the stand-in answers a message: streamed replies, the rich answer,
//! the dispatcher and a permission to ask for.

use super::*;

pub(crate) const ANSWER: &str = "## Docker на сервере

Сначала проверил, что уже установлено:

- **Docker** не найден в `PATH`
- служба `containerd` не запущена, её поставит пакет
1. Поставлю пакет `docker.io` из репозитория Ubuntu
2. Добавлю вас в группу `docker`, чтобы команды шли без sudo

```
sudo apt install -y docker.io
sudo usermod -aG docker $USER
```

Для установки нужны права администратора — подтвердите, пожалуйста.";

pub(crate) const REPLY: [&str; 8] = [
    "Принято. ",
    "Смотрю, ",
    "что ",
    "сейчас ",
    "запущено ",
    "на сервере",
    " — ",
    "минуту.",
];

/// The rich answer of session 5.
pub(crate) const RICH: &str = include_str!("../rich.md");

/// Stream `text` into session `id` as the agent's answer `msg`, two words at a time.
pub(crate) fn stream(world: &Arc<Mutex<World>>, id: u64, text: &str, msg: &str) {
    let piece = world.lock().unwrap().piece;
    let words: Vec<&str> = text.split_inclusive(' ').collect();
    for (k, chunk) in words.chunks(2).enumerate() {
        std::thread::sleep(piece);
        world.lock().unwrap().push(
            id,
            agent(Event::Text {
                id: msg.into(),
                delta: chunk.concat(),
            }),
            k > 0,
        );
    }
}

/// The dispatcher answers `text`, briefly; a task it starts tells its end
/// later through an update.
pub(crate) fn dispatcher_reply(world: Arc<Mutex<World>>, id: u64, text: String) {
    /// One turn at a time, as the service runs them.
    static TURN: Mutex<()> = Mutex::new(());
    std::thread::spawn(move || {
        let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let piece = world.lock().unwrap().piece;
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        let lower = text.to_lowercase();
        let task =
            if lower.contains("задач") || lower.contains("поставь") || lower.contains("провер")
            {
                let mut w = world.lock().unwrap();
                let task = w.next_id;
                w.next_id += 1;
                let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
                // A project's dispatcher: its tasks role's CLI, in its folder.
                let (provider, cwd, project) = w.task_agent(id, &home);
                w.sessions.insert(
                    1,
                    SessionInfo {
                        parent: Some(id),
                        project,
                        plan: Some(Progress { done: 0, total: 3 }),
                        ..session(
                            task,
                            provider,
                            &cwd,
                            None,
                            "Проверь место на диске",
                            State::Working,
                        )
                    },
                );
                w.push(task, Item::user("Проверь место на диске"), false);
                w.push(
                    id,
                    agent(Event::ToolStarted {
                        id: format!("s{task}"),
                        tool: start_task("проверь место на диске"),
                    }),
                    false,
                );
                w.push(
                    id,
                    agent(Event::ToolFinished {
                        id: format!("s{task}"),
                        ok: true,
                        output: format!("задача {task}"),
                    }),
                    false,
                );
                Some(task)
            } else {
                None
            };
        let answer = match task {
            Some(_) => "Запустила задачу «проверь место на диске». Скажу, когда будет готово.",
            None if lower.starts_with("да") || lower.contains("разреш") => {
                let mut w = world.lock().unwrap();
                w.set_state(8, State::Working);
                w.pending.remove(&8);
                "Разрешила. Обновление пакетов пошло."
            }
            None => "Поняла. Тесты ещё идут, остальное ждёт вас.",
        };
        let n = world.lock().unwrap().journals.get(&id).map_or(0, Vec::len);
        stream(&world, id, answer, &format!("d{n}"));
        {
            let mut w = world.lock().unwrap();
            w.push(
                id,
                agent(Event::TurnFinished {
                    ok: true,
                    error: None,
                }),
                false,
            );
            w.set_state(id, State::Idle);
        }
        let Some(task) = task else { return };
        drop(turn);
        // The task works, ends, and the service tells the dispatcher.
        std::thread::sleep(piece * 20);
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut w = world.lock().unwrap();
            w.push(
                task,
                agent(Event::Text {
                    id: "r".into(),
                    delta: "Свободно 214 ГБ из 512.".into(),
                }),
                false,
            );
            w.set_state(task, State::Idle);
            if let Some(s) = w.info(task) {
                s.plan = Some(Progress { done: 3, total: 3 });
            }
            w.push(id, Item::said_by(UPDATES, format!("[обновления задач]\nЗадача {task} «Проверь место на диске»: готово, план 3/3: Свободно 214 ГБ из 512.")), false);
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        let n = world.lock().unwrap().journals.get(&id).map_or(0, Vec::len);
        stream(
            &world,
            id,
            "Проверка диска готова: свободно двести четырнадцать гигабайт из пятисот двенадцати.",
            &format!("d{n}"),
        );
        let mut w = world.lock().unwrap();
        w.push(
            id,
            agent(Event::TurnFinished {
                ok: true,
                error: None,
            }),
            false,
        );
        w.set_state(id, State::Idle);
    });
}

pub(crate) const LS: &str = "ls ~/projects";
pub(crate) const LISTED: &str = "NovaOS  agno-playground  dotfiles  site  kingston-backup";

/// `text` in the recorded rhythm's pieces (byte sizes snapped forward to a
/// character, repeated when the text is longer), else 48 bytes every `even`.
fn paced<'a>(text: &'a str, rhythm: &[(Duration, usize)], even: Duration) -> Vec<(Duration, &'a str)> {
    if rhythm.is_empty() { return pieces(text, 48).into_iter().map(|p| (even, p)).collect(); }
    let mut out = Vec::new();
    let mut at = 0;
    for &(gap, n) in rhythm.iter().cycle() {
        if at >= text.len() { break; }
        let mut end = (at + n.max(1)).min(text.len());
        while !text.is_char_boundary(end) { end += 1; }
        out.push((gap, &text[at..end]));
        at = end;
    }
    out
}

/// Stream the rich answer into session `id`, a tool call first.
pub(crate) fn rich_reply(world: Arc<Mutex<World>>, id: u64) {
    std::thread::spawn(move || {
        let piece = world.lock().unwrap().piece;
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
            w.push(
                id,
                agent(Event::ToolStarted {
                    id: format!("ls{id}"),
                    tool: Tool::Command {
                        command: LS.into(),
                        cwd: None,
                    },
                }),
                false,
            );
        }
        std::thread::sleep(piece * 2);
        world.lock().unwrap().push(
            id,
            agent(Event::ToolFinished {
                id: format!("ls{id}"),
                ok: true,
                output: LISTED.into(),
            }),
            false,
        );
        let rhythm = world.lock().unwrap().rhythm.clone();
        for (k, (gap, p)) in paced(RICH, &rhythm, piece / 3).into_iter().enumerate() {
            std::thread::sleep(gap);
            world.lock().unwrap().push(
                id,
                agent(Event::Text {
                    id: format!("rich{id}"),
                    delta: p.into(),
                }),
                k > 0,
            );
        }
        let mut w = world.lock().unwrap();
        w.push(
            id,
            agent(Event::TurnFinished {
                ok: true,
                error: None,
            }),
            false,
        );
        w.set_state(id, State::Idle);
    });
}

/// Stream a reply into session `id` from a thread of its own; `lead` goes
/// first (the names of attached files).
pub(crate) fn reply(
    world: Arc<Mutex<World>>,
    id: u64,
    then: Option<(String, Tool)>,
    lead: Option<String>,
) {
    std::thread::spawn(move || {
        let piece = world.lock().unwrap().piece;
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        if let Some((tool_id, tool)) = then {
            world.lock().unwrap().push(
                id,
                agent(Event::ToolStarted {
                    id: tool_id.clone(),
                    tool,
                }),
                false,
            );
            std::thread::sleep(piece * 3);
            world.lock().unwrap().push(
                id,
                agent(Event::ToolFinished {
                    id: tool_id,
                    ok: true,
                    output: "docker.io установлен".into(),
                }),
                false,
            );
        } else {
            // A message: the agent plans, edits a file, then says so.
            let steps = ["Посмотреть, что запущено", "Записать отчёт", "Ответить"];
            world.lock().unwrap().push(id, plan(&steps, 0), false);
            std::thread::sleep(piece * 2);
            let tool = Tool::Edit {
                path: "/tmp/report.md".into(),
                diff: None,
                files: vec![FileDiff::whole(
                    "/tmp/report.md",
                    ChangeKind::Write,
                    "# Отчёт\n\n- nginx: работает\n- postgres: работает\n",
                    DIFF_LIMIT,
                )],
            };
            world.lock().unwrap().push(
                id,
                agent(Event::ToolStarted {
                    id: format!("w{id}"),
                    tool,
                }),
                false,
            );
            world.lock().unwrap().push(id, plan(&steps, 2), false);
            std::thread::sleep(piece * 2);
            world.lock().unwrap().push(
                id,
                agent(Event::ToolFinished {
                    id: format!("w{id}"),
                    ok: true,
                    output: String::new(),
                }),
                false,
            );
        }
        for (k, p) in lead.iter().map(String::as_str).chain(REPLY).enumerate() {
            std::thread::sleep(piece);
            world.lock().unwrap().push(
                id,
                agent(Event::Text {
                    id: format!("r{id}"),
                    delta: p.into(),
                }),
                k > 0,
            );
        }
        let mut w = world.lock().unwrap();
        w.push(
            id,
            agent(Event::TurnFinished {
                ok: true,
                error: None,
            }),
            false,
        );
        w.set_state(id, State::Idle);
    });
}

/// A reply that waits for a permission: the agent says what it will do and
/// asks to install Docker; the turn goes on once it is answered.
pub(crate) fn ask_reply(world: Arc<Mutex<World>>, id: u64) {
    std::thread::spawn(move || {
        let piece = world.lock().unwrap().piece;
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        std::thread::sleep(piece);
        let mut w = world.lock().unwrap();
        w.push(
            id,
            agent(Event::Text {
                id: format!("q{id}"),
                delta: "Поставлю docker.io из репозитория Ubuntu — для этого нужен sudo.".into(),
            }),
            false,
        );
        let tool = Tool::Command {
            command: "sudo apt install -y docker.io".into(),
            cwd: None,
        };
        let approval = format!("ask{id}");
        w.push(
            id,
            agent(Event::Approval(Approval {
                id: approval.clone(),
                tool,
                reason: Some("Установка пакета меняет систему".into()),
            })),
            false,
        );
        w.pending.entry(id).or_default().push(approval);
        w.set_state(id, State::Waiting);
    });
}

/// A reply that asks a question with options (`AskUserQuestion`): the
/// format of a report; the turn goes on once it is answered.
pub(crate) fn question_reply(world: Arc<Mutex<World>>, id: u64) {
    std::thread::spawn(move || {
        let piece = world.lock().unwrap().piece;
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        std::thread::sleep(piece);
        let mut w = world.lock().unwrap();
        let input = serde_json::json!({"questions": [{
            "question": "В каком формате сделать отчёт?",
            "header": "Формат",
            "options": [{"label": "PDF", "description": "для печати"}, {"label": "Markdown", "description": "чтобы править"}, {"label": "HTML"}],
            "multiSelect": false
        }]});
        let approval = format!("question{id}");
        w.push(
            id,
            agent(Event::Approval(Approval {
                id: approval.clone(),
                tool: Tool::Other { name: nova_agent::QUESTION_TOOL.into(), input },
                reason: None,
            })),
            false,
        );
        w.pending.entry(id).or_default().push(approval);
        w.set_state(id, State::Waiting);
    });
}
