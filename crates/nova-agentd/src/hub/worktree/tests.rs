// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions in worktrees through the hub, on real git repositories in
//! temporary folders and stand-in agents.

use super::git::tests::{commit, repo_at};
use crate::hub::world::World;
use crate::journal::tests::scratch;
use nova_agent::{
    wire::{Base, Message, Request, Role},
    worktree::Tree,
    Autonomy, Provider,
};
use std::path::{Path, PathBuf};

fn chat_in(w: &mut World, cwd: &Path) -> u64 {
    match w.ask(Request::Create { provider: Provider::CLAUDE, cwd: cwd.to_string_lossy().into_owned(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

fn cwd_of(w: &World, id: u64) -> PathBuf {
    PathBuf::from(&w.hub.list().into_iter().find(|i| i.id == id).unwrap().cwd)
}

#[test]
fn a_chat_isolated_works_in_its_worktree_and_a_clean_one_goes_on_close() {
    let repo = repo_at("hub-chat");
    let mut w = World::new(scratch());
    let id = chat_in(&mut w, &repo);
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok);
    let cwd = cwd_of(&w, id);
    let tree = Tree::of(&cwd).expect("in a worktree");
    assert!(cwd.join("a.txt").exists() && tree.repo == repo.canonicalize().unwrap());
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok, "asked again: it is there");
    assert_eq!(w.ask(Request::say(id, "сделай")), Message::Ok);
    let config = w.fakes.lock().unwrap().configs[0].clone();
    assert_eq!(config.cwd, cwd, "the agent starts in the worktree");
    assert!(config.instructions.unwrap_or_default().contains("nova/"), "and is told its branch");
    assert!(matches!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok), "already isolated");
    assert_eq!(w.ask(Request::CloseTree { id, with_work: true }), Message::Ok);
    assert!(!cwd.exists(), "nothing done in it: it goes");
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_worktree_with_work_is_kept_on_close_and_removed_when_asked() {
    let repo = repo_at("hub-kept");
    let mut w = World::new(scratch());
    let id = chat_in(&mut w, &repo);
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok);
    let cwd = cwd_of(&w, id);
    commit(&cwd, "feature.txt");
    let Message::Kept { path, branch, why } = w.ask(Request::Close { id }) else { panic!() };
    let branch_name = Tree::of(&cwd).unwrap().branch();
    assert_eq!((Path::new(&path), branch.as_str()), (cwd.as_path(), branch_name.as_str()));
    assert_eq!(why, "1 коммит на ветке nova/s1, не отправлено: 1 коммит");
    assert!(cwd.join("feature.txt").exists(), "kept with its work");
    assert!(matches!(w.ask(Request::RemoveWorktree { path: repo.to_string_lossy().into_owned() }), Message::Error { .. }), "only a worktree of ours");
    // While git removes it, no session starts in it.
    let (reply, answer) = std::sync::mpsc::channel();
    w.hub.handle(&w.client.clone(), Request::RemoveWorktree { path: path.clone() }, reply, w.now);
    assert!(w.hub.leases.busy(), "leased from the request on ([`super::lease`])");
    let Message::Error { message } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd: path.clone(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None }) else { panic!() };
    assert!(message.contains("удаляется"), "{message}");
    assert_eq!(answer.recv_timeout(std::time::Duration::from_secs(30)).unwrap(), Message::Ok);
    assert!(!cwd.exists());
    w.next();
    assert!(!w.hub.leases.busy(), "removed: the path is free again");
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_chat_outside_git_or_already_talking_is_refused_and_stays() {
    let plain = std::env::temp_dir().join(format!("nova-wt-plainchat-{}", std::process::id()));
    std::fs::create_dir_all(&plain).unwrap();
    let mut w = World::new(scratch());
    let id = chat_in(&mut w, &plain);
    let Message::Error { message } = w.ask(Request::Isolate { id, base: Base::Head }) else { panic!() };
    assert!(message.contains("не в git"), "{message}");
    assert_eq!(cwd_of(&w, id), plain);
    w.ask(Request::say(id, "привет"));
    let repo = repo_at("hub-late");
    let late = chat_in(&mut w, &repo);
    w.ask(Request::say(late, "привет"));
    assert!(matches!(w.ask(Request::Isolate { id: late, base: Base::Head }), Message::Error { .. }), "after the first message the folder stays");
    std::fs::remove_dir_all(&plain).unwrap();
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_dispatchers_tasks_in_git_run_in_parallel_worktrees_of_their_own() {
    let repo = repo_at("hub-tasks");
    let mut w = World::new(scratch());
    let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
    let task = |w: &mut World| match w.ask(Request::Create { provider: Provider::CLAUDE, cwd: repo.to_string_lossy().into_owned(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    };
    let (a, b) = (task(&mut w), task(&mut w));
    let (ca, cb) = (cwd_of(&w, a), cwd_of(&w, b));
    assert!(Tree::of(&ca).is_some() && Tree::of(&cb).is_some() && ca != cb, "{ca:?} {cb:?}");
    std::fs::write(ca.join("a.txt"), "A's edit\n").unwrap();
    assert_eq!(std::fs::read_to_string(cb.join("a.txt")).unwrap(), "a\n", "one task's edit is not the other's");
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "a\n", "nor the user's checkout's");
    assert!(matches!(w.ask(Request::Close { id: a }), Message::Kept { .. }));
    assert_eq!(w.ask(Request::Close { id: b }), Message::Ok);
    assert!(ca.exists() && !cb.exists());
    // A task outside git runs in its folder, as before.
    let tmp = std::env::temp_dir().join(format!("nova-wt-plaintask-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let Message::Created { id: c } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd: tmp.to_string_lossy().into_owned(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) }) else { panic!() };
    assert_eq!(cwd_of(&w, c), tmp);
    // A task in «План» only reads: it runs in the repository itself.
    let Message::Created { id: p } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd: repo.to_string_lossy().into_owned(), model: None, autonomy: Autonomy::Plan, profile: None, role: Role::Chat, parent: Some(d) }) else { panic!() };
    assert_eq!(cwd_of(&w, p), repo);
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn a_message_waits_for_the_worktree_being_made() {
    let repo = repo_at("hub-wait");
    let mut w = World::new(scratch());
    let id = chat_in(&mut w, &repo);
    let (reply, answer) = std::sync::mpsc::channel();
    w.hub.handle(&w.client.clone(), Request::Isolate { id, base: Base::Head }, reply, w.now);
    assert!(matches!(w.ask(Request::say(id, "рано")), Message::Error { .. }), "refused while it is made");
    while answer.try_recv().is_err() {
        w.next();
    }
    assert_eq!(w.ask(Request::say(id, "теперь")), Message::Ok);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_task_closed_while_its_worktree_is_made_is_told_so() {
    let repo = repo_at("hub-closed");
    let mut w = World::new(scratch());
    let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
    let (reply, answer) = std::sync::mpsc::channel();
    let create = Request::Create { provider: Provider::CLAUDE, cwd: repo.to_string_lossy().into_owned(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
    w.hub.handle(&w.client.clone(), create, reply, w.now);
    let id = *w.hub.preparing.keys().next().expect("its worktree is being made");
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    let got = loop {
        if let Ok(got) = answer.try_recv() {
            break got;
        }
        w.next();
    };
    // Told why: not «Created» of a session that is gone, and not «nova-agentd is stopping».
    assert!(matches!(&got, Message::Error { message } if message.contains("закрыли")), "{got:?}");
    // Its worktree is tidied on a thread of its own meanwhile.
    let _ = std::fs::remove_dir_all(&repo);
}

/// The dispatcher and one task of it in `checkout`: the task's id, once its worktree is made.
fn task_in(w: &mut World, checkout: &Path) -> u64 {
    let dispatcher = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
    let Message::Created { id: d } = w.ask(dispatcher) else { panic!() };
    let cwd = checkout.to_string_lossy().into_owned();
    match w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

fn head_of(dir: &Path) -> String {
    super::git::git(dir, ["rev-parse", "HEAD"]).unwrap().trim().to_string()
}

/// #1292: the user's main checkout stood a day behind, and tasks began on
/// it — and took bugs fixed since for bugs of `main` (#1271).
#[test]
fn a_dispatchers_task_starts_from_the_fresh_remote_line_not_the_lagging_main() {
    let (remote, checkout, new) = super::start::tests::lagging("hub-fresh");
    let old = head_of(&checkout);
    let mut w = World::new(scratch());
    let id = task_in(&mut w, &checkout);
    let cwd = cwd_of(&w, id);
    assert!(Tree::of(&cwd).is_some(), "in a worktree: {cwd:?}");
    assert_eq!(head_of(&cwd), new, "from origin/main fetched now, not the checkout's main {old}");
    assert_eq!(head_of(&checkout), old, "the user's checkout is left as it is");
    assert_eq!(w.ask(Request::say(id, "сделай")), Message::Ok);
    let told = w.fakes.lock().unwrap().configs[0].instructions.clone().unwrap_or_default();
    assert!(told.contains(&format!("It starts from origin/main {}", &new[..8])), "the agent is told where it starts: {told}");
    for d in [&remote, &checkout] {
        let _ = std::fs::remove_dir_all(d);
    }
}

#[test]
fn a_task_whose_fetch_failed_says_in_its_chat_where_it_started() {
    let (remote, checkout, _) = super::start::tests::lagging("hub-offline");
    let fetched = super::git::git(&checkout, ["rev-parse", "origin/main"]).unwrap().trim().to_string();
    super::git::git(&checkout, ["remote", "set-url", "origin", "/nonexistent/nova-hub-offline.git"]).unwrap();
    let mut w = World::new(scratch());
    let id = task_in(&mut w, &checkout);
    assert_eq!(head_of(&cwd_of(&w, id)), fetched, "the line as last fetched");
    let said: Vec<String> = w.hub.sessions[&id]
        .journal
        .entries()
        .iter()
        .filter_map(|e| match &e.item {
            nova_agent::wire::Item::Agent { event: nova_agent::Event::Error(text) } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let line = format!("origin/main {}", &fetched[..8]);
    assert!(said.iter().any(|t| t.contains(&line) && t.contains("git fetch")), "said in the task's chat: {said:?}");
    assert_eq!(w.ask(Request::say(id, "сделай")), Message::Ok);
    let told = w.fakes.lock().unwrap().configs[0].instructions.clone().unwrap_or_default();
    assert!(told.contains("failed") && told.contains(&line), "and to its agent: {told}");
    for d in [&remote, &checkout] {
        let _ = std::fs::remove_dir_all(d);
    }
}
