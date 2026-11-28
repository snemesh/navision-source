// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat reopened from the archive that removed its worktree, on real
//! git repositories in temporary folders: the worktree is made again
//! where it was (from its branch when one was left), the chat says so,
//! and where git cannot, the chat goes on in the repository.

use super::super::git::tests::{commit, repo_at};
use crate::hub::world::World;
use crate::journal::tests::scratch;
use nova_agent::{
    projects::{Archive, Project},
    wire::{Base, Item, Message, Request, Role},
    worktree::{Back, Tree, TreeBack},
    Autonomy, Event, Provider, Tool,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A chat in a worktree of its own in `repo`, in project `project` if given.
fn chat(w: &mut World, repo: &Path, project: Option<&str>) -> (u64, PathBuf) {
    let cwd = repo.to_string_lossy().into_owned();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id } = w.ask(create) else { panic!() };
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok);
    if let Some(project) = project {
        assert_eq!(w.ask(Request::JoinProject { id, project: project.into() }), Message::Ok);
    }
    (id, PathBuf::from(&w.hub.list().into_iter().find(|i| i.id == id).unwrap().cwd))
}

/// Reopen `id` and wait until its worktree is looked at.
fn reopen(w: &mut World, id: u64) {
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    while w.hub.preparing.contains_key(&id) {
        w.next();
    }
}

fn said(w: &World, id: u64) -> Vec<Item> {
    w.hub.sessions[&id].journal.entries().iter().map(|e| e.item.clone()).collect()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn a_chat_whose_empty_worktree_went_gets_it_again_where_it_was() {
    let repo = repo_at("restore-fresh");
    let mut w = World::new(scratch());
    let (id, cwd) = chat(&mut w, &repo, None);
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists(), "nothing in it: it went with its branch");
    reopen(&mut w, id);
    let tree = Tree::of(&cwd).unwrap();
    assert!(cwd.join("a.txt").exists(), "made again at its path");
    assert_eq!(git(&cwd, &["branch", "--show-current"]), tree.branch());
    assert_eq!(w.hub.sessions[&id].info.cwd, cwd.to_string_lossy(), "the chat's folder, and so its CLI session, stay");
    let items = said(&w, id);
    let card = items.iter().rev().find_map(|i| match i {
        Item::Agent { event: Event::ToolFinished { ok: true, output, .. } } => Some(output.clone()),
        _ => None,
    });
    assert!(card.as_deref().is_some_and(|o| o.contains("создано заново") && o.contains(&tree.branch())), "{items:?}");
    let adds = |i: &Item| {
        matches!(i, Item::Agent { event: Event::ToolStarted { tool: Tool::Command { command, .. }, .. } } if command.starts_with("git worktree add"))
    };
    assert!(items.iter().any(adds), "{items:?}");
    assert!(w.hub.preparing_refusal(&Request::say(id, "дальше")).is_none(), "its messages go again");
    // Closed again with nothing done: it goes again, as the first time.
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists());
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn pushed_work_comes_back_from_its_branch_with_its_commits() {
    let repo = repo_at("restore-branch");
    let remote = repo.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(&remote).status().unwrap().success());
    git(&repo, &["remote", "add", "origin", &remote.to_string_lossy()]);
    let mut w = World::new(scratch());
    let archive = Archive { delete_branch: false, ..Archive::default() };
    let project = Project { name: "Магазин".into(), folders: vec![repo.to_string_lossy().into_owned()], archive, ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let (id, cwd) = chat(&mut w, &repo, Some(&project.id));
    commit(&cwd, "feature.txt");
    git(&cwd, &["push", "-q", "origin", "HEAD"]);
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists(), "pushed: it went, its branch stayed");
    reopen(&mut w, id);
    assert!(cwd.join("feature.txt").exists(), "its work is there again");
    let tree = Tree::of(&cwd).unwrap();
    assert_eq!(super::super::git::held(&tree), super::super::git::Held::Commits(1), "its start is where it left main");
    let items = said(&w, id);
    assert!(items.iter().any(|i| matches!(i, Item::Agent { event: Event::ToolFinished { ok: true, output, .. } } if output.contains("из ветки"))), "{items:?}");
    // Closed again: pushed, it goes, and its branch stays.
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists());
    git(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{}", tree.branch())]);
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&remote).unwrap();
}

#[test]
fn where_git_cannot_the_chat_goes_on_in_the_repository_and_says_so() {
    let repo = repo_at("restore-fail");
    let mut w = World::new(scratch());
    let (id, cwd) = chat(&mut w, &repo, None);
    w.hub.sessions.get_mut(&id).unwrap().info.agent_session = Some("old".into());
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    std::fs::remove_dir_all(repo.join(".git")).unwrap();
    reopen(&mut w, id);
    let info = &w.hub.sessions[&id].info;
    assert_eq!((Path::new(&info.cwd), info.agent_session.as_deref()), (repo.as_path(), None), "in the repository, a new conversation");
    assert!(!cwd.exists());
    let items = said(&w, id);
    let told = |i: &Item| matches!(i, Item::Agent { event: Event::Error(e) } if e.contains("не вернулось") && e.contains(&*repo.to_string_lossy()));
    assert!(items.iter().any(told), "{items:?}");
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn the_dispatcher_bringing_a_task_back_hears_what_became_of_its_worktree() {
    let repo = repo_at("restore-report");
    let mut w = World::new(scratch());
    let project = Project { name: "Отчёт".into(), folders: vec![repo.to_string_lossy().into_owned()], ..Project::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let dispatcher = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: Some(project.id.clone()) };
    let Message::Created { id: d } = w.ask(dispatcher) else { panic!() };
    w.fakes.lock().unwrap().pid = Some(400);
    w.ask(Request::say(d, "привет"));
    let (id, cwd) = chat(&mut w, &repo, Some(&project.id));
    let tree = Tree::of(&cwd).unwrap();
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists(), "nothing in it: it went with its branch");
    let tools = w.client.clone().behind(crate::doors::Door::Dispatcher).with_chain(vec![777, 400]);
    let answer = w.ask_as(&tools, Request::Reopen { id, report: true });
    let back = TreeBack { path: cwd.to_string_lossy().into_owned(), branch: tree.branch(), how: Back::Fresh };
    assert_eq!(answer, Message::Reopened { id, tree: Some(back) }, "the answer waits for the worktree and names it");
    assert!(cwd.exists() && !w.hub.preparing.contains_key(&id));
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_cli_that_cannot_start_in_a_gone_folder_names_the_folder() {
    let gone = std::env::temp_dir().join(format!("nova-gone-{}", std::process::id()));
    let err = std::io::Error::from(std::io::ErrorKind::NotFound);
    let said = crate::hub::agents::start_failed("Claude", &gone.to_string_lossy(), &err);
    assert!(said.contains("нет папки чата") && said.contains(&*gone.to_string_lossy()), "{said}");
    let here = std::env::temp_dir();
    assert!(crate::hub::agents::start_failed("Claude", &here.to_string_lossy(), &err).starts_with("cannot start Claude: "));
}
