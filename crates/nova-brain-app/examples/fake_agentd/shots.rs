// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! With `--shots DIR`, in session 30 the user gave a picture and the agent
//! read it; then the agent checked its work on the stand: a test session's
//! steps, each with a `screenshot` (its picture kept in `DIR` as the
//! service keeps a tool's pictures), the last one the verdict. Chat
//! 31 is its parent: the update of the task names the latest shots
//! (`docs/system-brain/shots.md`, `scripts/check-brain-shots`). The
//! pictures are the public light and dark desktop demos from `docs/screens`.

use super::*;
use nova_agent::shot::Shot;

/// The sessions of the scene.
pub(crate) const CHECKED: u64 = 30;
pub(crate) const PARENT: u64 = 31;

/// NovaOS's screens, copied into `dir` as shots: their paths.
fn pictures(dir: &str) -> std::io::Result<Vec<String>> {
    let screens = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/screens");
    std::fs::create_dir_all(dir)?;
    let mut out = Vec::new();
    for (name, from) in [("s1-1.png", "m1-light.png"), ("s2-1.png", "m1-dark.png"), ("s3-1.png", "m1-light.png"), ("given.png", "m1-dark.png")] {
        let to = format!("{dir}/{name}");
        std::fs::copy(format!("{screens}/{from}"), &to)?;
        out.push(to);
    }
    Ok(out)
}

fn call(id: &str, tool: &str, input: serde_json::Value) -> Item {
    agent(Event::ToolStarted { id: id.into(), tool: Tool::Other { name: format!("nova · {tool}"), input } })
}

fn done(id: &str, output: &str) -> Item {
    agent(Event::ToolFinished { id: id.into(), ok: true, output: output.into() })
}

fn shot(id: &str, path: &str) -> Item {
    agent(Event::Shots { id: id.into(), shots: vec![Shot { path: path.into(), media_type: "image/png".into(), bytes: Vec::new() }] })
}

pub(crate) fn with_shots(w: &mut World, dir: &str) {
    let p = match pictures(dir) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("fake_agentd: cannot make the shots in {dir}: {e}");
            return;
        }
    };
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
    let nova = format!("{home}/projects/NovaOS");
    w.sessions.insert(0, SessionInfo { parent: Some(PARENT), ..session(CHECKED, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Проверить Настройки на стенде", State::Idle) });
    w.sessions.insert(0, session(PARENT, Provider::CLAUDE, &nova, Some("claude-opus-4-5"), "Тема и Настройки", State::Idle));
    let items = vec![
        Item::User { relayed: false, aloud: None, delivery: None,
            text: "А тут кнопка съехала?".into(), attachments: vec![p[3].clone()], source: None, aside: None, reaction: None },
        agent(Event::TurnStarted),
        agent(Event::ToolStarted { id: "r1".into(), tool: Tool::Read { path: p[3].clone() } }),
        done("r1", ""),
        agent(Event::Text { id: "m2".into(), delta: "Нет, кнопка на месте: она под панелью, просто в тени.".into() }),
        agent(Event::TurnFinished { ok: true, error: None }),
        Item::user("Проверь на стенде, как Настройки переключают тему"),
        agent(Event::TurnStarted),
        call("t0", "test_start", serde_json::json!({ "goal": "Переключить тему в Настройках" })),
        done("t0", "Test session started"),
        call("t1", "test_step", serde_json::json!({ "name": "Открыть Настройки" })),
        done("t1", "Step 1"),
        call("s1", "screenshot", serde_json::json!({ "caption": "Настройки открылись на «Внешнем виде»" })),
        done("s1", "Window 4, 1600×900"),
        shot("s1", &p[0]),
        call("t2", "test_step", serde_json::json!({ "name": "Включить тёмную тему" })),
        done("t2", "Step 2"),
        call("s2", "screenshot", serde_json::json!({})),
        done("s2", "Window 4, 1600×900"),
        shot("s2", &p[1]),
        call("s3", "screenshot", serde_json::json!({ "caption": "Итог: тема вернулась, текст читается" })),
        done("s3", "Window 4, 1600×900"),
        shot("s3", &p[2]),
        agent(Event::Text { id: "m1".into(), delta: "Проверил: тема переключается в обе стороны, текст читается. Снимки каждого шага — выше.".into() }),
        agent(Event::TurnFinished { ok: true, error: None }),
    ];
    let at = |k: usize| now_ms() - 600_000 + k as i64 * 1000;
    w.journals.insert(CHECKED, items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: at(k), item }).collect());
    let update = format!("[обновления задач]\nЗадача 30 «Проверить Настройки на стенде»: закончила, снимки: 3 {} {} {}", p[0], p[1], p[2]);
    let parent = vec![Item::user("Проверь тему в Настройках подзадачей"), Item::said_by(nova_agent::wire::UPDATES, &update)];
    w.journals.insert(PARENT, parent.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: at(k), item }).collect());
}
