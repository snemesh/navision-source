// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The class of #1124/#1125: for every way a subtask's work ends, its
//! parent hears exactly one line of that end. A new way to end goes here.

use crate::{
    doors::Door,
    hub::{updates::GAP, world::World},
    journal::tests::scratch,
    server::Client,
};
use nova_agent::{
    wire::{Message, Request, Role},
    Autonomy, Event, Provider,
};

/// The pid of the parent's agent, which its tools descend from.
const PARENT_PID: u32 = 5151;

/// A chat at work, its agent's tools by the tasks' door.
fn chat(w: &mut World) -> (u64, Client) {
    w.fakes.lock().unwrap().pid = Some(PARENT_PID);
    let id = w.create();
    assert_eq!(w.ask(Request::say(id, "добавь экспорт в CSV")), Message::Ok);
    w.fakes.lock().unwrap().pid = None;
    (id, w.client.clone().behind(Door::Task).with_chain(vec![PARENT_PID + 1, PARENT_PID, 1]))
}

fn subtask(parent: u64, task: &str, profile: Option<&str>) -> Request {
    let profile = profile.map(String::from);
    Request::Subtask { parent, task: task.into(), provider: Some(Provider::CODEX), profile, model: None, cwd: None, plan: true, key: None, closes: false }
}

fn created(m: Message) -> u64 {
    match m {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

/// The lines about task `task` its parent's agent was told, over all its messages of updates.
fn lines_of(w: &World, task: u64) -> Vec<String> {
    let head = format!("Задача {task} ");
    let told = w.fakes.lock().unwrap().said.clone();
    let messages = told.iter().filter(|s| s.starts_with(nova_agent::words::updates()));
    messages.flat_map(|s| s.lines().map(String::from).collect::<Vec<_>>()).filter(|l| l.starts_with(&head)).collect()
}

/// The parent's turn is over (its first agent), and time goes on.
fn parent_rests(w: &mut World) {
    let parent = w.fakes.lock().unwrap().voices[0].clone();
    parent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
}

/// Time goes on long enough for any line to be told, and more.
fn wait(w: &mut World) {
    for _ in 0..3 {
        w.later(GAP);
    }
}

/// A chat started subtask `s` (in «План», told at once) and rests.
fn started(w: &mut World) -> (u64, u64) {
    let (c, door) = chat(w);
    let s = created(w.ask_as(&door, subtask(c, "Сделай ревью экспорта", None)));
    parent_rests(w);
    (c, s)
}

fn one(w: &World, s: u64, says: &str) {
    let lines = lines_of(w, s);
    assert_eq!(lines.len(), 1, "exactly one line of its end: {lines:?}");
    assert!(lines[0].contains(says), "«{says}» in {lines:?}");
}

#[test]
fn a_finished_subtask_is_told_once() {
    let mut w = World::new(scratch());
    let (_, s) = started(&mut w);
    w.agent(Event::Text { id: "t".into(), delta: "Замечаний нет.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    wait(&mut w);
    one(&w, s, "Замечаний нет.");
}

#[test]
fn a_failed_subtask_is_told_once() {
    let mut w = World::new(scratch());
    let (_, s) = started(&mut w);
    w.agent(Event::TurnFinished { ok: false, error: Some("лимит подписки".into()) });
    wait(&mut w);
    one(&w, s, "лимит подписки");
}

#[test]
fn a_subtask_whose_agent_fell_is_told_once() {
    let mut w = World::new(scratch());
    let (_, s) = started(&mut w);
    w.agent(Event::Exited { code: Some(1) });
    wait(&mut w);
    one(&w, s, "Задача");
}

#[test]
fn a_subtask_whose_agent_left_mid_turn_is_told_once() {
    // A CLI that ends with code 0 in the middle of its turn: no crash, but no end of the turn either.
    let mut w = World::new(scratch());
    let (_, s) = started(&mut w);
    w.agent(Event::Exited { code: Some(0) });
    wait(&mut w);
    one(&w, s, "Задача");
}

#[test]
fn a_subtask_whose_profile_is_not_read_is_told_once() {
    let mut w = World::new(scratch());
    let (c, door) = chat(&mut w);
    let s = created(w.ask_as(&door, subtask(c, "Найди баги", Some("Нет такого"))));
    parent_rests(&mut w);
    // The profile's thread answers: no such profile, the turn ends before the agent starts.
    w.resolved();
    wait(&mut w);
    one(&w, s, "Нет такого");
}

#[test]
fn a_subtask_cut_by_the_services_restart_is_told_once() {
    let mut w = World::new(scratch());
    let (c, door) = chat(&mut w);
    let s = created(w.ask_as(&door, subtask(c, "Сделай ревью экспорта", None)));
    parent_rests(&mut w);
    // The service restarts while the subtask works.
    let mut w = w.restart();
    wait(&mut w);
    one(&w, s, "перезапуск");
    // Kept as told: the next start tells nothing again.
    let mut w = w.restart();
    wait(&mut w);
    assert!(lines_of(&w, s).is_empty(), "{:?}", lines_of(&w, s));
}

#[test]
fn the_dispatchers_task_cut_by_the_services_restart_is_told() {
    // #1125, as found: a dispatcher's task at work, the service restarts, the dispatcher waits.
    let mut w = World::new(scratch());
    let dispatcher = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
    let d = created(w.ask(dispatcher));
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (provider, autonomy, role) = (Provider::CLAUDE, Autonomy::Auto, Role::Chat);
    let task = Request::Create { provider, cwd, model: None, autonomy, profile: None, role, parent: Some(d) };
    let t = created(w.ask(task));
    assert_eq!(w.ask(Request::say(t, "прогони тесты")), Message::Ok);
    let mut w = w.restart();
    w.ask(Request::Attach { id: d, after: 0 });
    wait(&mut w);
    one(&w, t, "перезапуск");
}

#[test]
fn a_subtask_archived_at_work_is_told_once() {
    let mut w = World::new(scratch());
    let (_, s) = started(&mut w);
    assert_eq!(w.ask(Request::CloseTree { id: s, with_work: true }), Message::Ok);
    wait(&mut w);
    one(&w, s, "архив");
}

#[test]
fn a_finished_subtask_archived_before_its_parent_heard_it_is_still_told() {
    let mut w = World::new(scratch());
    let (c, door) = chat(&mut w);
    let s = created(w.ask_as(&door, subtask(c, "Сделай ревью экспорта", None)));
    w.agent(Event::Text { id: "t".into(), delta: "Замечаний два.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    // The parent works still; the user archives the finished subtask meanwhile.
    assert_eq!(w.ask(Request::CloseTree { id: s, with_work: true }), Message::Ok);
    parent_rests(&mut w);
    wait(&mut w);
    one(&w, s, "Замечаний два.");
}

#[test]
fn a_finished_subtask_archived_before_a_restart_is_still_told_after_it() {
    let mut w = World::new(scratch());
    let (c, door) = chat(&mut w);
    let s = created(w.ask_as(&door, subtask(c, "Сделай ревью экспорта", None)));
    w.agent(Event::Text { id: "t".into(), delta: "Замечаний два.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    assert_eq!(w.ask(Request::CloseTree { id: s, with_work: true }), Message::Ok);
    let mut w = w.restart();
    wait(&mut w);
    one(&w, s, "Замечаний два.");
}

#[test]
fn a_subtask_stopped_by_the_user_tells_nothing() {
    // The user's «Стоп» is the user's: the parent is not woken (subtasks.md §7), nor told twice later.
    let mut w = World::new(scratch());
    let (_, s) = started(&mut w);
    assert_eq!(w.ask(Request::Interrupt { id: s }), Message::Ok);
    w.agent(Event::TurnFinished { ok: false, error: Some("interrupted".into()) });
    wait(&mut w);
    assert!(lines_of(&w, s).is_empty(), "{:?}", lines_of(&w, s));
}

#[test]
fn a_subtask_told_again_is_told_once_per_turn() {
    let mut w = World::new(scratch());
    let (c, door) = chat(&mut w);
    let s = created(w.ask_as(&door, subtask(c, "Сделай ревью экспорта", None)));
    w.agent(Event::TurnFinished { ok: true, error: None });
    parent_rests(&mut w);
    wait(&mut w);
    assert_eq!(lines_of(&w, s).len(), 1);
    // The parent tells it more (in its next turn): its next end is one line more.
    assert_eq!(w.ask(Request::say(c, "проверь ревью")), Message::Ok);
    assert_eq!(w.ask_as(&door, Request::say(s, "Проверь ещё импорт")), Message::Ok);
    w.agent(Event::TurnFinished { ok: true, error: None });
    parent_rests(&mut w);
    wait(&mut w);
    assert_eq!(lines_of(&w, s).len(), 2, "{:?}", lines_of(&w, s));
}

#[test]
fn a_subtask_archived_at_work_with_its_own_subtask_is_told_once() {
    // The archive goes down the tree (`hub/archive/tree.rs`): the grandchild's line dies with its parent,
    // the chat hears of its subtask once.
    let mut w = World::new(scratch());
    let (c, s) = started(&mut w);
    let g = created(w.ask(subtask(s, "Ревью ревью", None)));
    assert_eq!(w.ask(Request::CloseTree { id: s, with_work: true }), Message::Ok);
    let left: Vec<u64> = w.hub.list().into_iter().map(|i| i.id).collect();
    assert!(left.contains(&c) && !left.contains(&s) && !left.contains(&g), "{left:?}");
    wait(&mut w);
    one(&w, s, "архив");
    assert!(lines_of(&w, g).is_empty(), "{:?}", lines_of(&w, g));
}
