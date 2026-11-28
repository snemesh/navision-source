// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Intake, independent work and recovery while a personal question is pending.

use crate::{hub::world::World, journal::tests::scratch, server::Client};
use nova_agent::{
    wire::{Message, Notice, NoticeKind, Request, Role},
    Autonomy, Event, Provider,
};
use std::sync::mpsc::{self, Receiver, Sender};

/// The mark of the line pressed back on the dispatcher.
const PRESSED: &str = "Ты закончил прошлый ход вопросом человеку";

fn dispatcher(w: &mut World, autopilot: bool) -> u64 {
    let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else {
        panic!()
    };
    assert_eq!(w.ask(Request::Autopilot { id, on: autopilot }), Message::Ok);
    id
}

/// A task of `d` that ends its turn with a report: the dispatcher hears of it.
fn task_reports(w: &mut World, d: u64) -> u64 {
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let made = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
    let Message::Created { id } = w.ask(made) else { panic!() };
    assert_eq!(w.ask(Request::say(id, "собери экран входа")), Message::Ok);
    answers(w, "Экран входа собран, тесты зелёные.");
    id
}

/// The latest agent answers `text` and ends its turn; what the service
/// tells after it goes, past the updates' pace.
fn answers(w: &mut World, text: &str) {
    w.agent(Event::Text { id: "m".into(), delta: text.into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.later(crate::hub::updates::GAP);
}

/// The way the latest agent started speaks: the dispatcher's, once its tasks' news woke it.
fn latest_voice(w: &World) -> Sender<Event> {
    w.fakes.lock().unwrap().voices.last().unwrap().clone()
}

/// The dispatcher (by its `voice`) answers `text` and ends its turn.
fn says(w: &mut World, voice: &Sender<Event>, text: &str) {
    for event in [Event::Text { id: "m".into(), delta: text.into() }, Event::TurnFinished { ok: true, error: None }] {
        voice.send(event).unwrap();
        w.next();
    }
    w.later(crate::hub::updates::GAP);
}

fn watcher(w: &mut World) -> Receiver<String> {
    let (tx, rx) = mpsc::sync_channel(256);
    w.ask_as(&Client::new(90, tx, None), Request::Watch);
    rx
}

fn notices(rx: &Receiver<String>, id: u64) -> Vec<NoticeKind> {
    rx.try_iter()
        .filter_map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Notice { notice: Notice { id: n, kind, .. } } if n == id => Some(kind),
            _ => None,
        })
        .collect()
}

/// What the service told the dispatcher's agent.
fn told(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.contains(nova_agent::words::updates())).cloned().collect()
}

fn pressed(w: &World) -> usize {
    told(w).iter().filter(|s| s.contains(PRESSED)).count()
}

#[test]
fn on_autopilot_its_own_question_is_pressed_back_once_then_shown_to_the_person() {
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w, true);
    task_reports(&mut w, d);
    assert_eq!(told(&w).len(), 1, "the task's end woke the dispatcher");
    // It ends the turn the service woke by asking the person.
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Экран входа готов. Продолжать реализацию приложения?");
    assert_eq!(pressed(&w), 1, "told once to decide itself: {:?}", told(&w));
    assert!(told(&w).last().unwrap().contains("Продолжать реализацию приложения?"));
    assert!(told(&w).last().unwrap().contains("почту, мессенджер или соцсеть"), "the person's own consent named as theirs: sending in their name only");
    assert!(notices(&rx, d).iter().all(|k| *k != NoticeKind::Asks), "no banner yet: it is its to decide");
    // Asked again in other words: not pressed again, shown to the person.
    says(&mut w, &voice, "Нужно ваше решение: публиковать сборку в TestFlight от вашего имени?");
    assert_eq!(pressed(&w), 1, "never a second time in the same chain");
    assert_eq!(notices(&rx, d).last(), Some(&NoticeKind::Asks), "the person sees what waits for them");
    let mut w = w.restart();
    assert!(w.hub.sessions[&d].info.waits_for_user(), "the original question survives without a new turn");
    task_reports(&mut w, d);
    assert!(told(&w).last().unwrap().contains("TestFlight"));
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Вторая задача готова.");
    assert!(w.hub.sessions[&d].info.waits_for_user());
    assert_eq!(w.ask(Request::say(d, "Публикацию отложи")), Message::Ok);
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Публикацию отложила.");
    assert!(!w.hub.sessions[&d].info.waits_for_user(), "a direct answer clears the wait");
    assert_eq!(pressed(&w), 0);

}

#[test]
fn a_routine_intake_question_gets_a_work_turn_only_on_autopilot() {
    for autopilot in [false, true] {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w, autopilot);
        if autopilot {
            assert_eq!(w.ask(Request::say(d, "что дальше?")), Message::Ok);
        } else {
            task_reports(&mut w, d);
        }
        let voice = latest_voice(&w);
        says(&mut w, &voice, "Можно взять следующий экран. Продолжать реализацию?");
        assert_eq!(pressed(&w), usize::from(autopilot));
        assert_eq!(w.hub.sessions[&d].round.pressed, autopilot);
        if autopilot {
            says(&mut w, &voice, "Продолжать?");
            assert!(!w.hub.sessions[&d].info.waits_for_user());
            assert_eq!(pressed(&w), 1, "do not retry in a tight loop");
            w.later(crate::hub::rounds::SOONEST + crate::hub::updates::GAP);
            assert_eq!(pressed(&w), 2, "another work turn without any open tasks or user answer");
        }
    }
}

#[test]
fn a_question_sent_only_to_the_absent_user_survives_the_turn() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, true);
    w.ask(Request::say(d, "Собери отчёт и настрой счета."));
    assert!(w.hub.tell_user(d, "Продолжать?", nova_agent::tell::Kind::Question).is_err());
    assert!(w.hub.sessions[&d].info.asks.is_none());
    w.hub.tell_user(d, "Какая ставка для счёта?", nova_agent::tell::Kind::Question).unwrap();
    answers(&mut w, nova_agent::wire::SILENT);
    assert_eq!(w.hub.sessions[&d].info.asks.as_deref(), Some("Какая ставка для счёта?"));
    task_reports(&mut w, d);
    assert!(told(&w).last().unwrap().contains("Какая ставка"));
}

#[test]
fn an_intake_requirement_survives_an_independent_work_turn() {
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w, true);
    w.ask(Request::say(d, "Собери отчёт и настрой счета."));
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Вопрос: какую ставку указывать в счёте?");
    assert_eq!(notices(&rx, d).last(), Some(&NoticeKind::Asks));
    w.hub.refresh_wait_notice(d);
    assert!(notices(&rx, d).is_empty(), "refreshing the same pending question never asks twice");
    task_reports(&mut w, d);
    assert!(told(&w).last().unwrap().contains("какую ставку"));
    assert!(w.hub.sessions[&d].info.waits_for_user());
    says(&mut w, &voice, "Отчёт проверен.");
    assert!(notices(&rx, d).is_empty(), "the pending banner remains until answered");
    assert!(w.hub.sessions[&d].info.asks.as_deref().unwrap().contains("ставку"));
}

#[test]
fn a_relayed_question_still_prompts_the_dispatcher_to_resolve_it() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, true);
    let t = task_reports(&mut w, d);
    let voice = latest_voice(&w);
    w.hub.sessions.get_mut(&t).unwrap().info.asks = Some("Влить его?".into());
    says(&mut w, &voice, "Задача спрашивает, вливать ли PR. Влить его?");
    assert_eq!(pressed(&w), 1, "the dispatcher must resolve the waiting task, not relay it");
    // And advice for some day is no question at all.
    w.hub.sessions.get_mut(&t).unwrap().info.asks = None;
    task_reports(&mut w, d);
    says(&mut w, &voice, "Всё влито. Сообщите, если повторится.");
    assert_eq!(pressed(&w), 1);
}

#[test]
fn relayed_task_question_can_be_decided_and_delivered_without_the_person() {
    use crate::doors::Door;
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, true);
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let made = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
    let Message::Created { id: t } = w.ask(made) else { panic!() };
    assert_eq!(w.ask(Request::say(t, "Почини проверку")), Message::Ok);
    answers(&mut w, "Вопрос: исправить упавший тест в этой задаче?");
    assert!(w.hub.sessions[&t].info.asks.is_some());
    let voice = latest_voice(&w);
    let question = format!("Перезапускаем прогон на стенде {}?", "с текущей конфигурацией ".repeat(18).trim_end());
    says(&mut w, &voice, &question);
    assert_eq!(pressed(&w), 1);
    let tools = w.client.clone().behind(Door::Dispatcher);
    assert_eq!(w.ask_as(&tools, Request::say(t, "Да, исправь тест и повтори проверку")), Message::Ok);
    assert!(w.hub.sessions[&t].info.asks.is_none());
    assert!(w.fakes.lock().unwrap().said.iter().any(|text| text == "Да, исправь тест и повтори проверку"));
}

#[test]
fn another_tasks_wait_does_not_hide_its_own_question() {
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w, true);
    let t = task_reports(&mut w, d);
    let voice = latest_voice(&w);
    w.hub.sessions.get_mut(&t).unwrap().info.asks = Some("Влить его?".into());
    says(&mut w, &voice, "Следующий экран готов. Продолжать реализацию?");
    assert_eq!(pressed(&w), 1, "an unrelated wait must not swallow its question");
    says(&mut w, &voice, "Вопрос: для публикации сборки требуется ваше личное согласие.");
    assert_eq!(pressed(&w), 1);
    assert_eq!(notices(&rx, d).last(), Some(&NoticeKind::Asks));
}

#[test]
fn the_recovery_instruction_names_a_supported_signal_for_personal_consent() {
    let instruction = crate::words::autopilot::own_question("Продолжать реализацию?");
    assert!(instruction.contains("Вопрос:"), "a bare statement of waiting is not a guaranteed signal");
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w, true);
    task_reports(&mut w, d);
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Экран готов. Продолжать реализацию?");
    says(&mut w, &voice, "Вопрос: публикация в TestFlight ждёт вашего личного согласия.");
    assert_eq!(pressed(&w), 1);
    assert_eq!(notices(&rx, d).last(), Some(&NoticeKind::Asks));
}

#[test]
fn its_question_for_the_persons_consent_with_what_to_do_then_waits_for_the_person() {
    // s646: the real dispatcher's turn ended «Подтверждаешь отправку…? Если да, дай код согласия.»; read as
    // nothing, it was neither pressed nor shown, and the next task news woke it over the person's wait.
    use crate::doors::Door;
    let turn = include_str!("../../asks/answers/s646-consent.md");
    let mut w = World::new(scratch());
    let rx = watcher(&mut w);
    let d = dispatcher(&mut w, true);
    task_reports(&mut w, d);
    let voice = latest_voice(&w);
    says(&mut w, &voice, turn);
    assert_eq!(pressed(&w), 1, "read as a question: {:?}", told(&w));
    let line = told(&w).last().unwrap().clone();
    assert!(line.contains("Подтверждаешь отправку Марине") && line.contains("отправка от его имени в почту, мессенджер"), "{line}");
    // It keeps the consent the person's and asks again, on «вы» this time: the person sees it, the work waits.
    let again = "Черновик и снимки выше.\n\nПодтверждаете отправку Марине этого текста и трёх снимков? Если да, дайте код согласия.";
    says(&mut w, &voice, again);
    assert_eq!(pressed(&w), 1, "never pressed twice");
    assert_eq!(notices(&rx, d).last(), Some(&NoticeKind::Asks));
    assert!(w.hub.sessions[&d].info.waits_for_user());
    let client = w.client.clone().behind(Door::Full);
    let Message::Decisions { decisions } = w.ask_as(&client, Request::Decisions) else { panic!() };
    assert!(decisions.iter().any(|x| x.id == d && x.text.contains("Подтверждаете отправку Марине")), "{decisions:?}");
    let before = told(&w).len();
    task_reports(&mut w, d);
    assert!(told(&w).len() > before, "unrelated task news reached the dispatcher");
    assert!(told(&w).last().unwrap().contains("Подтверждаете отправку Марине"));
    says(&mut w, &voice, "Проверила вторую задачу.");
    assert!(w.hub.sessions[&d].info.waits_for_user());
    // The person's own word answers it.
    assert_eq!(w.ask(Request::say(d, "Да. Код согласия: OK-4821.")), Message::Ok);
    assert!(!w.hub.sessions[&d].info.waits_for_user());
}

#[test]
fn restart_reconciles_an_interrupted_updates_turn_once() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, true);
    task_reports(&mut w, d);
    assert!(w.hub.sessions[&d].round.handling_updates);
    // Simulate the durable promise arriving before the Working state write.
    let info = w.hub.sessions[&d].info.clone();
    w.hub.store.save(&nova_agent::wire::SessionInfo { state: nova_agent::wire::State::Idle, ..info }, false);
    let mut w = w.restart();
    w.later(crate::hub::updates::GAP);
    let updates = told(&w);
    assert_eq!(updates.len(), 1, "{updates:?}");
    assert!(updates[0].contains(crate::words::autopilot::interrupted_updates()));
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Сверила состояние задачи.");
    let mut w = w.restart();
    w.later(crate::hub::updates::GAP);
    assert!(told(&w).is_empty());
}

#[test]
fn a_lost_dispatcher_card_survives_restart_while_independent_updates_run() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, true);
    task_reports(&mut w, d);
    w.agent(crate::hub::world::approval("personal-card"));
    assert!(w.hub.sessions[&d].info.waits_for_user());
    let mut w = w.restart();
    assert!(w.hub.sessions[&d].info.waits_for_user(), "the stopped CLI's card leaves a visible wait");
    task_reports(&mut w, d);
    assert!(!told(&w).is_empty(), "the independent task was heard");
    assert!(w.hub.sessions[&d].info.waits_for_user());
    let voice = latest_voice(&w);
    says(&mut w, &voice, "Вторая задача завершена.");
    assert_eq!(w.ask(Request::say(d, "Пропусти действие с подтверждением")), Message::Ok);
    assert!(!w.hub.sessions[&d].info.waits_for_user());
}

#[test]
fn an_explicit_stop_does_not_resume_the_interrupted_turn_after_restart() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, true);
    task_reports(&mut w, d);
    assert!(w.hub.sessions[&d].round.handling_updates);
    w.fakes.lock().unwrap().stuck = true;
    assert_eq!(w.ask(Request::Interrupt { id: d }), Message::Ok);
    assert_eq!(w.hub.sessions[&d].info.state, nova_agent::wire::State::Asleep);
    let mut w = w.restart();
    w.later(crate::hub::updates::GAP);
    assert!(told(&w).is_empty(), "restart must not undo an explicit stop");
}
