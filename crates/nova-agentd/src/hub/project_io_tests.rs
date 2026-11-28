// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Causal worker/queue tests: durable snapshots, conflict handling, and failures.
use super::project_io::Operation;
use crate::{hub::world::World, journal::tests::scratch};
use nova_agent::{
    dispatcher_settings::{self as settings, Command, Scope, project::Edit},
    projects::{Catalog, Project, ProjectStore, StoreError}, wire::{Message, Request},
};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}, mpsc};

struct Roles;
impl settings::store::Store for Roles {
    fn execute(&self, command: Command, _: i64) -> Result<settings::Snapshot, String> {
        Ok(settings::Catalog::default().snapshot(command.scope()))
    }
}

struct Kept {
    catalog: Mutex<Catalog>,
    fail: AtomicBool,
    actor: std::thread::ThreadId,
    served: AtomicBool,
}
struct Store(Arc<Kept>);
impl ProjectStore for Store {
    fn load(&self) -> Result<Catalog, StoreError> {
        if self.0.served.load(Ordering::SeqCst) { assert_ne!(std::thread::current().id(), self.0.actor); }
        Ok(self.0.catalog.lock().unwrap().clone())
    }
    fn save(&self, catalog: &Catalog) -> Result<(), StoreError> {
        assert_ne!(std::thread::current().id(), self.0.actor);
        if self.0.fail.load(Ordering::SeqCst) { return Err(std::io::Error::other("simulated disk failure").into()); }
        *self.0.catalog.lock().unwrap() = catalog.clone();
        Ok(())
    }
}

fn world() -> (World, Arc<Kept>, Project) {
    let mut w = World::new(scratch());
    let project = Project { id: "p1".into(), name: "Web".into(), folders: vec!["/tmp".into()], ..Default::default() };
    let kept = Arc::new(Kept { catalog: Mutex::new(Catalog { projects: vec![project.clone()], ..Default::default() }),
        fail: AtomicBool::new(false), actor: std::thread::current().id(), served: AtomicBool::new(false) });
    w.hub.set_projects(Box::new(Store(kept.clone())));
    kept.served.store(true, Ordering::SeqCst);
    w.hub.set_dispatcher_settings_store(Arc::new(Roles));
    (w, kept, project)
}

fn command(command: Command) -> Request { Request::DispatcherSettings { command: Box::new(command) } }
fn scope() -> Scope { Scope::Project { id: "p1".into() } }
fn edit(expected_revision: u64, edit: Edit, reason: &str) -> Request {
    command(Command::ProjectSave { scope: scope(), expected_revision, edit, reason: reason.into() })
}
fn project(w: &mut World) -> Project {
    let Message::DispatcherSettings { snapshot } = w.ask(command(Command::ProjectGet { scope: scope() })) else { panic!() };
    snapshot.project.unwrap().project
}

#[test]
fn project_settings_scenario_manual_empty_audit_conflict_and_failed_save() {
    let (mut w, kept, initial) = world();
    assert!(matches!(w.ask(edit(0, Edit::Knowledge { auto: false, paths: vec![] }, " ")), Message::Error { .. }));
    let Message::DispatcherSettings { snapshot } = w.ask(edit(0, Edit::Knowledge { auto: false, paths: vec![] }, "disable discovery"))
        else { panic!() };
    let manual = snapshot.project.unwrap().project;
    assert_eq!((manual.revision, manual.knowledge_auto, manual.knowledge.len()), (1, Some(false), 0));
    assert_eq!(project(&mut w), manual, "ack is sent after publishing the exact durable version");
    assert!(matches!(w.ask(Request::SaveProject { project: Box::new(initial) }), Message::Error { .. }));
    assert!(matches!(w.ask(edit(1, Edit::Instructions { text: "Check architecture".into() }, "lesson")), Message::DispatcherSettings { .. }));
    let Message::DispatcherSettings { snapshot } = w.ask(command(Command::ProjectHistory {
        scope: scope(), after_revision: 0, max_bytes: Some(2048),
    })) else { panic!() };
    let page = snapshot.project.unwrap().history.unwrap();
    assert_eq!(page.items[0].reason, "lesson");
    assert!(page.items[0].diff().hunks.contains("+Check architecture"));
    let before = kept.catalog.lock().unwrap().clone();
    kept.fail.store(true, Ordering::SeqCst);
    assert!(matches!(w.ask(edit(2, Edit::Knowledge { auto: true, paths: vec![] }, "auto")), Message::Error { .. }));
    assert_eq!(*kept.catalog.lock().unwrap(), before);
    assert_eq!(project(&mut w), before.projects[0], "failed candidate never replaces committed snapshot");
}

#[test]
fn project_settings_queue_prevents_two_same_revision_writers_and_stale_full_form() {
    let (mut w, kept, initial) = world();
    let (first_tx, first) = mpsc::channel();
    let (second_tx, second) = mpsc::channel();
    w.hub.queue_project(Operation::Settings { command: Command::ProjectSave { scope: scope(), expected_revision: 0,
        edit: Edit::Knowledge { auto: false, paths: vec![] }, reason: "manual".into() }, author: "user".into() }, first_tx).unwrap();
    w.hub.queue_project(Operation::Save(Box::new(initial.clone())), second_tx).unwrap();
    assert_eq!(w.hub.project("p1").unwrap(), initial, "hub only publishes the worker's completion event");
    // Enqueued read drains both earlier writes through actor events, without a sleep or polling fixture.
    let read = project(&mut w);
    assert!(matches!(first.try_recv().unwrap(), Message::DispatcherSettings { .. }));
    assert!(matches!(second.try_recv().unwrap(), Message::Error { .. }));
    assert_eq!(read, kept.catalog.lock().unwrap().projects[0]);
    assert_eq!((read.revision, read.knowledge_auto), (1, Some(false)));
}

#[test]
fn project_settings_same_scope_dispatcher_and_user_share_audit_and_other_scope_is_refused() {
    let (mut w, _, _) = world();
    let dispatcher = w.client.clone().behind(crate::doors::Door::Dispatcher);
    let request = Request::ProjectInstructions { text: "All agents read the rules".into(), why: "project policy".into() };
    assert!(matches!(w.ask_as(&dispatcher, request), Message::Said { .. }));
    let read = project(&mut w);
    assert_eq!(read.instructions, "All agents read the rules");
    assert_eq!(read.revision, 1);
    let Message::DispatcherSettings { snapshot } = w.ask(command(Command::ProjectHistory {
        scope: scope(), after_revision: 0, max_bytes: None,
    })) else { panic!() };
    assert!(snapshot.project.unwrap().history.unwrap().items[0].author.starts_with("dispatcher:"));
    assert!(matches!(w.ask_as(&dispatcher, command(Command::ProjectSave { scope: Scope::Project { id: "foreign".into() },
        expected_revision: 0, edit: Edit::Knowledge { auto: false, paths: vec![] }, reason: "cross scope".into() })), Message::Error { .. }));
}

#[test]
fn project_settings_instruction_history_reads_all_pages_without_erasing_audit() {
    let (mut w, kept, _) = world();
    for revision in 0..6 {
        assert!(matches!(w.ask(edit(revision, Edit::Instructions { text: format!("Revision {revision}: {}", "я".repeat(30)) },
            "incremental policy")), Message::DispatcherSettings { .. }));
    }
    let mut after = 0;
    let mut seen = Vec::new();
    loop {
        let Message::DispatcherSettings { snapshot } = w.ask(command(Command::ProjectHistory {
            scope: scope(), after_revision: after, max_bytes: Some(600),
        })) else { panic!() };
        assert!(snapshot.record.history.is_empty());
        let page = snapshot.project.unwrap().history.unwrap();
        assert!(serde_json::to_vec(&page).unwrap().len() <= 600);
        seen.extend(page.items.iter().map(|item| item.revision));
        match page.next_revision { Some(next) => after = next, None => break }
    }
    assert_eq!(seen, (1..=6).collect::<Vec<_>>());
    assert_eq!(kept.catalog.lock().unwrap().instruction_history["p1"].len(), 6);
    assert!(matches!(w.ask(command(Command::ProjectHistory { scope: scope(), after_revision: 0, max_bytes: Some(1) })),
        Message::Error { .. }));
    assert_eq!(kept.catalog.lock().unwrap().instruction_history["p1"].len(), 6);
}

#[test]
fn project_settings_unreadable_file_is_not_replaced_by_a_candidate() {
    let mut w = World::new(scratch());
    let path = w.dir.join("projects.json");
    let store = nova_agent::projects::FileStore::at(&path);
    store.save(&Catalog { projects: vec![Project {
        id: "p1".into(), name: "Web".into(), folders: vec!["/tmp".into()], ..Default::default()
    }], ..Default::default() }).unwrap();
    w.hub.set_projects(Box::new(store));
    w.hub.set_dispatcher_settings_store(Arc::new(Roles));
    std::fs::write(&path, "{broken").unwrap();
    assert!(matches!(w.ask(edit(0, Edit::Knowledge { auto: false, paths: vec![] }, "manual")), Message::Error { .. }));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken");
    assert_eq!(w.hub.project("p1").unwrap().knowledge_auto, None, "cache remains the previous committed version");
}

/// The open dispatchers of the projects, by project id.
fn dispatchers(w: &World) -> Vec<String> {
    let mut d: Vec<String> = w.hub.list().into_iter()
        .filter(|i| i.role == nova_agent::wire::Role::Dispatcher).filter_map(|i| i.project).collect();
    d.sort();
    d
}

#[test]
fn projects_changed_by_hand_are_taken_up_with_their_dispatchers_and_told_to_windows() {
    // #1331: a terminal took p1 out of projects.json and put p2 in while the service ran.
    let (mut w, kept, _) = world();
    assert_eq!(dispatchers(&w), ["p1"]);
    let (tx, rx) = mpsc::sync_channel(64);
    let window = crate::server::Client::new(50, tx, None);
    assert_eq!(w.ask_as(&window, Request::FollowSessions), Message::Ok);
    rx.try_iter().for_each(drop);
    let p2 = Project { id: "p2".into(), name: "Docs".into(), folders: vec!["/tmp".into()], ..Default::default() };
    kept.catalog.lock().unwrap().projects = vec![p2.clone()];
    crate::actor::dispatch(&mut w.hub, crate::actor::Msg::ProjectsFile, w.now);
    w.next();
    let Message::Projects { projects } = w.ask(Request::Projects) else { panic!() };
    assert_eq!(projects, std::slice::from_ref(&p2));
    assert!(w.hub.project("p1").is_err(), "the catalog in memory follows the file");
    assert_eq!(dispatchers(&w), ["p2"], "p1's dispatcher to the archive, p2 has its own");
    let told: Vec<Message> = rx.try_iter().map(|l| serde_json::from_str(&l).unwrap()).collect();
    assert!(told.iter().any(|m| matches!(m, Message::Projects { projects } if projects == std::slice::from_ref(&p2))), "the window hears: {told:?}");
    // The file read again with nothing new (our own write, say): nothing more.
    crate::actor::dispatch(&mut w.hub, crate::actor::Msg::ProjectsFile, w.now);
    w.next();
    assert!(!rx.try_iter().any(|l| l.contains("\"projects\"")), "told once");
    assert_eq!(dispatchers(&w), ["p2"]);
}

#[test]
fn a_projects_file_read_empty_mid_write_keeps_the_projects() {
    let (mut w, kept, initial) = world();
    kept.catalog.lock().unwrap().projects.clear();
    crate::actor::dispatch(&mut w.hub, crate::actor::Msg::ProjectsFile, w.now);
    w.next();
    assert_eq!(w.hub.project("p1").unwrap(), initial);
    assert_eq!(dispatchers(&w), ["p1"], "no dispatcher archived for an editor's empty moment");
}
