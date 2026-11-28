// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::{
    doors::Door,
    hub::{rounds::FALLBACK, updates::GAP, world::World},
    journal::tests::scratch,
};
use nova_agent::{
    ledger::{Change, Entry, Status},
    projects::{MemoryStore, Project},
    wire::{Message, Request, Role},
    Autonomy, Event, Provider,
};
use std::sync::mpsc::Sender;

/// A world with project «Веб» over a folder of its own, and its dispatcher.
fn project() -> (World, u64, String) {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let dir = w.dir.join("web");
    std::fs::create_dir_all(&dir).unwrap();
    let folder = dir.to_string_lossy().into_owned();
    let made = Project { name: "Веб".into(), folders: vec![folder.clone()], ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(made) }) else { panic!() };
    let d = w.hub.list().into_iter().find(|i| i.role == Role::Dispatcher && i.project.as_deref() == Some(project.id.as_str())).unwrap().id;
    (w, d, folder)
}

/// A session in `cwd` under `parent` (none: the user's own chat), told `text`, and its agent.
fn session(w: &mut World, cwd: &str, parent: Option<u64>, text: &str) -> (u64, Sender<Event>) {
    let (provider, autonomy) = (Provider::CLAUDE, Autonomy::Auto);
    let create = Request::Create { provider, cwd: cwd.into(), model: None, autonomy, profile: None, role: Role::Chat, parent };
    let Message::Created { id } = w.ask(create) else { panic!() };
    (id, tell(w, id, text))
}

/// Session `id` told `text`, and its agent: the one already up, else the one this started.
fn tell(w: &mut World, id: u64, text: &str) -> Sender<Event> {
    let before = w.fakes.lock().unwrap().voices.len();
    assert_eq!(w.ask(Request::say(id, text)), Message::Ok);
    let fakes = w.fakes.lock().unwrap();
    let var = (nova_agent::wire::TASK_VAR.to_string(), id.to_string());
    if let Some(index) = fakes.configs.iter().rposition(|c| c.env.contains(&var)) {
        return fakes.voices[index].clone();
    }
    // Its own agent: the dispatcher may be woken by the same message and start after it.
    let started = fakes.voices.get(before).cloned();
    started.unwrap_or_else(|| fakes.speak.clone().unwrap())
}

/// Dispatcher `d`'s agent ends the turn its updates started.
fn heard(w: &mut World, d: u64) {
    let var = (nova_agent::wire::DISPATCHER_VAR.to_string(), d.to_string());
    let voice = {
        let fakes = w.fakes.lock().unwrap();
        fakes.configs.iter().rposition(|c| c.env.contains(&var)).map(|i| fakes.voices[i].clone())
    };
    if let Some(voice) = voice {
        voice.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
    }
}

fn ends(w: &mut World, agent: &Sender<Event>, text: &str) {
    agent.send(Event::Text { id: format!("t{}", text.len()), delta: text.into() }).unwrap();
    w.next();
    agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
}

/// What the dispatchers' agents were told by the service.
fn told(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
}

fn goal(text: &str, done_when: &str) -> Change {
    Change { goal: Some(text.into()), done_when: Some(done_when.into()), ..Change::default() }
}

fn ledger(w: &mut World) -> Vec<Entry> {
    let client = w.client.clone().behind(Door::Dispatcher);
    let Message::Ledger { entries } = w.ask_as(&client, Request::Ledger) else { panic!() };
    entries
}

fn write(w: &mut World, id: u64, change: Change) -> Message {
    let client = w.client.clone().behind(Door::Dispatcher);
    w.ask_as(&client, Request::Goal { id, change })
}

/// The user's own chat in the project is new work its dispatcher hears of,
/// and writes the goal of; a subtask is its task's, not the dispatcher's.
#[test]
fn new_work_in_the_project_is_told_to_its_dispatcher_until_it_has_a_goal() {
    let (mut w, d, folder) = project();
    let (chat, _) = session(&mut w, &folder, None, "Почини обрыв озвучки в разговоре");
    w.later(GAP);
    let heard = told(&w).join("\n");
    assert!(heard.contains(&format!("Задача {chat}")) && heard.contains("новая работа в проекте, цели в журнале нет"), "{heard}");
    assert!(heard.contains("Почини обрыв озвучки"), "its first words: {heard}");
    assert_eq!(w.hub.ledger_of(chat), Some(d));
    let entries = ledger(&mut w);
    assert_eq!(entries.iter().map(|e| (e.id, e.yours, e.goal.is_none(), e.moved)).collect::<Vec<_>>(), [(chat, false, true, true)]);
    assert_eq!(write(&mut w, chat, goal("Голос не обрывается посреди фразы", "Повтор сценария 13.11 без обрыва")), Message::Ok);
    let entry = &ledger(&mut w)[0];
    let written = entry.goal.as_ref().unwrap();
    assert_eq!((written.goal.as_str(), written.status, entry.moved), ("Голос не обрывается посреди фразы", Status::Open, false));
    // A subtask is its task's to judge.
    let (task, _) = session(&mut w, &folder, Some(d), "задача");
    let cwd = w.hub.list().into_iter().find(|i| i.id == task).unwrap().cwd;
    let (task_words, cwd) = ("проверь".to_string(), Some(cwd));
    let sub = Request::Subtask { parent: task, task: task_words, provider: None, profile: None, model: None, cwd, plan: true, key: None, closes: false };
    let Message::Created { id: sub } = w.ask(sub) else { panic!() };
    assert_eq!(w.hub.ledger_of(sub), None);
    assert!(matches!(write(&mut w, sub, goal("x", "y")), Message::Error { message } if message.contains("not in your ledger")));
    assert!(matches!(write(&mut w, task, Change::default()), Message::Error { message } if message.contains("nothing to write")));
    let tasks_door = w.client.clone().behind(Door::Task);
    assert!(matches!(w.ask_as(&tasks_door, Request::Goal { id: task, change: goal("x", "y") }), Message::Error { .. }));
}

/// A task's turn end tells the dispatcher the goal to judge it by; a task
/// with none is marked so.
#[test]
fn a_finished_task_is_told_with_the_goal_to_judge_it_by() {
    let (mut w, d, folder) = project();
    let (task, agent) = session(&mut w, &folder, Some(d), "Сделай быстрый голос");
    assert_eq!(write(&mut w, task, goal("Живая реплика, пока думает большая модель", "Реплика звучит до ответа, проверено на стенде")), Message::Ok);
    ends(&mut w, &agent, "Готово: PR #1571 влит.");
    w.later(GAP);
    let line = told(&w).pop().unwrap();
    assert!(line.contains("закончила, ответ: «Готово: PR #1571 влит.»"), "{line}");
    assert!(line.contains("цель по журналу: «Живая реплика, пока думает большая модель», достигнута, когда: «Реплика звучит до ответа"), "{line}");
    heard(&mut w, d);
    // Reached: its lines carry the goal no more.
    let reached = Change { status: Some(Status::Reached), note: Some("стенд: реплика до ответа".into()), ..Change::default() };
    assert_eq!(write(&mut w, task, reached), Message::Ok);
    let (bare, agent) = session(&mut w, &folder, Some(d), "без цели");
    ends(&mut w, &agent, "Сделано.");
    w.later(GAP);
    let line = told(&w).pop().unwrap();
    assert!(line.contains(&format!("Задача {bare}")) && line.ends_with("цели в журнале нет"), "{line}");
    assert!(!line.contains(&format!("Задача {task}")), "{line}");
}

/// The user's chat that rests is judged at a round, once per move of its
/// work: left unjudged, it is not told round after round.
#[test]
fn a_round_tells_moved_work_once_until_it_moves_again() {
    let (mut w, d, folder) = project();
    let (chat, agent) = session(&mut w, &folder, None, "Разбери очередь CI");
    assert_eq!(write(&mut w, chat, goal("Очередь CI не стоит часами", "Пачка проходит за 30 минут")), Message::Ok);
    ends(&mut w, &agent, "Нашла причину: раннер спал.");
    heard(&mut w, d);
    w.later(GAP);
    let before = told(&w).len();
    let due = w.hub.sessions[&d].round.due().expect("a round is asked for");
    assert!(due <= w.now + FALLBACK, "within the fallback, not a poll");
    w.later(FALLBACK);
    let round = told(&w)[before..].join("\n");
    assert!(round.contains(&format!("Задача {chat}")) && round.contains("итог по цели ещё не отмечен"), "{round}");
    assert!(round.contains("цель по журналу: «Очередь CI не стоит часами»"), "{round}");
    // Unjudged and unmoved: the next rounds are not about it.
    assert!(w.hub.to_judge(d).is_empty(), "told once for this move");
    // It moves again: told again.
    heard(&mut w, d);
    let agent = tell(&mut w, chat, "продолжай");
    ends(&mut w, &agent, "Починила второй раннер.");
    assert_eq!(w.hub.to_judge(d), [chat]);
    // Judged: nothing to tell until it moves.
    assert_eq!(write(&mut w, chat, Change { status: Some(Status::Reached), ..Change::default() }), Message::Ok);
    assert!(w.hub.to_judge(d).is_empty());
    let (_, settled) = (w.now, w.hub.sessions[&d].round.due());
    let agent = tell(&mut w, chat, "спасибо");
    ends(&mut w, &agent, "Пожалуйста.");
    assert!(w.hub.to_judge(d).is_empty(), "a reached goal is not judged again");
    assert_eq!(w.hub.sessions[&d].round.due(), settled, "nor asks for a round");
}

/// The entry is kept with its session: over a restart of the service.
#[test]
fn the_ledger_outlives_a_restart() {
    let (mut w, d, folder) = project();
    let (task, _) = session(&mut w, &folder, Some(d), "x");
    assert_eq!(write(&mut w, task, goal("Цель", "Признак")), Message::Ok);
    let mut w = w.restart();
    let info = w.hub.list().into_iter().find(|i| i.id == task).unwrap();
    assert_eq!(info.goal.map(|g| (g.goal, g.done_when)), Some(("Цель".into(), "Признак".into())));
    let Message::Brief { brief } = w.ask(Request::Brief { id: task }) else { panic!() };
    assert!(brief.goal.is_some(), "task_status reads it with the brief");
}

#[test]
fn foreign_profiles_hide_goal_criteria_notes_and_update_marks() {
    for (dispatcher_profile, chat_profile) in [(None, Some("local")), (Some("local"), None), (Some("a"), Some("b"))] {
        let (mut w, d, folder) = project();
        let (chat, _) = session(&mut w, &folder, None, "private request");
        let mut change = goal("private goal", "private acceptance");
        change.note = Some("private decision".into());
        assert_eq!(write(&mut w, chat, change), Message::Ok);
        w.hub.sessions.get_mut(&d).unwrap().info.profile = dispatcher_profile.map(String::from);
        w.hub.sessions.get_mut(&chat).unwrap().info.profile = chat_profile.map(String::from);
        let entry = &ledger(&mut w)[0];
        assert!(entry.title.is_empty() && entry.goal.is_none() && entry.words_hidden, "{entry:?}");
        let Message::Ledger { entries: full } = w.ask(Request::Ledger) else { panic!() };
        assert_eq!(full[0].goal.as_ref().unwrap().goal, "private goal", "the user's UI retains its own complete ledger");
        let me = &w.hub.sessions[&d].info;
        let hidden = super::super::door::seen_by(w.hub.sessions[&chat].info.clone(), me, false).unwrap();
        assert!(hidden.title.is_empty() && hidden.goal.is_none(), "List must filter the whole entry");
        let marked = w.hub.with_goal(d, chat, "metadata".into());
        assert_eq!(marked, "metadata");
        let line = w.hub.line_for(d, &w.hub.sessions[&chat]);
        assert!(!line.contains("private"), "{line}");
        // Metadata-only visibility does not change the full user's entry.
        assert_eq!(w.hub.sessions[&chat].info.goal.as_ref().unwrap().notes[0].text, "private decision");
    }
}

#[test]
fn a_dispatchers_own_task_keeps_its_goal_across_profiles() {
    let (mut w, d, folder) = project();
    let (task, _) = session(&mut w, &folder, Some(d), "own work");
    assert_eq!(write(&mut w, task, goal("own goal", "own acceptance")), Message::Ok);
    w.hub.sessions.get_mut(&task).unwrap().info.profile = Some("other".into());
    assert_eq!(ledger(&mut w)[0].goal.as_ref().unwrap().goal, "own goal");
    let visible = super::super::door::seen_by(w.hub.sessions[&task].info.clone(), &w.hub.sessions[&d].info, true).unwrap();
    assert!(visible.goal.is_some());
}

#[test]
fn a_new_request_after_acceptance_is_judged_once_and_keeps_the_old_decision() {
    let (mut w, d, folder) = project();
    let (chat, agent) = session(&mut w, &folder, None, "Почини поиск");
    assert_eq!(write(&mut w, chat, goal("Поиск работает", "Сценарий поиска прошёл")), Message::Ok);
    ends(&mut w, &agent, "Поиск исправлен.");
    heard(&mut w, d);
    assert_eq!(write(&mut w, chat, Change { status: Some(Status::Reached), note: Some("проверено".into()), ..Change::default() }), Message::Ok);
    let agent = tell(&mut w, chat, "Спасибо!");
    ends(&mut w, &agent, "Пожалуйста.");
    assert!(w.hub.to_judge(d).is_empty());
    let agent = tell(&mut w, chat, "Спасибо, теперь исправь экспорт результатов");
    ends(&mut w, &agent, "Экспорт исправлен.");
    assert_eq!(w.hub.to_judge(d), [chat], "new work must not inherit a settled acceptance: {:?}", w.hub.sessions[&chat].info);
    let line = w.hub.line_for(d, &w.hub.sessions[&chat]);
    assert!(line.contains("новое сообщение после приёмки"), "{line}");
    w.hub.judging_told(d, &[chat]);
    assert!(w.hub.to_judge(d).is_empty(), "one notification per new input");
    let due = w.hub.sessions[&d].round.due();
    let agent = tell(&mut w, chat, "Спасибо!");
    ends(&mut w, &agent, "Пожалуйста.");
    assert!(w.hub.to_judge(d).is_empty(), "thanks does not repeat an already reported pending request");
    assert_eq!(w.hub.sessions[&d].round.due(), due);
    // The marker is session metadata and survives a service restart. The
    // test project's memory store, like the daemon's file, is supplied again.
    let projects = w.hub.projects().unwrap();
    let mut w = w.restart();
    w.hub.set_projects(Box::new(MemoryStore::with(nova_agent::projects::Catalog { projects, ..Default::default() })));
    let pending = w.hub.sessions[&chat].info.goal.as_ref().unwrap();
    assert!(pending.input > pending.seen, "the unaccepted request is retained");
    assert!(w.hub.to_judge(d).is_empty(), "a previously reported request is not reported again after restart");
    assert_eq!(write(&mut w, chat, goal("Экспорт работает", "Файл открывается")), Message::Ok);
    let entry = &ledger(&mut w)[0];
    let goal = entry.goal.as_ref().unwrap();
    assert_eq!(goal.status, Status::Open);
    assert_eq!(goal.history.len(), 1);
    assert_eq!(goal.history[0].goal, "Поиск работает");
    assert_eq!(goal.history[0].status, Status::Reached);
    assert_eq!(goal.history[0].notes[0].text, "проверено");
}

#[test]
fn a_non_task_followup_can_be_acknowledged_without_reopening_the_goal() {
    let (mut w, d, folder) = project();
    let (chat, agent) = session(&mut w, &folder, None, "Почини поиск");
    assert_eq!(write(&mut w, chat, goal("Поиск работает", "Сценарий прошёл")), Message::Ok);
    ends(&mut w, &agent, "Исправлено.");
    assert_eq!(write(&mut w, chat, Change { status: Some(Status::Reached), ..Change::default() }), Message::Ok);
    assert!(matches!(write(&mut w, chat, Change {
        status: Some(Status::Open), note: Some(" ".into()), ..Change::default()
    }), Message::Error { .. }), "the server requires a reason, not just the UI");
    let agent = tell(&mut w, chat, "Очень приятно, что всё получилось");
    ends(&mut w, &agent, "Рад помочь.");
    assert_eq!(w.hub.to_judge(d), [chat]);
    // Unrecognized social input is interpreted once by the model. A note
    // acknowledges it without overwriting the accepted goal or spawning work.
    assert_eq!(write(&mut w, chat, Change { note: Some("Нового поручения нет".into()), ..Change::default() }), Message::Ok);
    assert!(w.hub.to_judge(d).is_empty());
    assert_eq!(w.hub.sessions[&chat].info.goal.as_ref().unwrap().status, Status::Reached);
}

#[test]
fn new_input_held_behind_a_handoff_mark_is_not_lost() {
    let (mut w, d, folder) = project();
    let (chat, agent) = session(&mut w, &folder, None, "Search");
    ends(&mut w, &agent, "Done.");
    assert_eq!(write(&mut w, chat, goal("Search", "Works")), Message::Ok);
    assert_eq!(write(&mut w, chat, Change { status: Some(Status::Reached), ..Change::default() }), Message::Ok);
    // A handoff journals incoming words only after its summary's mark.
    w.hub.sessions.get_mut(&chat).unwrap().after_mark = Some(Vec::new());
    let agent = tell(&mut w, chat, "Now fix export");
    let pending = w.hub.sessions[&chat].info.goal.as_ref().unwrap();
    assert!(pending.input > pending.seen);
    w.hub.sessions.get_mut(&chat).unwrap().record_waiting();
    ends(&mut w, &agent, "Export fixed.");
    assert_eq!(w.hub.to_judge(d), [chat]);
}

/// #1722: a steer into a running turn after acceptance is new input, like
/// a message said at rest — else «теперь исправь экспорт» was never judged.
#[test]
fn a_steer_after_acceptance_is_new_work_to_judge() {
    let (mut w, d, folder) = project();
    let (chat, agent) = session(&mut w, &folder, None, "Почини поиск");
    assert_eq!(write(&mut w, chat, goal("Поиск работает", "Сценарий прошёл")), Message::Ok);
    ends(&mut w, &agent, "Поиск исправлен.");
    heard(&mut w, d);
    assert_eq!(write(&mut w, chat, Change { status: Some(Status::Reached), ..Change::default() }), Message::Ok);
    let agent = tell(&mut w, chat, "Спасибо!");
    let steer = Request::Say {
        id: chat, text: "теперь исправь экспорт".into(), attachments: Vec::new(), follow: nova_agent::follow::Follow::Steer,
        aside: None, reaction: None, heard: false,
    };
    assert_eq!(w.ask(steer), Message::Ok);
    assert!(w.fakes.lock().unwrap().steered.iter().any(|s| s.contains("исправь экспорт")), "steered into the running turn");
    ends(&mut w, &agent, "Экспорт исправлен.");
    assert_eq!(w.hub.to_judge(d), [chat], "the steered request is judged: {:?}", w.hub.sessions[&chat].info.goal);
}

/// #1722: the user's chat on another model server than its dispatcher's is
/// not judged by it — its goal is hidden from it, so a round over it would
/// wake the dispatcher on every turn for nothing.
#[test]
fn a_chat_on_another_model_server_is_not_judged_by_rounds() {
    let (mut w, d, folder) = project();
    let (chat, agent) = session(&mut w, &folder, None, "private request");
    w.hub.sessions.get_mut(&chat).unwrap().info.profile = Some("local".into());
    heard(&mut w, d);
    let due = w.hub.sessions[&d].round.due();
    ends(&mut w, &agent, "private answer");
    assert!(w.hub.to_judge(d).is_empty(), "its words stay on its server");
    assert_eq!(w.hub.sessions[&d].round.due(), due, "its turn asks for no round");
}
