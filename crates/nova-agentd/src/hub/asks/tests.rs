// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::{
    hub::{name::Namer, world::World, Naming},
    journal::tests::scratch,
    server::Client,
};
use nova_agent::{
    wire::{Message, Notice, Request, SessionInfo},
    Autonomy, Event,
};
use std::sync::{
    mpsc::{self, Receiver},
    Arc,
};

/// How task 219 ended its turn (#1280).
const ASKED: &str = "Починил #1201 и #1205, PR 1266 в поезде.\n\nПо #1209 жду вашего решения: чинить ли тест nova-remote-link здесь.";

fn dispatcher(w: &mut World) -> u64 {
    match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

/// A task of dispatcher `parent`, told `text`; its agent is the latest stand-in.
fn task(w: &mut World, parent: u64, text: &str) -> u64 {
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (provider, autonomy) = (Provider::CLAUDE, Autonomy::Auto);
    let made = Request::Create { provider, cwd, model: None, autonomy, profile: None, role: Role::Chat, parent: Some(parent) };
    let Message::Created { id } = w.ask(made) else { panic!() };
    assert_eq!(w.ask(Request::say(id, text)), Message::Ok);
    id
}

/// The latest agent answers `text` and ends its turn.
fn answers(w: &mut World, text: &str) {
    w.agent(Event::Text { id: "m".into(), delta: text.into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
}

fn info(w: &World, id: u64) -> SessionInfo {
    w.hub.list().into_iter().find(|i| i.id == id).unwrap()
}

fn watcher(w: &mut World) -> Receiver<String> {
    let (tx, rx) = mpsc::sync_channel(64);
    w.ask_as(&Client::new(90, tx, None), Request::Watch);
    rx
}

fn notices(rx: &Receiver<String>) -> Vec<Notice> {
    rx.try_iter()
        .filter_map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Notice { notice } => Some(notice),
            _ => None,
        })
        .collect()
}

/// What the dispatcher's agent was told by the service.
fn told(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
}

#[test]
fn a_task_that_ends_its_turn_waiting_for_a_decision_waits_for_the_user() {
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w);
    let t = task(&mut w, d, "почини открытые баги CI");
    answers(&mut w, ASKED);
    let asked = "По #1209 жду вашего решения: чинить ли тест nova-remote-link здесь.";
    let now = info(&w, t);
    assert_eq!((now.state, now.asks.as_deref()), (State::Idle, Some(asked)), "it waits for the user's answer, not «закончила»");
    assert!(now.waits_for_user());
    let heard = notices(&rx);
    assert_eq!(heard.iter().map(|n| (n.id, n.kind, n.text.as_str())).collect::<Vec<_>>(), [(t, NoticeKind::Asks, asked)], "a banner that stays");
    assert!(told(&w).iter().any(|l| l.contains(&format!("Задача {t}")) && l.contains(&format!("ждёт ответа человека: «{asked}»"))), "{:?}", told(&w));
    let Message::Brief { brief } = w.ask(Request::Brief { id: t }) else { panic!() };
    assert_eq!(brief.asks.as_deref(), Some(asked), "the dispatcher's tools see it");
    // The question outlives the service.
    let mut w = w.restart();
    assert_eq!(info(&w, t).asks.as_deref(), Some(asked));
    assert!(info(&w, t).waits_for_user(), "asleep, still waiting");
    // The dispatcher passes the user's word on: answered.
    assert_eq!(w.ask(Request::say(t, "Чини здесь")), Message::Ok);
    let now = info(&w, t);
    assert_eq!((now.state, now.asks.as_deref()), (State::Working, None));
    assert!(!now.waits_for_user());
}

#[test]
fn the_banner_goes_when_the_task_goes_on() {
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w);
    let t = task(&mut w, d, "почини");
    let agent = w.fakes.lock().unwrap().speak.clone().unwrap();
    answers(&mut w, ASKED);
    notices(&rx);
    assert_eq!(w.ask(Request::say(t, "чини здесь")), Message::Ok);
    assert!(notices(&rx).iter().any(|n| n.id == t && n.kind == NoticeKind::Over), "answered: its banner goes");
    agent.send(Event::Text { id: "n".into(), delta: "Починил, PR 1281.".into() }).unwrap();
    w.next();
    agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    assert_eq!(info(&w, t).asks, None, "a report asks nothing");
    assert!(notices(&rx).iter().any(|n| n.id == t && n.kind == NoticeKind::Finished));
}

#[test]
fn a_card_is_the_question_and_the_users_own_chat_is_read_too() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w);
    let t = task(&mut w, d, "почини");
    w.agent(crate::hub::world::approval("q1"));
    assert_eq!(info(&w, t).asks, None);
    assert!(info(&w, t).waits_for_user(), "the card waits");
    // 2026-11-14: chats 377 and 374, the user's own, slept on a question unseen.
    let chat = w.create();
    w.ask(Request::say(chat, "что лучше?"));
    answers(&mut w, "Есть два пути.\n\nСкажите, какой вариант вам ближе?");
    assert_eq!(info(&w, chat).asks.as_deref(), Some("Скажите, какой вариант вам ближе?"), "that the user may be reading it answers nothing");
}

#[test]
fn a_task_and_its_subtasks_are_told_to_ask_with_a_card_and_a_chat_is_not() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w);
    w.ask(Request::say(d, "привет"));
    task(&mut w, d, "почини");
    let chat = w.create();
    w.ask(Request::say(chat, "привет"));
    let configs = w.fakes.lock().unwrap().configs.clone();
    let asks = |i: usize| configs[i].instructions.as_deref().unwrap_or_default().contains("AskUserQuestion");
    assert_eq!((asks(0), asks(1), asks(2)), (false, true, false), "the dispatcher, its task, the user's chat");
}

/// The service model, as a test says it answers.
struct Says(&'static str);
impl Namer for Says {
    fn name(&self, _: &str, _: Option<&nova_agent::accounts::Account>) -> Option<String> {
        None
    }
    fn judge(&self, question: &str, _: Option<&nova_agent::accounts::Account>) -> Option<String> {
        assert!(question.contains("<message>") && question.contains("Метка train нужна?"), "it reads the answer's end");
        Some(self.0.into())
    }
}

#[test]
fn a_doubt_is_the_service_models_to_decide() {
    let mut w = World::new(scratch());
    w.hub.naming = Naming::default().with(Provider::CLAUDE, Arc::new(Says("YES: Влить PR 1266 сейчас?")));
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w);
    let t = task(&mut w, d, "доделай PR");
    answers(&mut w, "Тесты зелёные.\n\nМетка train нужна?");
    assert_eq!(info(&w, t).asks, None, "not before the model's word");
    w.next();
    assert_eq!(info(&w, t).asks.as_deref(), Some("Влить PR 1266 сейчас?"));
    assert!(notices(&rx).iter().any(|n| n.id == t && n.kind == NoticeKind::Asks && n.text == "Влить PR 1266 сейчас?"));
    // Its first line («закончила») went at once; the correction waits for the
    // dispatcher's turn to end and keeps its pace.
    let dispatcher_agent = w.fakes.lock().unwrap().voices[1].clone();
    dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    w.later(crate::hub::updates::GAP);
    assert!(told(&w).last().is_some_and(|l| l.contains("ждёт ответа человека: «Влить PR 1266 сейчас?»")), "{:?}", told(&w));
}

#[test]
fn the_models_no_or_a_late_word_marks_nothing() {
    let mut w = World::new(scratch());
    w.hub.naming = Naming::default().with(Provider::CLAUDE, Arc::new(Says("NO")));
    let d = dispatcher(&mut w);
    let t = task(&mut w, d, "доделай PR");
    answers(&mut w, "Тесты зелёные.\n\nМетка train нужна?");
    w.next();
    assert_eq!(info(&w, t).asks, None, "the model said no");
    let seq = w.hub.sessions[&t].journal.last_seq();
    assert_eq!(w.ask(Request::say(t, "ещё")), Message::Ok);
    w.hub.on_judged(t, seq, Some("Влить сейчас?".into()), w.now);
    assert_eq!(info(&w, t).asks, None, "the task went on meanwhile: the word is late");
}

#[test]
fn words_put_to_the_person_need_no_question_mark() {
    for asks in ["Разрешаете?", "Нужно ваше решение, какой вариант взять."] {
        assert!(put(asks), "{asks}");
    }
    for tells in ["Проверка идёт.", "Четыре.", "Задача семь закончила, тесты зелёные."] {
        assert!(!put(tells), "{tells}");
    }
    // Unheard whole, an answer owes whatever its words; heard in part, only a rest that asks.
    assert!(unheard_put("Задача про звук ожидает разрешения на перезапуск.", false));
    assert!(!unheard_put("Остальные задачи работают.", true));
    assert!(unheard_put("И ещё: перезапустить звук?", true));
}

#[test]
fn the_user_says_a_question_is_none_and_the_agent_hears_nothing() {
    // #1612: a step of instructions read as a question; writing to the agent was the only way out.
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let chat = w.create();
    w.ask(Request::say(chat, "что проверить?"));
    answers(&mut w, "Есть два пути.\n\nСкажите, какой вариант вам ближе?");
    assert!(info(&w, chat).waits_for_user());
    notices(&rx);
    let said = w.fakes.lock().unwrap().said.len();
    let tools = w.client.clone().behind(crate::doors::Door::Dispatcher);
    assert!(matches!(w.ask_as(&tools, Request::NotAQuestion { id: chat }), Message::Error { .. }), "the user's word, not a dispatcher's");
    assert_eq!(w.ask(Request::NotAQuestion { id: chat }), Message::Ok);
    let now = info(&w, chat);
    assert_eq!((now.state, now.asks.as_deref()), (State::Idle, None));
    assert!(!now.waits_for_user());
    assert_eq!(w.fakes.lock().unwrap().said.len(), said, "its agent is told nothing");
    assert!(notices(&rx).iter().any(|n| n.id == chat && n.kind == NoticeKind::Over), "its banner goes");
    let Message::Decisions { decisions } = w.ask(Request::Decisions) else { panic!() };
    assert!(decisions.iter().all(|d| d.id != chat), "{decisions:?}");
    assert!(matches!(w.ask(Request::NotAQuestion { id: chat }), Message::Error { .. }), "nothing left to take back");
    // It stays taken back through a restart.
    let w = w.restart();
    assert_eq!(info(&w, chat).asks, None);
}
