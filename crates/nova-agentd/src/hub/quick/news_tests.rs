// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! 22.11, chat 749: in a voice talk the Dispatcher heard 486 messages of its tasks' news to 54 of the person's words,
//! and the quick voice was asked a phrase on most of them («Пришёл ответ по интеграциям…», «Писарь опять спорит…»),
//! then one more on each news turn's first tool. News is the Dispatcher's own work: nobody waits for an answer there,
//! so the quick voice is asked only on the person's words.

use super::tests::{dispatcher, phrases, talk, world};
use nova_agent::{
    wire::{Message, Request, Role},
    Autonomy, Event, Provider, Tool,
};

#[test]
fn the_tasks_news_and_its_first_tool_get_no_quick_phrase_the_persons_words_do() {
    let (mut w, script) = world(&["Сейчас поставлю.", "Лишняя на новость.", "Лишняя на инструмент.", "Про тесты, секунду."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::Attach { id: d, after: 0 });
    assert_eq!(w.ask(Request::say(d, "поставь задачу на тесты")), Message::Ok);
    w.next();
    let dispatcher_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
    let created = w.ask(create);
    let Message::Created { id: t } = created else { panic!("{created:?}") };
    assert_eq!(w.ask(Request::say(t, "прогони тесты")), Message::Ok);
    let task_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
    assert_eq!(script.asked.lock().unwrap().len(), 1, "the person's words: one phrase");
    dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    // The task ends: its news goes to the idle Dispatcher, a turn of its own work.
    task_agent.send(Event::Text { id: "x".into(), delta: "Все тесты прошли.".into() }).unwrap();
    w.next();
    task_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    w.later(crate::hub::updates::GAP);
    let news = w.fakes.lock().unwrap().said.iter().any(|s| s.starts_with(nova_agent::words::updates()));
    assert!(news, "the Dispatcher was told the news");
    let archive = Tool::Other { name: "dispatch · archive_task".into(), input: serde_json::json!({"title": "прогони тесты"}) };
    dispatcher_agent.send(Event::ToolStarted { id: "t1".into(), tool: archive }).unwrap();
    w.next();
    let asked = script.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "no phrase on news, none on its first tool: {asked:?}");
    dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    // The person speaks again: their words are asked a phrase, as before.
    assert_eq!(w.ask(Request::say(d, "а что с тестами?")), Message::Ok);
    w.next();
    let asked = script.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(!phrases(&w).is_empty());
}
