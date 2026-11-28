// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The scene of the branch on its way out, with `--forge DIR`: session 10
//! works in `DIR/work` (a git repository the check made, with `DIR/origin.git`
//! as its remote), has started a dev server — a page this program serves on
//! a port of its own, whose address is in a command's output — and answers
//! what the «Изменения» and «PR» panes ask as an agent would: a commit
//! message in a `nova-commit` block, a pull request in a `nova-pr` block,
//! and, given a failed check's log, a word that it is on it. `gh` is the
//! check's own fake on `PATH` (`scripts/check-brain-forge`).

use super::*;
use std::io::Read;
use std::net::TcpListener;

/// The session of the scene.
pub(crate) const FORGE: u64 = 10;

/// The page the "dev server" serves.
const PAGE: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>Превью сессии</title></head><body><h1>Превью сессии</h1><p>Страница dev-сервера агента.</p></body></html>";

pub(crate) const COMMIT_BLOCK: &str = "Вот сообщение:\n\n```nova-commit\nПомощник: коммит и PR над «Изменениями»\n\nКнопки в шапке панели, текст пишет агент сессии.\n```\n";
pub(crate) const PR_BLOCK: &str = "Вот PR:\n\n```nova-pr\nКоммит и PR из Помощника\n\n## Что\n- «Коммит» и «Создать PR» над diff\n- панель «PR» с CI\n```\n";

/// Serve the page on a free port of this machine; its address.
fn serve_page() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the page");
    let port = listener.local_addr().expect("its port").port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().map_while(Result::ok) {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let head = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", PAGE.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(PAGE.as_bytes());
        }
    });
    format!("http://localhost:{port}/")
}

pub(crate) fn with_forge(w: &mut World, dir: &str) {
    let cwd = format!("{dir}/work");
    w.sessions.insert(0, session(FORGE, Provider::CLAUDE, &cwd, Some("claude-opus-4-5"), "Коммит и PR из Помощника", State::Idle));
    let url = serve_page();
    let items = [
        Item::user("Сделай страницу превью и подними dev-сервер."),
        agent(Event::TurnStarted),
        agent(Event::ToolStarted { id: "dev".into(), tool: Tool::Command { command: "npm run dev".into(), cwd: None } }),
        agent(Event::ToolFinished { id: "dev".into(), ok: true, output: format!("  VITE v5.0.0  ready in 312 ms\n\n  ➜  Local:   {url}\n") }),
        agent(Event::Text { id: "f1".into(), delta: format!("Готово: страница — `index.html`, сервер слушает {url}") }),
        agent(Event::TurnFinished { ok: true, error: None }),
    ];
    let journal = items.into_iter().enumerate().map(|(k, item)| Entry { seq: k as u64 + 1, at: busy(FORGE) + k as i64 * 1000, item }).collect();
    w.journals.insert(FORGE, journal);
}

/// Answer what the panes ask; false for any other message.
pub(crate) fn forge_reply(world: &Arc<Mutex<World>>, id: u64, text: &str) -> bool {
    let answer = if text.contains("```nova-commit") {
        COMMIT_BLOCK.to_string()
    } else if text.contains("```nova-pr") {
        PR_BLOCK.to_string()
    } else if text.starts_with("Проверка CI") {
        let first = text.lines().find(|l| l.contains("error")).map_or("ошибка не найдена", |l| l.rsplit("Z ").next().unwrap_or(l));
        format!("Вижу в журнале: `{first}`. Исправляю.")
    } else {
        return false;
    };
    let world = world.clone();
    std::thread::spawn(move || {
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        stream(&world, id, &answer, &format!("forge{}", now_ms()));
        let mut w = world.lock().unwrap();
        w.push(id, agent(Event::TurnFinished { ok: true, error: None }), false);
        w.set_state(id, State::Idle);
    });
    true
}
