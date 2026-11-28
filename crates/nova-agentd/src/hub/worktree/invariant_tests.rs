// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The invariant of the worktrees, as a property over every path that
//! destroys something of a checkout (#1119): **the worktree, the branch and
//! the build of an open session are never removed.** Each case below runs
//! one destructive path — the archive's tidy with a command (its tree going
//! with its branch, or kept and losing its build), «Удалить навсегда», a
//! sweep of «Освободить место» that looked before the chat came back —
//! interleaved with «Вернуть» and new work in the tree, and checks that the
//! work, its branch and its build are still there after the path is done.

use super::git::tests::{commit, repo_at};
use crate::hub::world::World;
use crate::journal::tests::scratch;
use nova_agent::{
    projects::{Archive, Project},
    wire::{Base, Item, Message, Request, Role},
    worktree::Tree,
    Autonomy, Event, Provider,
};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use super::super::reclaim::{sweep, Found, Look, Scope, Source, Targets};

fn project(w: &mut World, repo: &Path, archive: Archive) {
    let p = Project { name: "Магазин".into(), folders: vec![repo.to_string_lossy().into_owned()], archive, ..Project::default() };
    assert!(matches!(w.ask(Request::SaveProject { project: Box::new(p) }), Message::Project { .. }));
}

/// A chat in a worktree of its own in `repo`.
fn chat(w: &mut World, repo: &Path) -> (u64, PathBuf) {
    let cwd = repo.to_string_lossy().into_owned();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id } = w.ask(create) else { panic!() };
    assert_eq!(w.ask(Request::Isolate { id, base: Base::Head }), Message::Ok);
    (id, PathBuf::from(&w.hub.sessions[&id].info.cwd))
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(dir).args(args);
    cmd.env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t");
    let out = cmd.output().unwrap();
    let text = String::from_utf8_lossy(if out.status.success() { &out.stdout } else { &out.stderr }).trim().to_string();
    if out.status.success() { Ok(text) } else { Err(text) }
}

/// A repository with a remote the chat's work is pushed to: the archive
/// removes pushed work with its branch by default.
fn with_remote(name: &str) -> (PathBuf, PathBuf) {
    let repo = repo_at(name);
    let remote = repo.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    assert!(Command::new("git").args(["init", "-q", "--bare"]).arg(&remote).status().unwrap().success());
    git(&repo, &["remote", "add", "origin", &remote.to_string_lossy()]).unwrap();
    (repo, remote)
}

/// A command on archive that waits for the test: the chat comes back
/// while it runs.
fn waiting(repo: &Path) -> (String, PathBuf) {
    let go = repo.with_extension("go");
    let _ = std::fs::remove_file(&go);
    (format!("while [ ! -e {} ]; do sleep 0.02; done; echo cleaned", go.display()), go)
}

/// Take the hub's messages in until the archive's tidy of reopened
/// session `id` is over: its card ended, nothing is held or looked at.
fn tidied(w: &mut World, id: u64) {
    // The session's own card: each run of the command has one, named after its session.
    let call = format!("archive-{id}-");
    let card = |e: &nova_agent::wire::Entry| matches!(&e.item, Item::Agent { event: Event::ToolFinished { id, .. } } if id.starts_with(&call));
    let ended = |w: &World| w.hub.sessions[&id].journal.entries().iter().any(card);
    while !ended(w) || w.hub.leases.busy() || w.hub.preparing.contains_key(&id) {
        w.next();
    }
}

/// Take the hub's messages in until nothing is held for removal.
fn let_go(w: &mut World) {
    while w.hub.leases.busy() {
        w.next();
    }
}

/// Reopen `id` and wait until its worktree is looked at (or made again).
fn reopen(w: &mut World, id: u64) {
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    while w.hub.preparing.contains_key(&id) {
        w.next();
    }
}

/// The chat's new work: a file committed after it came back, and one not
/// committed at all.
fn work_after_return(cwd: &Path) -> String {
    commit(cwd, "after-return.txt");
    std::fs::write(cwd.join("draft.txt"), "not committed\n").unwrap();
    git(cwd, &["rev-parse", "HEAD"]).unwrap()
}

/// What must hold for open session `id` whose tree is `cwd`: its folder,
/// its work, its branch at the commit made after it came back.
fn intact(w: &World, id: u64, cwd: &Path, head: &str) {
    assert!(w.hub.sessions.contains_key(&id), "the chat is open");
    assert!(cwd.join("after-return.txt").exists(), "the commit made after «Вернуть» is in the tree");
    assert!(cwd.join("draft.txt").exists(), "so is the work not committed");
    let branch = Tree::of(cwd).unwrap().branch();
    assert_eq!(git(cwd, &["rev-parse", &format!("refs/heads/{branch}")]).as_deref(), Ok(head), "the branch is there, at the new commit");
}

#[test]
fn pushed_work_reopened_while_the_command_runs_keeps_its_tree_and_branch() {
    let (repo, remote) = with_remote("inv-pushed");
    let mut w = World::new(scratch());
    let (command, go) = waiting(&repo);
    project(&mut w, &repo, Archive { command, ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo);
    commit(&cwd, "feature.txt");
    git(&cwd, &["push", "-q", "origin", "HEAD"]).unwrap();
    assert_eq!(w.ask(Request::Close { id }), Message::Ok, "pushed: it is to go, with its branch");
    reopen(&mut w, id);
    let head = work_after_return(&cwd);
    std::fs::write(&go, "").unwrap();
    tidied(&mut w, id);
    intact(&w, id, &cwd, &head);
    let _ = std::fs::remove_file(&go);
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&remote).unwrap();
}

#[test]
fn an_empty_tree_reopened_while_the_command_runs_stays() {
    let repo = repo_at("inv-empty");
    let mut w = World::new(scratch());
    let (command, go) = waiting(&repo);
    project(&mut w, &repo, Archive { command, ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo);
    assert_eq!(w.ask(Request::Close { id }), Message::Ok, "nothing in it: it is to go");
    reopen(&mut w, id);
    let head = work_after_return(&cwd);
    std::fs::write(&go, "").unwrap();
    tidied(&mut w, id);
    intact(&w, id, &cwd, &head);
    let _ = std::fs::remove_file(&go);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_kept_tree_reopened_while_the_command_runs_keeps_its_build() {
    let repo = repo_at("inv-build");
    let mut w = World::new(scratch());
    let (command, go) = waiting(&repo);
    project(&mut w, &repo, Archive { command, ..Archive::default() });
    let (id, cwd) = chat(&mut w, &repo);
    commit(&cwd, "Cargo.toml");
    std::fs::create_dir_all(cwd.join("target/debug")).unwrap();
    std::fs::write(cwd.join("target/debug/big"), vec![0u8; 4096]).unwrap();
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }), "work not pushed: kept, and its build is to go");
    reopen(&mut w, id);
    let head = work_after_return(&cwd);
    std::fs::write(&go, "").unwrap();
    tidied(&mut w, id);
    intact(&w, id, &cwd, &head);
    assert!(cwd.join("target/debug/big").exists(), "the build of a chat at work stays");
    let _ = std::fs::remove_file(&go);
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn erased_and_reopened_at_once_is_one_or_the_other() {
    let repo = repo_at("inv-erase");
    let mut w = World::new(scratch());
    let (id, cwd) = chat(&mut w, &repo);
    commit(&cwd, "feature.txt");
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }));
    // Both read the closed session before either acts on it.
    let client = w.client.clone();
    let (deleted_tx, deleted) = mpsc::channel();
    let (reopened_tx, reopened) = mpsc::channel();
    w.hub.handle(&client, Request::Delete { id }, deleted_tx, w.now);
    w.hub.handle(&client, Request::reopen(id), reopened_tx, w.now);
    let (mut d, mut r) = (None, None);
    while d.is_none() || r.is_none() {
        d = d.or_else(|| deleted.try_recv().ok());
        r = r.or_else(|| reopened.try_recv().ok());
        if d.is_none() || r.is_none() {
            w.next();
        }
    }
    let_go(&mut w);
    w.hub.store.sync();
    let open = w.hub.sessions.contains_key(&id);
    let on_disk = w.dir.join(format!("{id}.json")).exists();
    match (d.unwrap(), r.unwrap()) {
        (Message::Deleted { .. }, Message::Error { .. }) => assert!(!open && !on_disk, "erased: not open, not on the disk"),
        (Message::Error { .. }, Message::Ok) => {
            assert!(open && on_disk && cwd.join("feature.txt").exists(), "reopened: open, its tree and work there");
        }
        other => panic!("both or neither: {other:?}; open {open}, on disk {on_disk}, tree {}", cwd.exists()),
    }
    let _ = std::fs::remove_dir_all(&repo);
}

/// A source of «Освободить место» that stops right before it asks for the
/// lease on what it removes: the chat comes back in that moment, after
/// the sweep's last look.
struct Paused {
    inner: Box<dyn Source>,
    at: mpsc::Sender<()>,
    go: std::sync::Mutex<mpsc::Receiver<()>>,
}

impl Source for Paused {
    fn kind(&self) -> nova_agent::reclaim::Kind {
        self.inner.kind()
    }
    fn find(&self, scope: &Scope, look: &mut Look) {
        self.inner.find(scope, look)
    }
    fn size(&self, f: &Found) -> u64 {
        self.inner.size(f)
    }
    fn guards(&self, f: &Found) -> PathBuf {
        let _ = self.at.send(());
        let _ = self.go.lock().unwrap().recv();
        self.inner.guards(f)
    }
    fn remove(&self, f: &Found, lease: &super::Lease) -> Result<(), String> {
        self.inner.remove(f, lease)
    }
}

#[test]
fn a_sweep_whose_last_look_was_before_the_chat_came_back_removes_nothing_of_it() {
    let repo = repo_at("inv-reclaim");
    let mut w = World::new(scratch());
    let (id, cwd) = chat(&mut w, &repo);
    commit(&cwd, "Cargo.toml");
    std::fs::create_dir_all(cwd.join("target/debug")).unwrap();
    std::fs::write(cwd.join("target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n").unwrap();
    std::fs::write(cwd.join("target/debug/big"), vec![0u8; 4096]).unwrap();
    project(&mut w, &repo, Archive { clean_build: false, ..Archive::default() });
    assert!(matches!(w.ask(Request::Close { id }), Message::Kept { .. }));
    // The build of the archived chat's kept tree may go: chosen from a look.
    let mut scope = w.hub.reclaim_scope();
    scope.repos = vec![super::git::repo(&repo).unwrap().unwrap().main];
    let (at, paused) = mpsc::channel();
    let (go, wait) = mpsc::channel();
    let sources: Vec<Box<dyn Source>> = vec![Box::new(Paused { inner: Box::new(Targets), at, go: std::sync::Mutex::new(wait) })];
    let chosen = vec![nova_agent::reclaim::id(nova_agent::reclaim::Kind::Target, &cwd.join("target").to_string_lossy(), None)];
    let gate = w.hub.gate();
    let swept = std::thread::spawn(move || sweep(&sources, &scope, Some(&chosen), &gate));
    paused.recv().unwrap();
    // Looked at and found free; now the chat comes back and builds there.
    reopen(&mut w, id);
    let head = work_after_return(&cwd);
    go.send(()).unwrap();
    while !swept.is_finished() {
        w.next_for(std::time::Duration::from_millis(20));
    }
    let report = swept.join().unwrap();
    assert!(report.removed.is_empty(), "nothing of an open chat: {report:?}");
    assert_eq!(report.failed.len(), 1, "and it says why: {report:?}");
    intact(&w, id, &cwd, &head);
    assert!(cwd.join("target/debug/big").exists(), "its build stays");
    assert!(!w.hub.leases.busy());
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn a_chat_back_while_its_tree_is_leased_waits_and_then_gets_it_made_again() {
    let repo = repo_at("inv-parked");
    let mut w = World::new(scratch());
    let (id, cwd) = chat(&mut w, &repo);
    assert_eq!(w.ask(Request::Close { id }), Message::Ok);
    assert!(!cwd.exists(), "empty: it went");
    // Something is removing there right now (a sweep of its branch).
    let (tx, granted) = mpsc::channel();
    w.hub.on_lease(cwd.clone(), None, tx);
    assert_eq!(granted.recv().unwrap(), Ok(()));
    assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
    assert!(w.hub.preparing.contains_key(&id), "its worktree waits for the lease");
    assert!(matches!(w.ask(Request::say(id, "дальше")), Message::Error { .. }), "and so do its messages");
    assert!(!cwd.exists(), "nothing is made under a lease");
    w.hub.on_removed(cwd.clone());
    while w.hub.preparing.contains_key(&id) {
        w.next();
    }
    assert!(cwd.join("a.txt").exists(), "made again once the lease is let go");
    assert_eq!(w.ask(Request::say(id, "дальше")), Message::Ok);
    std::fs::remove_dir_all(&repo).unwrap();
}
