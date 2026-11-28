// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Quiet board delivery, replay and crash recovery.

use super::*;

#[test]
fn a_decision_survives_restart_and_rides_once_with_a_finding_without_a_listener() {
    let (mut w, d, _, project) = project();
    let catalog_path = w.dir.join("projects-for-restart.json");
    let catalog = Catalog { projects: w.hub.catalog.clone(), ..Catalog::default() };
    ProjectFileStore::at(&catalog_path).save(&catalog).unwrap();
    let state = w.dir.join("board-state");
    w.hub.set_boards(Box::new(FileStore::beside(&state)));
    let write = |kind, text: &str| Request::Board { project: Some(project.clone()), ask: Ask::Note(NoteChange {
        kind, text: text.into(), ..NoteChange::default()
    }) };
    let fy = "храним время в UTC";
    let problem = "два обработчика несовместимы";
    let (view, _) = seen(w.ask(write(Kind::Decision, fy)));
    assert_eq!(view.notes[0].note.text, fy);
    assert_eq!(w.hub.next_deadline(), None, "the visible board decision has no timer");
    assert!(w.fakes.lock().unwrap().configs.is_empty(), "no dispatcher CLI started");
    w.hub.shutdown();
    let mut w = w.restart();
    w.hub.set_projects(Box::new(ProjectFileStore::at(&catalog_path)));
    w.hub.set_boards(Box::new(FileStore::beside(&state)));
    w.later(Duration::from_secs(60));
    assert!(said(&w, fy).is_empty() && queued(&w, d).contains(fy));
    assert_eq!(w.hub.next_deadline(), None);
    assert_eq!(seen(w.ask(read(Some(project.clone())))).0.notes[0].note.text, fy);
    // The board producer can redeliver the same note ID. The queue already has it.
    w.hub.board_note_told(&project, 1);
    assert_eq!(queued(&w, d).matches(fy).count(), 1);
    // The actual actor receives the actionable note, wakes the CLI and flushes
    // its acknowledgement to disk on stop. Nothing is attached to the dispatcher.
    use std::sync::mpsc;
    let dir = w.dir.clone();
    let client = w.client.clone();
    let (spoken, speech) = mpsc::channel();
    w.fakes.lock().unwrap().said_event = Some(spoken);
    let (actor, inbox, fakes) = w.into_actor();
    let (reply, answer) = mpsc::channel();
    inbox.send(crate::actor::Msg::Request { client, req: write(Kind::Finding, problem), reply }).unwrap();
    let wait = Duration::from_secs(5);
    seen(answer.recv_timeout(wait).unwrap());
    let batch = speech.recv_timeout(wait).unwrap();
    assert_eq!(batch.matches(fy).count(), 1);
    assert!(batch.contains(problem), "{batch}");
    let (done, stopped) = mpsc::channel();
    inbox.send(crate::actor::Msg::Stop(done)).unwrap();
    stopped.recv_timeout(wait).unwrap();
    actor.join().unwrap();
    assert_eq!(fakes.lock().unwrap().said.len(), 1);
    let mut w = World::new(dir);
    w.hub.set_projects(Box::new(ProjectFileStore::at(catalog_path)));
    w.hub.set_boards(Box::new(FileStore::beside(&state)));
    w.hub.board_note_told(&project, 2);
    w.later(Duration::from_secs(60));
    assert!(said(&w, problem).is_empty() && w.hub.sessions[&d].updates.is_empty(), "the delivered finding cannot start a second turn");
    assert_eq!(w.hub.next_deadline(), None);
}

#[test]
fn a_board_write_behind_its_delivery_receipt_cannot_reuse_the_old_note_number() {
    let (mut w, d, _, project) = project();
    let store = ProjectFileStore::at(w.dir.join("restored-projects.json"));
    store.save(&Catalog { projects: w.hub.catalog.clone(), ..Catalog::default() }).unwrap();
    let write = |text: &str| Request::Board { project: Some(project.clone()), ask: Ask::Note(NoteChange {
        kind: Kind::Finding, text: text.into(), ..NoteChange::default()
    }) };
    assert_eq!(seen(w.ask(write("первая находка"))).1, "#1");
    assert_eq!(said(&w, "первая находка").len(), 1);
    // The promise writer finished; the independent board writer lost its last snapshot.
    let mut w = w.restart();
    w.hub.set_projects(Box::new(store));
    w.hub.set_boards(Box::new(nova_agent::board::store::MemoryStore::default()));
    assert!(seen(w.ask(read(Some(project.clone())))).0.notes.is_empty());
    let (view, number) = seen(w.ask(write("другая находка")));
    assert_eq!((number.as_str(), view.notes[0].note.id), ("#2", 2));
    assert_eq!(said(&w, "другая находка").len(), 1);
    assert!(w.hub.sessions[&d].updates.is_empty());
}

/// A project task receives its brief from the dispatcher and writes through
/// its own door. The initial brief does not announce a new user chat.
fn writer(w: &mut World, dispatcher: u64, folder: &str, title: &str) -> Client {
    w.fakes.lock().unwrap().pid = Some(TASK_PID);
    let id = session(w, folder, Some(dispatcher));
    let manager = tools(w);
    assert_eq!(w.ask_as(&manager, Request::say(id, title)), Message::Ok);
    w.fakes.lock().unwrap().pid = None;
    w.client.clone().behind(Door::Task).with_chain(vec![TASK_PID + 1, TASK_PID, 1])
}

fn profile(w: &mut World, id: u64, name: Option<&str>) {
    w.hub.set_routine_kinds(std::sync::Arc::new(|name| (name == "Шлюз").then_some(Provider::CLAUDE)));
    let who = Request::UseAgent { id, provider: Provider::CLAUDE, profile: name.map(String::from), model: None, login: None };
    assert_eq!(w.ask(who), Message::Ok);
    assert_eq!(w.hub.sessions[&id].info.profile.as_deref(), name);
}

#[test]
fn a_hidden_authors_title_stays_on_its_server_and_the_new_reader_can_read_the_board() {
    let (mut w, d, folder, _) = project();
    let title = "непубличное имя проекта";
    let secret = "приватная формулировка решения";
    let author = writer(&mut w, d, &folder, title);
    profile(&mut w, d, Some("Шлюз"));
    seen(w.ask_as(&author, note(Kind::Decision, secret)));
    let saved = queued(&w, d);
    assert!(saved.contains("#1") && saved.contains(nova_agent::words::board::hidden()) && !saved.contains(title) && !saved.contains(secret), "{saved}");
    profile(&mut w, d, None);
    seen(w.ask_as(&author, note(Kind::Finding, "нужна проверка")));
    let batch = said(&w, "#2").pop().unwrap();
    assert!(batch.contains(secret) && batch.contains(title) && batch.contains("нужна проверка"), "{batch}");
    assert!(w.fakes.lock().unwrap().configs.last().unwrap().endpoint.is_none());
}

#[test]
fn a_failed_multiline_board_update_is_rechecked_when_the_retry_goes_to_another_profile() {
    let (mut w, d, folder, _) = project();
    let title = "название внутренней работы";
    let secret = "текст решения\nзакрытое продолжение";
    let author = writer(&mut w, d, &folder, title);
    assert_eq!(w.ask(Request::say(d, "подготовься")), Message::Ok);
    w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
    w.fakes.lock().unwrap().stuck = true;
    seen(w.ask_as(&author, note(Kind::Decision, secret)));
    seen(w.ask_as(&author, note(Kind::Finding, "внутренняя находка")));
    assert!(said(&w, "#2").is_empty());
    // A refused send survives promises and keeps the original [string] retry format.
    let saved = queued(&w, d);
    let old: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let lines = old["untold"].as_array().unwrap();
    assert!(lines.iter().all(|line| line.is_string()) && lines.iter().any(|line| line.as_str().unwrap().contains(secret)), "{saved}");
    w.hub.sessions.get_mut(&d).unwrap().updates = serde_json::from_str(&saved).unwrap();
    w.fakes.lock().unwrap().stuck = false;
    profile(&mut w, d, Some("Шлюз"));
    while said(&w, "#2").is_empty() { w.next(); }
    let batch = said(&w, "#2").pop().unwrap();
    assert!(batch.contains("#1") && batch.contains(nova_agent::words::board::hidden()), "{batch}");
    assert!(!batch.contains(title) && !batch.contains("текст решения") && !batch.contains("закрытое продолжение") && !batch.contains("внутренняя находка"), "{batch}");
    assert!(w.hub.sessions[&d].updates.is_empty());
    let fakes = w.fakes.lock().unwrap();
    assert_eq!(fakes.configs.last().unwrap().endpoint.as_ref().unwrap().base_url, "http://gw:4000");
}
