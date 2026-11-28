// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reactions as the service takes them ([`nova_agent::reaction`]): the
//! user's turn is journaled with its reaction and a short line, and the
//! agent answers as NovaOS's instructions ask — approval: noted in the
//! taste notebook, in a sentence; disapproval or doubt: its guesses at
//! what is wrong, then a question.

use super::{agent, World};
use nova_agent::{
    reaction::{shown, Mood, Reaction},
    wire::{Item, State},
    Event, Tool,
};
use std::sync::{Arc, Mutex};

/// What the agent says to `r`, in pieces.
fn answer(r: &Reaction) -> Vec<String> {
    match r.mood {
        Mood::Approve => vec![format!("Записала в блокнот вкуса: {} — ", r.emoji), "сравнения показывать таблицей, а не списком.".into()],
        _ => vec![
            "Похоже, что-то здесь не так. Мои догадки:\n\n".into(),
            "1. **Слишком длинно** — можно сократить до двух строк.\n".into(),
            "2. **Не та команда** — `rm -rf` без вопроса опасен, лучше переносить в корзину.\n\n".into(),
            "Что именно не понравилось?".into(),
        ],
    }
}

/// Session `id` hears reaction `r`.
pub(crate) fn said(world: Arc<Mutex<World>>, w: &mut World, id: u64, r: Reaction) {
    w.push(id, Item::User { relayed: false, aloud: None, delivery: None,
        text: shown(&r), attachments: vec![], source: None, aside: None, reaction: Some(r.clone()) }, false);
    std::thread::spawn(move || {
        let piece = world.lock().unwrap().piece;
        {
            let mut w = world.lock().unwrap();
            w.set_state(id, State::Working);
            w.push(id, agent(Event::TurnStarted), false);
        }
        if r.mood == Mood::Approve {
            let tool = Tool::Other { name: "mcp__nova__note_taste".into(), input: serde_json::json!({ "kind": "like", "conclusion": "Сравнения — таблицей" }) };
            world.lock().unwrap().push(id, agent(Event::ToolStarted { id: format!("t{id}"), tool }), false);
            std::thread::sleep(piece);
            world.lock().unwrap().push(id, agent(Event::ToolFinished { id: format!("t{id}"), ok: true, output: "Noted".into() }), false);
        }
        for (k, p) in answer(&r).into_iter().enumerate() {
            std::thread::sleep(piece);
            world.lock().unwrap().push(id, agent(Event::Text { id: format!("re{id}"), delta: p }), k > 0);
        }
        let mut w = world.lock().unwrap();
        w.push(id, agent(Event::TurnFinished { ok: true, error: None }), false);
        w.set_state(id, State::Idle);
    });
}
