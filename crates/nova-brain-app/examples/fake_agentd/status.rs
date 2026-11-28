// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Статус проекта» in the canned world: the project's work
//! (`Request::Work`) — each open session of the project not in git,
//! made up as the real service would say it — and the dispatcher's answer
//! to the status request: its `project_status` call, then a small table.

use super::*;
use nova_agent::work::Work;

/// Whether `text` is the status request, in any language the window speaks.
pub(crate) fn is_status(text: &str) -> bool {
    nova_words::lang::ALL.into_iter().any(|l| nova_words::lang::with(l, || text == nova_brain::words::status::ask()))
}

/// `Request::Work`: the project's sessions, dispatchers aside.
pub(crate) fn work(w: &World, project: Option<String>) -> Message {
    let sessions = w
        .sessions
        .iter()
        .filter(|s| s.role != Role::Dispatcher && s.project == project)
        .map(|s| Work { id: s.id, why: "not in git".into(), ..Work::default() })
        .collect();
    Message::Work { sessions }
}

/// The dispatcher `id` answers the status request.
pub(crate) fn status_reply(world: Arc<Mutex<World>>, id: u64) {
    std::thread::spawn(move || {
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
            let tool = Tool::Other { name: "dispatch · project_status".into(), input: serde_json::json!({}) };
            w.push(id, agent(Event::ToolStarted { id: format!("ps{id}"), tool }), false);
            w.push(id, agent(Event::ToolFinished { id: format!("ps{id}"), ok: true, output: "1 open in this project.".into() }), false);
        }
        let n = world.lock().unwrap().journals.get(&id).map_or(0, Vec::len);
        let answer = "| Задача | Состояние |\n|---|---|\n| Проверь место на диске | готова, не в git |\n\nВнимания сейчас ничего не требует.";
        stream(&world, id, answer, &format!("ps{n}"));
        let mut w = world.lock().unwrap();
        w.push(id, agent(Event::TurnFinished { ok: true, error: None }), false);
        w.set_state(id, State::Idle);
    });
}
