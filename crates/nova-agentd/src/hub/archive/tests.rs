// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The archive for the user's window and through the dispatcher's door:
//! what it lists, what comes back, and to whom.

use crate::{doors::Door, hub::world::World, journal::tests::scratch, server::Client};
use nova_agent::{
    projects::{MemoryStore, Project},
    wire::{Message, Request, Role, State},
    Autonomy, Provider,
};

fn archive(w: &mut World) -> Vec<(u64, String)> {
    match w.ask(Request::Archive) {
        Message::Archive { sessions, .. } => sessions.into_iter().map(|s| (s.id, s.title)).collect(),
        other => panic!("{other:?}"),
    }
}

fn open(w: &mut World) -> Vec<u64> {
    match w.ask(Request::List) {
        Message::Sessions { sessions, .. } => sessions.into_iter().map(|s| s.id).collect(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_closed_session_is_in_the_archive_and_comes_back_asleep() {
    let mut w = World::new(scratch());
    let kept = w.create();
    let gone = w.create();
    w.hub.sessions.get_mut(&gone).unwrap().info.title = "Демо на Rust".into();
    assert_eq!(w.ask(Request::Close { id: gone }), Message::Ok);
    assert_eq!(archive(&mut w), [(gone, "Демо на Rust".to_string())], "closed a moment ago, and only the closed");
    let Message::Archive { closed_at, .. } = w.ask(Request::Archive) else { panic!() };
    let now = crate::hub::now_ms();
    assert!(closed_at.iter().any(|c| c.id == gone && (now - 60_000..=now + 1_000).contains(&c.at)), "when it was archived: {closed_at:?}");
    assert_eq!(open(&mut w), [kept]);

    assert_eq!(w.ask(Request::reopen(gone)), Message::Ok);
    let mut ids = open(&mut w);
    ids.sort();
    assert_eq!(ids, [kept, gone], "back in the list");
    let back = w.hub.list().into_iter().find(|s| s.id == gone).unwrap();
    assert_eq!((back.state, back.title.as_str()), (State::Asleep, "Демо на Rust"));
    assert_eq!(archive(&mut w), [], "no longer archived");
    assert_eq!(w.ask(Request::reopen(gone)), Message::Ok, "an open session: nothing to do");
    assert!(matches!(w.ask(Request::reopen(99)), Message::Error { .. }));
}

/// A dispatcher of `project` (`None`: the system's) whose agent runs as `pid`.
fn dispatcher(w: &mut World, project: Option<&str>, pid: u32) -> u64 {
    let asked = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: project.map(String::from) };
    let Message::Created { id } = w.ask(asked) else { panic!() };
    w.fakes.lock().unwrap().pid = Some(pid);
    w.ask(Request::say(id, "привет"));
    id
}

/// The tools of the dispatcher whose agent runs as `pid`.
fn door(w: &World, pid: u32) -> Client {
    w.client.clone().behind(Door::Dispatcher).with_chain(vec![777, pid])
}

fn session(w: &mut World, cwd: &str, parent: Option<u64>) -> u64 {
    let (provider, autonomy, role) = (Provider::CLAUDE, Autonomy::Auto, Role::Chat);
    let create = Request::Create { provider, cwd: cwd.into(), model: None, autonomy, profile: None, role, parent };
    let Message::Created { id } = w.ask(create) else { panic!() };
    w.hub.sessions.get_mut(&id).unwrap().info.title = format!("сессия {id}");
    id
}

fn archived_by(w: &mut World, client: &Client) -> Vec<u64> {
    match w.ask_as(client, Request::Archive) {
        Message::Archive { sessions, closed_at } => {
            assert!(sessions.iter().all(|s| closed_at.iter().any(|c| c.id == s.id)), "each with its date");
            sessions.into_iter().map(|s| s.id).collect()
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_systems_dispatcher_sees_and_brings_back_its_tasks_and_the_users_chats() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None, 100);
    let task = session(&mut w, "/tmp", Some(d));
    let chat = session(&mut w, "/tmp", None);
    for id in [task, chat] {
        assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    }
    let tools = door(&w, 100);
    let mut seen = archived_by(&mut w, &tools);
    seen.sort_unstable();
    assert_eq!(seen, [task, chat], "the user's chat too: it archives those once done (`close_done`)");
    assert!(matches!(w.ask_as(&tools, Request::Delete { id: task }), Message::Error { .. }), "erasing for good is the user's");
    assert_eq!(w.ask_as(&tools, Request::Reopen { id: chat, report: false }), Message::Ok, "a mistake undone");
    assert_eq!(w.hub.sessions[&chat].info.parent, None, "still the user's chat, not its task");

    assert_eq!(w.ask_as(&tools, Request::Reopen { id: task, report: true }), Message::Reopened { id: task, tree: None }, "no worktree of ours");
    let back = &w.hub.sessions[&task].info;
    assert_eq!((back.state, back.parent), (State::Asleep, Some(d)), "its task again, asleep");
    assert_eq!(w.ask_as(&tools, Request::say(task, "доделай")), Message::Ok, "tell_task reaches it again");
    assert_eq!(archived_by(&mut w, &tools), Vec::<u64>::new());
}

#[test]
fn a_projects_dispatcher_brings_back_its_projects_work_and_adopts_an_orphan() {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let root = std::env::temp_dir().join(format!("nova-archive-{}", std::process::id()));
    let folder = root.join("p").to_string_lossy().into_owned();
    std::fs::create_dir_all(&folder).unwrap();
    let project = Project { name: "П".into(), folders: vec![folder.clone()], ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let first = dispatcher(&mut w, Some(&project.id), 200);
    let orphan = session(&mut w, &folder, Some(first));
    let users = session(&mut w, &folder, None);
    let elsewhere = session(&mut w, "/tmp", None);
    for id in [orphan, users, elsewhere, first] {
        assert_eq!(w.ask(Request::CloseTree { id, with_work: true }), Message::Ok);
    }
    // The user starts the project's dispatcher again: a new session.
    let second = dispatcher(&mut w, Some(&project.id), 300);
    let tools = door(&w, 300);
    let mut seen = archived_by(&mut w, &tools);
    seen.sort();
    assert_eq!(seen, [orphan, users], "its project's, not another dispatcher or work elsewhere");
    assert!(matches!(w.ask_as(&tools, Request::Reopen { id: first, report: true }), Message::Error { .. }), "a dispatcher comes back by the user");
    assert!(matches!(w.ask_as(&tools, Request::Reopen { id: elsewhere, report: true }), Message::Error { .. }));

    assert_eq!(w.ask_as(&tools, Request::Reopen { id: orphan, report: true }), Message::Reopened { id: orphan, tree: None });
    assert_eq!(w.hub.sessions[&orphan].info.parent, Some(second), "its dispatcher is gone: the one that brought it back has it");
    assert_eq!(w.ask_as(&tools, Request::Reopen { id: users, report: true }), Message::Reopened { id: users, tree: None });
    assert_eq!(w.hub.sessions[&users].info.parent, None, "the user's chat stays the user's");
    assert_eq!(w.ask_as(&tools, Request::say(users, "продолжай")), Message::Ok, "and is told as the project's work is");
    std::fs::remove_dir_all(root).ok();
}

/// #1120: a repeating task archived in the middle of its run runs again
/// by its schedule once it is back.
#[test]
fn a_repeating_task_archived_mid_run_runs_again_once_back() {
    use nova_agent::repeat::{Every, Repeat};
    let mut w = World::new(scratch());
    let start = w.now;
    let base: jiff::Timestamp = "2026-10-30T10:00:00Z".parse().unwrap();
    let clock = move |now: std::time::Instant| base + jiff::SignedDuration::try_from(now.duration_since(start)).unwrap();
    w.hub.set_clock(std::sync::Arc::new(clock), crate::hub::repeat::tests::utc());
    let id = w.create();
    assert_eq!(w.ask(Request::Repeat { id, repeat: Some(Repeat::new(Every::Hour, "Сведи почту.")) }), Message::Ok);
    w.later(std::time::Duration::ZERO);
    assert_eq!(w.fakes.lock().unwrap().said.len(), 1, "the first run goes");
    assert_eq!(w.ask(Request::CloseTree { id, with_work: true }), Message::Ok);
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    let runs = w.hub.sessions[&id].info.repeat.clone().unwrap().runs;
    assert!(runs.iter().all(|r| r.ended.is_some()), "the run the archive cut is over: {runs:?}");
    w.later(std::time::Duration::from_secs(3 * 3600));
    assert_eq!(w.fakes.lock().unwrap().said.len(), 2, "the schedule goes on");
}

/// #1123: a project's task comes back from the archive in its project:
/// its instructions and roles go on.
#[test]
fn a_projects_task_comes_back_in_its_project() {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(MemoryStore::default()));
    let root = std::env::temp_dir().join(format!("nova-archive-project-{}", std::process::id()));
    let folder = root.join("p").to_string_lossy().into_owned();
    std::fs::create_dir_all(&folder).unwrap();
    let project = Project { name: "П".into(), folders: vec![folder.clone()], instructions: "Пиши тесты первыми.".into(), ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let d = dispatcher(&mut w, Some(&project.id), 400);
    assert_eq!(w.hub.sessions[&d].project.as_ref().map(|p| p.id.clone()), Some(project.id.clone()));
    assert_eq!(w.ask(Request::CloseTree { id: d, with_work: true }), Message::Ok);
    assert_eq!(w.ask(Request::reopen(d)), Message::Ok);
    assert_eq!(w.hub.sessions[&d].project.as_ref().map(|p| p.id.clone()), Some(project.id.clone()), "back in its project");
    w.ask(Request::say(d, "дальше"));
    let told = w.fakes.lock().unwrap().configs.last().and_then(|c| c.instructions.clone()).unwrap_or_default();
    assert!(told.contains("Пиши тесты первыми."), "its agent is told the project's instructions: {told}");
    std::fs::remove_dir_all(root).ok();
}

/// What went to the archive with a session comes back with it, at any
/// depth, as it was; what the user archived on its own before stays there.
#[test]
fn a_session_comes_back_with_everything_that_went_with_it() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None, 500);
    let t1 = session(&mut w, "/tmp", Some(d));
    let t2 = session(&mut w, "/tmp", Some(d));
    // Subtasks of a task and of a subtask (`Request::Subtask` makes them so).
    let s = session(&mut w, "/tmp", None);
    w.hub.sessions.get_mut(&s).unwrap().info.parent = Some(t1);
    let g = session(&mut w, "/tmp", None);
    w.hub.sessions.get_mut(&g).unwrap().info.parent = Some(s);
    let alone = session(&mut w, "/tmp", Some(d));
    assert_eq!(w.ask(Request::CloseTree { id: alone, with_work: true }), Message::Ok, "archived on its own first");
    assert_eq!(w.ask(Request::CloseTree { id: d, with_work: true }), Message::Ok);
    assert!(open(&mut w).is_empty(), "the whole tree went");
    assert_eq!(w.ask(Request::reopen(d)), Message::Ok);
    while !w.hub.sessions.contains_key(&g) {
        w.next();
    }
    let mut back = open(&mut w);
    back.sort();
    assert_eq!(back, [d, t1, t2, s, g], "all that went with it, not {alone}");
    let parent = |id: u64| w.hub.sessions[&id].info.parent;
    assert_eq!((parent(t1), parent(t2), parent(s), parent(g)), (Some(d), Some(d), Some(t1), Some(s)), "each under its own again");
    assert!(archive(&mut w).iter().any(|(id, _)| *id == alone));
    // Brought back on its own, a child is no longer «gone with» anything.
    assert_eq!(w.ask(Request::CloseTree { id: s, with_work: true }), Message::Ok);
    assert_eq!(w.ask(Request::CloseTree { id: d, with_work: true }), Message::Ok);
    assert_eq!(w.ask(Request::reopen(d)), Message::Ok);
    while !w.hub.sessions.contains_key(&t2) {
        w.next();
    }
    let _ = w.next_for(std::time::Duration::from_millis(200));
    assert!(!w.hub.sessions.contains_key(&s) && !w.hub.sessions.contains_key(&g), "archived before its parent: stays");
}

#[test]
fn a_chat_closed_in_a_talk_comes_back_with_no_talk() {
    let mut w = World::new(scratch());
    let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
    assert_eq!(w.ask(Request::Talk { id, on: true, paused: false }), Message::Ok);
    assert!(w.hub.list().iter().any(|i| i.id == id && i.talk), "talking before the close");
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    w.hub.store.sync();
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    assert!(w.hub.list().iter().any(|i| i.id == id && !i.talk), "no window talks with a chat just brought back");
}
