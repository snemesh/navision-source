// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use crate::{hub::world::World, journal::tests::scratch};
use nova_agent::{at_work::Why, projects::{MemoryStore, Project}, Control, Event};
use std::sync::Arc;

/// The wall clock of these worlds (Unix ms): snoozes are set ahead of it.
const T0: i64 = 1_800_000_000_000;
const HOUR: i64 = 3_600_000;

fn world() -> World {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let start = w.now;
    w.hub.set_snooze_clock(Arc::new(move |now| T0 + now.duration_since(start).as_millis() as i64));
    w
}
fn project(w: &mut World, name: &str) -> String {
    let folder = w.dir.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let project = Box::new(Project { name: name.into(), folders: vec![folder.to_string_lossy().into()], ..Project::default() });
    let Message::Project { project } = w.ask(Request::SaveProject { project }) else { panic!("saved") };
    project.id
}
fn dispatcher(w: &mut World, project: &str) -> u64 {
    if let Some(s) = w.hub.phone_overview(&[project.into()]).into_iter().flat_map(|p| p.sessions).find(|s| s.dispatcher) { return s.id; }
    let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some(project.into()) })
        else { panic!("a dispatcher") };
    id
}
fn task(w: &mut World, project: &str) -> u64 {
    let id = w.create();
    assert_eq!(w.ask(Request::JoinProject { id, project: project.into() }), Message::Ok);
    id
}
fn info(w: &World, id: u64) -> SessionInfo { w.hub.list().into_iter().find(|i| i.id == id).expect("an open session") }
fn act(w: &mut World, project: &str, id: u64, act: TaskAct) -> Message {
    let (client, now) = (w.client.clone(), w.now);
    w.ask_with(|hub, reply| hub.phone_task(&client, project, id, act, reply, now))
}

#[test]
fn the_phone_switches_only_a_projects_dispatcher_from_the_mode_in_force_and_crossing_auto_starts_its_agent_again() {
    let mut w = world();
    let (p, q) = (project(&mut w, "A"), project(&mut w, "B"));
    let (d, other, t) = (dispatcher(&mut w, &p), dispatcher(&mut w, &q), task(&mut w, &p));
    let (mode, offered) = w.hub.phone_mode_of(&p, d).expect("the project's dispatcher");
    assert_eq!((mode, offered), (Autonomy::Auto, Autonomy::MENU.to_vec()), "Claude offers every mode, in the window's order");
    assert_eq!(w.hub.phone_mode_of(&p, t), None, "a task has no dispatcher's mode");
    assert_eq!(w.hub.phone_mode_of(&p, other), None, "another project's dispatcher");
    assert_eq!(w.hub.phone_mode(&p, other, Autonomy::Auto, Autonomy::Ask), Err(ModeRefused::Scope));
    assert_eq!(w.hub.phone_mode(&p, t, Autonomy::Ask, Autonomy::Auto), Err(ModeRefused::Scope));
    // Its agent runs with hands of its own; the phone takes them away: no live switch, a fresh start eyes only.
    w.ask(Request::say(d, "привет"));
    w.agent(Event::TurnFinished { ok: true, error: None });
    let (starts, controls) = { let f = w.fakes.lock().unwrap(); (f.configs.len(), f.controls.len()) };
    assert_eq!(w.hub.phone_mode(&p, d, Autonomy::Auto, Autonomy::Ask), Ok(()));
    assert_eq!(w.fakes.lock().unwrap().controls.len(), controls, "across «Без вопросов» nothing is switched as it runs");
    assert_eq!(info(&w, d).autonomy, Autonomy::Ask);
    w.ask(Request::say(d, "ещё"));
    let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
    assert_eq!((w.fakes.lock().unwrap().configs.len(), config.autonomy, config.read_only), (starts + 1, Autonomy::Ask, true), "started again");
    w.agent(Event::TurnFinished { ok: true, error: None });
    // A stale «from» changes nothing; within eyes only the running CLI switches.
    assert_eq!(w.hub.phone_mode(&p, d, Autonomy::Auto, Autonomy::Plan), Err(ModeRefused::Stale));
    assert_eq!(info(&w, d).autonomy, Autonomy::Ask);
    assert_eq!(w.hub.phone_mode(&p, d, Autonomy::Ask, Autonomy::Plan), Ok(()));
    assert_eq!(w.fakes.lock().unwrap().controls.last(), Some(&Control::Mode(Autonomy::Plan)), "switched as it runs");
    // Kept by the service: a restart reads it back.
    let w = w.restart();
    assert_eq!(info(&w, d).autonomy, Autonomy::Plan);
}

#[test]
fn task_actions_reach_only_the_projects_tasks_and_an_archive_of_work_asks_first() {
    let mut w = world();
    let (p, q) = (project(&mut w, "A"), project(&mut w, "B"));
    let (d, t, foreign) = (dispatcher(&mut w, &p), task(&mut w, &p), task(&mut w, &q));
    assert!(w.hub.phone_task_of(&p, t) && !w.hub.phone_task_of(&p, foreign) && !w.hub.phone_task_of(&p, d));
    for (id, what) in [(foreign, "another project's task"), (d, "a dispatcher")] {
        assert!(matches!(act(&mut w, &p, id, TaskAct::Rename { title: "x".into() }), Message::Error { .. }), "{what}");
        assert!(matches!(act(&mut w, &p, id, TaskAct::Archive { with_work: true }), Message::Error { .. }), "{what}");
    }
    assert!(w.hub.sessions.contains_key(&foreign) && info(&w, foreign).title != "x");
    assert_eq!(act(&mut w, &p, t, TaskAct::Rename { title: "  Сборка   релиза ".into() }), Message::Ok);
    assert_eq!(info(&w, t).title, "Сборка релиза", "named as the window names it");
    assert_eq!(act(&mut w, &p, t, TaskAct::Snooze { until: Some(T0 + 3 * HOUR) }), Message::Ok);
    let rows = w.hub.phone_rows(&w.client, &p).unwrap();
    assert!(rows.iter().any(|(r, s)| r.id == t && *s == Some(T0 + 3 * HOUR)), "the list says until when: {rows:?}");
    assert_eq!(act(&mut w, &p, t, TaskAct::Snooze { until: None }), Message::Ok);
    assert_eq!(info(&w, t).snoozed, None);
    // «Стоп» ends the running turn (the CLI says when); an archive of work only says who works.
    w.ask(Request::say(t, "собери"));
    assert_eq!(act(&mut w, &p, t, TaskAct::Stop), Message::Ok);
    w.agent(Event::TurnFinished { ok: false, error: None });
    w.ask(Request::say(t, "работай"));
    let (going, working) = w.hub.phone_at_work(t).expect("its turn");
    assert_eq!((going, working.iter().map(|x| (x.id, x.why)).collect::<Vec<_>>()), (1, vec![(t, Why::Turn)]));
    let Message::AtWork { id, going, working } = act(&mut w, &p, t, TaskAct::Archive { with_work: false }) else { panic!("asked first") };
    assert_eq!((id, going, working.len()), (t, 1, 1));
    assert!(w.hub.sessions.contains_key(&t), "nothing went");
    assert!(matches!(act(&mut w, &p, t, TaskAct::Archive { with_work: true }), Message::Ok | Message::Kept { .. }));
    assert!(!w.hub.sessions.contains_key(&t), "archived with its work");
    // The archive shows a project its own tasks only, and «Вернуть» brings one back — not into another project.
    let (tx, rx) = std::sync::mpsc::channel();
    w.hub.phone_closed(tx);
    let closed = rx.recv_timeout(std::time::Duration::from_secs(60)).unwrap();
    assert!(w.hub.phone_archived(&p, closed.clone()).iter().any(|(i, _)| i.id == t));
    assert!(!w.hub.phone_archived(&q, closed.clone()).iter().any(|(i, _)| i.id == t), "another project's archive");
    let (archived, _) = closed.into_iter().find(|(i, _)| i.id == t).unwrap();
    let (client, now) = (w.client.clone(), w.now);
    let q2 = q.clone();
    assert!(matches!(w.ask_with(|hub, reply| hub.phone_restore(&client, &q2, &archived, reply, now)), Message::Error { .. }));
    assert!(!w.hub.sessions.contains_key(&t));
    assert_eq!(w.ask_with(|hub, reply| hub.phone_restore(&client, &p, &archived, reply, now)), Message::Ok);
    assert!(w.hub.phone_task_of(&p, t), "open again in its project");
    assert!(!w.hub.phone_restorable(&p, &archived), "an open task is not brought back twice");
}

/// A task's voice from the phone (docs/phone/b2-companion.md): the window's companion, for a task of the project only,
/// the same one asked again, of its task's project (so `Talk` takes it), and in none of the phone's lists. Before, a
/// «Голос · …» the window had made showed on the phone as an ordinary session of the project.
#[test]
fn the_phone_makes_a_tasks_voice_once_for_a_task_of_the_project_only_and_lists_no_voice() {
    use nova_phone::ErrorCode;
    let mut w = world();
    let (p, q) = (project(&mut w, "A"), project(&mut w, "B"));
    let (d, t, foreign) = (dispatcher(&mut w, &p), task(&mut w, &p), task(&mut w, &q));
    let voice = w.hub.phone_companion(&p, t).expect("a task's voice");
    assert_eq!(w.hub.phone_companion(&p, t), Ok(voice), "made on first use, then the same");
    let Message::Created { id } = w.ask(Request::Companion { of: t }) else { panic!("the window's voice") };
    assert_eq!(id, voice, "the window talks with the same voice");
    let made = &w.hub.sessions[&voice].info;
    assert_eq!((made.role, made.parent), (Role::Companion, Some(t)));
    assert!(w.hub.phone_member(&p, voice) && w.hub.phone_created(voice).is_some(), "of its task's project: a target `Talk` takes");
    assert_eq!(w.hub.phone_companion(&p, foreign), Err(ErrorCode::Forbidden), "another project's task");
    assert_eq!(w.hub.phone_companion(&q, t), Err(ErrorCode::Forbidden), "a task named under another project");
    assert_eq!(w.hub.phone_companion(&p, 999), Err(ErrorCode::Forbidden), "no such session");
    assert_eq!(w.hub.phone_companion(&p, d), Err(ErrorCode::InvalidRequest), "a dispatcher is talked to itself");
    assert_eq!(w.hub.phone_companion(&p, voice), Err(ErrorCode::InvalidRequest), "a voice has no voice");
    assert!(w.hub.companion_of(foreign).is_none() && w.hub.companion_of(d).is_none(), "nothing made for a refused one");
    // Overview and Targets (both `phone_overview`), Tasks and TaskList: the task and its dispatcher, never its voice.
    let listed: Vec<u64> = w.hub.phone_overview(std::slice::from_ref(&p)).into_iter().flat_map(|p| p.sessions).map(|s| s.id).collect();
    assert!(listed.contains(&t) && listed.contains(&d), "{listed:?}");
    assert!(!listed.contains(&voice), "the voice is in no overview: {listed:?}");
    let rows = w.hub.phone_rows(&w.client, &p).unwrap();
    assert!(rows.iter().any(|(r, _)| r.id == t) && !rows.iter().any(|(r, _)| r.id == voice), "{rows:?}");
}
