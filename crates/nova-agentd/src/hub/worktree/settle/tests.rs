// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The archive's tidying through the hub, on real git repositories in
//! temporary folders: the project's command runs in the worktree and its
//! card lands in the archived chat, the close is answered before it ends,
//! and pushed work goes only when the project says so.

use super::super::git::tests::{commit, repo_at};
use crate::hub::world::World;
use crate::journal::tests::scratch;
use nova_agent::{
    projects::{Archive, Project},
    wire::{Base, Item, Message, NoticeKind, Request, Role},
    worktree::Tree,
    Autonomy, Event, Provider, Tool,
};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A project over `repo` doing `archive`.
fn project(w: &mut World, repo: &Path, archive: Archive) -> String {
    let p = Project { name: "Магазин".into(), folders: vec![repo.to_string_lossy().into_owned()], archive, ..Project::default() };
    match w.ask(Request::SaveProject { project: Box::new(p) }) {
        Message::Project { project } => project.id,
        other => panic!("{other:?}"),
    }
}

/// A chat in a worktree of its own in `repo`; `join`: it joins the project.
fn chat(w: &mut World, repo: &Path, join: Option<&str>) -> (u64, PathBuf) {
    let cwd = repo.to_string_lossy().into_owned();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id } = w.ask(create) else { panic!() };
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok);
    if let Some(project) = join {
        assert_eq!(w.ask(Request::JoinProject { id, project: project.into() }), Message::Ok);
    }
    let cwd = PathBuf::from(&w.hub.list().into_iter().find(|i| i.id == id).unwrap().cwd);
    assert!(Tree::of(&cwd).is_some());
    (id, cwd)
}

/// Take the hub's messages in until session `id`'s command has ended.
fn settled(w: &mut World, id: u64) {
    while w.hub.settling.0.contains_key(&id) || w.hub.sessions.get(&id).is_some_and(|s| s.journal.entries().iter().all(|e| !finished(&e.item))) {
        w.next();
    }
}

fn finished(item: &Item) -> bool {
    matches!(item, Item::Agent { event: Event::ToolFinished { .. } })
}

/// The command's card in session `id`'s journal on disk: its command,
/// folder, whether it ended well, and its output.
fn card(w: &World, id: u64) -> (String, String, bool, String) {
    let journal = w.hub.store.reload(id);
    let items: Vec<&Item> = journal.entries().iter().map(|e| &e.item).collect();
    let Some(Item::Agent { event: Event::ToolStarted { tool: Tool::Command { command, cwd }, .. } }) = items.iter().rev().nth(1) else { panic!("{items:?}") };
    let Some(Item::Agent { event: Event::ToolFinished { ok, output, .. } }) = items.last() else { panic!("{items:?}") };
    (command.clone(), cwd.clone().unwrap_or_default(), *ok, output.clone())
}

fn git(dir: &Path, args: &[&str]) -> bool {
    Command::new("git").arg("-C").arg(dir).args(args).output().unwrap().status.success()
}

#[test]
fn the_command_runs_in_the_worktree_and_its_card_stays_in_the_archived_chat() {
    let repo = repo_at("settle-run");
    let mut w = World::new(scratch());
    let out = repo.with_extension("pwd");
    let command = format!("echo cleaned; printf '%s %s' \"$PWD\" \"$NOVA_BRANCH\" > {}", out.display());
    let p = project(&mut w, &repo, Archive { command: command.clone(), ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo, Some(&p));
    assert_eq!(w.ask(Request::Close { id }), Message::Ok, "nothing done in it: it goes");
    settled(&mut w, id);
    assert!(!cwd.exists(), "removed after the command");
    let branch = format!("nova/{}", cwd.file_name().unwrap().to_string_lossy());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), format!("{} {branch}", cwd.display()), "run in the worktree, told its branch");
    let (said, folder, ok, output) = card(&w, id);
    assert_eq!((said.as_str(), Path::new(&folder), ok), (command.as_str(), cwd.as_path(), true));
    assert!(output.starts_with("cleaned\n") && output.ends_with("[Рабочее дерево удалено]"), "{output}");
    assert!(w.hub.settling.0.is_empty(), "nothing is held after it");
    let _ = std::fs::remove_file(&out);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn the_close_is_answered_before_the_command_ends_and_a_failure_is_told() {
    let repo = repo_at("settle-fail");
    let mut w = World::new(scratch());
    let (tx, notices) = std::sync::mpsc::sync_channel(64);
    let watcher = crate::server::Client::new(90, tx, None);
    w.ask_as(&watcher, Request::Watch);
    // The command waits for the test: the close must be answered first.
    let go = repo.with_extension("go");
    let command = format!("while [ ! -e {} ]; do sleep 0.02; done; echo 'error: target is busy'; exit 3", go.display());
    // No project joined: the project whose folder holds the repository.
    project(&mut w, &repo, Archive { command, ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo, None);
    commit(&cwd, "feature.txt");
    let Message::Kept { why, .. } = w.ask(Request::Close { id }) else { panic!() };
    assert!(why.contains("1 коммит"), "{why}");
    assert!(w.hub.settling.0.contains_key(&id), "the command still runs");
    std::fs::write(&go, "").unwrap();
    settled(&mut w, id);
    let (_, _, ok, output) = card(&w, id);
    assert!(!ok && output.starts_with("При архиве «") && output.contains("(код 3)\nerror: target is busy\n"), "{output}");
    assert_eq!(output.matches("error: target is busy").count(), 1, "what it said, once: {output}");
    // The project's dispatcher, made with it, took a number before the chat.
    assert!(output.ends_with(&format!("[Рабочее дерево оставлено: 1 коммит на ветке nova/s{id}, не отправлено: 1 коммит]")), "{output}");
    assert!(cwd.join("feature.txt").exists(), "kept with its work");
    let heard: Vec<nova_agent::wire::Notice> = notices
        .try_iter()
        .filter_map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Notice { notice } if notice.kind != NoticeKind::Over => Some(notice),
            _ => None,
        })
        .collect();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!((heard[0].id, heard[0].kind), (id, NoticeKind::Failed));
    assert!(heard[0].text.contains("(код 3): error: target is busy"), "{}", heard[0].text);
    assert_eq!(heard[0].title, format!("Чат на ветке nova/s{id}"), "a chat with no name yet is named by its branch");
    let _ = std::fs::remove_file(&go);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn pushed_work_goes_unless_the_project_says_not_and_its_branch_stays_when_asked() {
    let repo = repo_at("settle-pushed");
    let remote = repo.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(&remote).status().unwrap().success());
    assert!(git(&repo, &["remote", "add", "origin", &remote.to_string_lossy()]));
    let mut w = World::new(scratch());
    let p = project(&mut w, &repo, Archive { remove_pushed: false, ..Archive::default() });
    let pushed = |w: &mut World| {
        let (id, cwd) = chat(w, &repo, Some(&p));
        commit(&cwd, &format!("f{id}.txt"));
        assert!(git(&cwd, &["push", "-q", "origin", "HEAD"]));
        (id, cwd)
    };
    // Switched off: pushed or not, work keeps it.
    let (id, cwd) = pushed(&mut w);
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }));
    assert!(cwd.exists());
    // As it comes: pushed work goes; with its branch kept it stays; work not pushed stays.
    let archive = Archive { delete_branch: false, ..Archive::default() };
    let project = Project { id: p.clone(), name: "Магазин".into(), folders: vec![repo.to_string_lossy().into_owned()], archive, ..Project::default() };
    assert!(matches!(w.ask(Request::SaveProject { project: Box::new(project) }), Message::Project { .. }));
    let (id, cwd) = pushed(&mut w);
    let branch = Tree::of(&cwd).unwrap().branch();
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists(), "pushed: it goes");
    assert!(git(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]), "its branch stays");
    let (id, cwd) = pushed(&mut w);
    commit(&cwd, "later.txt");
    let Message::Kept { why, .. } = w.ask(Request::Close { id }) else { panic!() };
    assert!(why.ends_with("не отправлено: 1 коммит"), "{why}");
    assert!(cwd.exists());
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&remote).unwrap();
}

#[test]
fn a_chat_reopened_while_its_command_runs_stops_it_and_the_card_says_so() {
    let repo = repo_at("settle-reopen");
    let mut w = World::new(scratch());
    let go = repo.with_extension("go");
    let command = format!("while [ ! -e {} ]; do sleep 0.02; done; echo done", go.display());
    let p = project(&mut w, &repo, Archive { command, ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo, Some(&p));
    commit(&cwd, "feature.txt");
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }));
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    assert!(!w.hub.settling.0.contains_key(&id), "the chat writes its journal again");
    w.ask(Request::Attach { id, after: 0 });
    std::fs::write(&go, "").unwrap();
    settled(&mut w, id);
    let seen = w.seen();
    let said = "[Рабочее дерево оставлено: остановлено: чат вернули из архива]";
    let stopped = |item: &Item| match item {
        Item::Agent { event: Event::ToolFinished { ok: false, output, .. } } => !output.contains("done") && output.ends_with(said),
        _ => false,
    };
    assert!(seen.iter().any(|e| stopped(&e.item)), "{seen:?}");
    assert!(cwd.join("feature.txt").exists(), "its tree and work stay");
    let _ = std::fs::remove_file(&go);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn by_default_pushed_work_goes_with_its_branch_and_a_reopened_chat_has_it_back_from_the_remote() {
    let repo = repo_at("settle-default");
    let remote = repo.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(&remote).status().unwrap().success());
    assert!(git(&repo, &["remote", "add", "origin", &remote.to_string_lossy()]));
    let mut w = World::new(scratch());
    let p = project(&mut w, &repo, Archive::default());
    let (id, cwd) = chat(&mut w, &repo, Some(&p));
    let branch = Tree::of(&cwd).unwrap().branch();
    commit(&cwd, "feature.txt");
    assert!(git(&cwd, &["push", "-q", "origin", "HEAD"]));
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists(), "pushed: it goes");
    assert!(!git(&repo, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]), "its branch, safe on the remote, goes too");
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    w.next();
    assert!(cwd.join("feature.txt").exists(), "made again from the remote's branch: the work is there");
    // Work no remote has: the branch is not dropped.
    let (id, cwd) = chat(&mut w, &repo, Some(&p));
    commit(&cwd, "local.txt");
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }));
    assert!(cwd.exists());
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&remote).unwrap();
}

#[test]
fn a_kept_worktree_loses_its_build_and_keeps_its_work() {
    let repo = repo_at("settle-build");
    let mut w = World::new(scratch());
    let p = project(&mut w, &repo, Archive::default());
    let (id, cwd) = chat(&mut w, &repo, Some(&p));
    commit(&cwd, "feature.txt");
    commit(&cwd, "Cargo.toml");
    std::fs::create_dir_all(cwd.join("target/debug")).unwrap();
    std::fs::write(cwd.join("target/debug/big"), vec![0u8; 4096]).unwrap();
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }));
    for _ in 0..200 {
        if !cwd.join("target").exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(!cwd.join("target").exists(), "the build went");
    assert!(cwd.join("feature.txt").exists(), "the work stayed");
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn closing_a_review_in_the_parents_worktree_leaves_the_worktree_to_the_parent() {
    let repo = repo_at("settle-shared");
    let mut w = World::new(scratch());
    let (parent, cwd) = chat(&mut w, &repo, None);
    let create = Request::Create {
        provider: Provider::CLAUDE,
        cwd: cwd.to_string_lossy().into_owned(),
        model: None,
        autonomy: Autonomy::Plan,
        profile: None,
        role: Role::Chat,
        parent: None,
    };
    let Message::Created { id: review } = w.ask(create) else { panic!("create") };
    assert_eq!(w.ask(Request::Close { id: review }), Message::Ok);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(cwd.exists(), "the parent still works in it");
    assert_eq!(w.ask(Request::Close { id: parent }), Message::Ok);
    for _ in 0..200 {
        if !cwd.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(!cwd.exists(), "the last session out takes a clean worktree with it");
    std::fs::remove_dir_all(&repo).unwrap();
}

/// A chat brought back and archived again while its first command still ends (it takes its time to stop): the
/// first command's end is not the end of the second's bookkeeping, which lasts while the second runs.
#[test]
fn a_second_archive_keeps_its_own_command_tracked_when_the_first_one_ends() {
    use std::time::Duration;
    let repo = repo_at("settle-reclose");
    let marks = repo.with_extension("marks");
    let _ = std::fs::remove_dir_all(&marks);
    std::fs::create_dir_all(&marks).unwrap();
    let d = marks.display();
    // The first run ignores its stop and waits for go1, the second waits for go2.
    let wait = "while [ ! -e $g ]; do sleep 0.02; done; echo cleaned";
    let command = format!("trap '' TERM; if mkdir {d}/first 2>/dev/null; then g={d}/go1; else g={d}/go2; fi; {wait}");
    let mut w = World::new(scratch());
    let name = project(&mut w, &repo, Archive { command, ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo, Some(&name));
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    // A short step, not a limit: until the first command has started.
    for _ in 0..400 {
        if marks.join("first").exists() {
            break;
        }
        w.next_for(Duration::from_millis(25));
    }
    assert!(marks.join("first").exists() && w.hub.settling.has(id), "the first command runs");
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    while w.hub.preparing.contains_key(&id) {
        w.next();
    }
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(w.hub.settling.has(id), "the second command runs");
    std::fs::write(marks.join("go1"), "").unwrap();
    while w.next_for(Duration::from_millis(1500)) {}
    let tracked = w.hub.settling.has(id);
    std::fs::write(marks.join("go2"), "").unwrap();
    while w.next_for(Duration::from_millis(1500)) {}
    let still = w.hub.settling.has(id);
    for dir in [&marks, &cwd, &repo] {
        let _ = std::fs::remove_dir_all(dir);
    }
    assert!(tracked, "the second command still runs, yet the first one's end removed its bookkeeping");
    assert!(!still, "its own end removes it");
}
