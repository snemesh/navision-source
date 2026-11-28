// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! CI that failed on main reaches the dispatchers of open work in its
//! repository once, and nobody else (acceptance of 614, B2).

use crate::{doors::Door, hub::world::World, journal::tests::scratch};
use nova_agent::{
    ledger::Change,
    repeat::{Every, Repeat},
    trigger::{repo::RepoSource, GithubEvent, Kind, Trigger},
    wire::{Message, Request, Role},
    Autonomy, Event, Provider,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// Folders under a `NovaOS` folder are checkouts of snemesh/navision-source, the rest of snemesh/navision.
struct ByFolder;

impl RepoSource for ByFolder {
    fn repo(&self, dir: &Path) -> Option<String> {
        Some(match dir.components().any(|c| c.as_os_str() == "NovaOS") {
            true => "snemesh/navision-source".into(),
            false => "snemesh/navision".into(),
        })
    }
}

fn world(dir: PathBuf) -> World {
    let mut w = World::new(dir);
    w.hub.set_repo_source(Arc::new(ByFolder));
    w
}

fn dispatcher(w: &mut World) -> u64 {
    let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
    id
}

/// A task of dispatcher `parent` in `cwd` with an open goal, its turn over
/// and its end heard by the dispatcher.
fn task(w: &mut World, parent: u64, cwd: &str) -> u64 {
    let cwd = w.dir.join("work").join(cwd);
    std::fs::create_dir_all(&cwd).unwrap();
    let cwd = cwd.to_string_lossy().into();
    let req = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(parent) };
    let Message::Created { id } = w.ask(req) else { panic!() };
    assert_eq!(w.ask(Request::say(id, "почини")), Message::Ok);
    let goal = Change { goal: Some("Влито и установлено".into()), done_when: Some("Коммит в установленной версии".into()), ..Change::default() };
    assert_eq!(w.ask(Request::Goal { id, change: goal }), Message::Ok);
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.later(crate::hub::updates::GAP);
    rest(w);
    id
}

/// The latest agent started (the dispatcher's, told) ends its turn.
fn rest(w: &mut World) {
    let dispatcher = w.fakes.lock().unwrap().voices.last().unwrap().clone();
    dispatcher.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
}

/// The system's dispatcher `d` waits only for the news of the install, as in B2.
fn declines(w: &mut World, d: u64) {
    let tools = w.client.clone().behind(Door::Dispatcher);
    let none = Request::CheckBack { id: d, minutes: 0, reason: "жду только новость об установке".into() };
    assert_eq!(w.ask_as(&tools, none), Message::Ok);
}

fn ci(run: u64, attempt: u32) -> GithubEvent {
    GithubEvent {
        kind: Kind::CiFailed,
        repo: "snemesh/navision-source".into(),
        number: run,
        attempt,
        title: "Train: #9003 run /deploy".into(),
        author: "someone".into(),
        branch: "main".into(),
        sha: "4".repeat(40),
        workflow: "CI".into(),
        url: format!("https://github.com/snemesh/navision-source/actions/runs/{run}"),
        ..Default::default()
    }
}

/// GitHub says `event`; the folders' repositories are found and come back.
fn deliver(w: &mut World, event: GithubEvent) {
    assert_eq!(w.ask(Request::Github { event: Box::new(event) }), Message::Ok);
    w.next();
    w.later(crate::hub::updates::GAP);
}

/// What dispatchers were told of CI.
fn told(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates()) && s.contains("CI «CI»")).cloned().collect()
}

#[test]
fn ci_failed_on_main_is_told_once_to_the_dispatcher_waiting_for_its_install() {
    let mut w = world(scratch());
    let d = dispatcher(&mut w);
    let t = task(&mut w, d, "NovaOS/.nova/worktrees/s9003");
    declines(&mut w, d);
    assert!(w.hub.sessions[&d].round.due().is_some(), "only the fallback round would wake it");
    deliver(&mut w, ci(990001, 1));
    let now = told(&w);
    assert_eq!(now.len(), 1, "{:?}", w.fakes.lock().unwrap().said);
    let line = &now[0];
    assert!(line.contains("main") && line.contains("44444444") && line.contains("runs/990001") && line.contains(&format!(": {t}.")), "{line}");
    assert!(!line.contains("deploy") && !line.contains("someone"), "the commit's words are not told: {line}");
    // GitHub, or the job run again, delivers it once more: nobody is woken.
    deliver(&mut w, ci(990001, 1));
    assert_eq!(told(&w).len(), 1, "told once");
    rest(&mut w);
    // A run started again fails anew: that is news.
    deliver(&mut w, ci(990001, 2));
    assert_eq!(told(&w).len(), 2);
}

/// Project `name`'s dispatcher; the project's folder is `folder` under work/.
fn project_dispatcher(w: &mut World, name: &str, folder: &str) -> u64 {
    use nova_agent::projects::Project;
    let dir = w.dir.join("work").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    let project = Project { name: name.into(), folders: vec![dir.to_string_lossy().into()], ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let req = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: Some(project.id.clone()) };
    let Message::Created { id } = w.ask(req) else { panic!() };
    id
}

#[test]
fn only_the_dispatcher_of_open_work_in_the_repository_is_told() {
    let mut w = world(scratch());
    w.hub.set_projects(Box::new(nova_agent::projects::MemoryStore::default()));
    let nova = project_dispatcher(&mut w, "NovaOS", "NovaOS");
    let other = project_dispatcher(&mut w, "Navision", "navision");
    let t = task(&mut w, nova, "NovaOS/.nova/worktrees/s9004");
    let e = task(&mut w, other, "navision/app");
    // The system's dispatcher has no open work at all.
    let system = dispatcher(&mut w);
    let before = w.fakes.lock().unwrap().said.len();
    deliver(&mut w, ci(990002, 1));
    let said = w.fakes.lock().unwrap().said[before..].to_vec();
    assert_eq!(said.len(), 1, "one dispatcher woken: {said:?}");
    assert!(said[0].contains("CI «CI»") && said[0].contains(&format!(": {t}.")) && !said[0].contains(&format!(", {e}")), "{said:?}");
    let has = |d: u64| w.hub.sessions[&d].updates.is_empty();
    assert!(has(other) && has(system), "nothing queued for the others");
    assert!(w.hub.sessions[&nova].info.project.is_some() && nova != other && other != system);
}

#[test]
fn a_task_waiting_for_ci_still_runs_and_the_dispatcher_hears_too() {
    let mut w = world(scratch());
    let d = dispatcher(&mut w);
    task(&mut w, d, "NovaOS");
    // A repeating task of the user's in the repository waits for CI by its trigger.
    let cwd = w.dir.join("work/NovaOS");
    let cwd = cwd.to_string_lossy().into();
    let req = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id: r } = w.ask(req) else { panic!() };
    let mut repeat = Repeat::new(Every::Event, "Разбери падение CI.");
    repeat.on = vec![Trigger::CiFailed];
    assert_eq!(w.ask(Request::Repeat { id: r, repeat: Some(repeat) }), Message::Ok);
    assert_eq!(w.ask(Request::Github { event: Box::new(ci(990003, 1)) }), Message::Ok);
    w.next();
    w.next();
    w.later(crate::hub::updates::GAP);
    let said = w.fakes.lock().unwrap().said.clone();
    assert!(said.iter().any(|s| s.starts_with("[повтор · запуск 1 · упал CI]")), "{said:?}");
    assert_eq!(told(&w).len(), 1, "{said:?}");
}

#[test]
fn told_failures_outlive_a_restart() {
    let dir = scratch();
    let mut w = world(dir.clone());
    let d = dispatcher(&mut w);
    task(&mut w, d, "NovaOS");
    deliver(&mut w, ci(990004, 1));
    assert_eq!(told(&w).len(), 1);
    w.hub.shutdown();
    drop(w);
    let mut w = world(dir);
    w.later(Duration::ZERO);
    deliver(&mut w, ci(990004, 1));
    assert!(told(&w).is_empty(), "delivered again after a restart: {:?}", w.fakes.lock().unwrap().said);
}
