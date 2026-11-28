// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Archiving once done, through the hub: on real git repositories in
//! temporary folders, stand-in agents and pull requests a test sets.

use crate::doors::Door;
use crate::hub::world::{approval, World};
use crate::hub::worktree::git::tests::{commit, repo_at};
use crate::journal::tests::scratch;
use nova_agent::{
    finished::DoneCheck,
    wire::{Base, Message, Request, Role},
    work::{Pull, PullSource, PullState},
    Autonomy, Event, Provider,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
};

/// The pull requests as the test sets them now.
struct Pulls(Mutex<Vec<Pull>>);

impl PullSource for Pulls {
    fn pulls(&self, _dir: &Path) -> Result<Vec<Pull>, String> {
        Ok(self.0.lock().unwrap().clone())
    }
}

fn run(dir: &Path, args: &[&str]) {
    let who = [("GIT_AUTHOR_NAME", "t"), ("GIT_AUTHOR_EMAIL", "t@t"), ("GIT_COMMITTER_NAME", "t"), ("GIT_COMMITTER_EMAIL", "t@t")];
    let out = Command::new("git").arg("-C").arg(dir).args(args).envs(who).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn listed(w: &World, id: u64) -> bool {
    w.hub.list().iter().any(|i| i.id == id)
}

fn cwd_of(w: &World, id: u64) -> PathBuf {
    PathBuf::from(&w.hub.list().into_iter().find(|i| i.id == id).unwrap().cwd)
}

fn held(m: Message) -> DoneCheck {
    match m {
        Message::DoneCheck { check } => check,
        other => panic!("not a check: {other:?}"),
    }
}

/// The system's dispatcher, made and at its first word: its door.
fn system_door(w: &mut World) -> (u64, crate::server::Client) {
    let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
    (id, w.client.clone().behind(Door::Dispatcher))
}

#[test]
fn the_users_chat_is_archived_by_the_dispatcher_only_once_nothing_of_its_work_can_be_lost() {
    let repo = repo_at("close-done");
    let remote = repo.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    run(&repo, &["clone", "-q", "--bare", ".", remote.to_str().unwrap()]);
    run(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    run(&repo, &["fetch", "-q", "origin"]);
    run(&repo, &["remote", "set-head", "origin", "main"]);
    let mut w = World::new(scratch());
    let pulls = Arc::new(Pulls(Mutex::new(Vec::new())));
    w.hub.set_pull_source(pulls.clone());
    let (_, door) = system_door(&mut w);
    let cwd = repo.to_string_lossy().into_owned();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id: chat } = w.ask(create) else { panic!() };
    assert_eq!(w.ask(Request::Isolate { id: chat, base: Base::Head }), Message::Ok);
    let cwd = cwd_of(&w, chat);
    let branch = nova_agent::worktree::Tree::of(&cwd).unwrap().branch();
    assert!(matches!(w.ask_as(&door, Request::Brief { id: chat }), Message::Brief { .. }), "the voice reads the user's chat");

    std::fs::write(cwd.join("draft.txt"), "x").unwrap();
    let check = held(w.ask_as(&door, Request::CloseDone { id: chat, check_only: false }));
    assert!(!check.done && check.holds.iter().any(|h| h.starts_with("1 files not committed")), "{check:?}");
    assert!(listed(&w, chat) && cwd.join("draft.txt").exists(), "refused: nothing archived, nothing lost");
    let raw = w.ask_as(&door, Request::Close { id: chat });
    assert!(matches!(&raw, Message::Error { .. }), "never archived unchecked: {raw:?}");

    commit(&cwd, "draft.txt");
    let check = held(w.ask_as(&door, Request::CloseDone { id: chat, check_only: false }));
    assert_eq!(check.holds, [format!("1 commits of branch {branch} are not pushed")], "{check:?}");

    run(&cwd, &["push", "-q", "origin", &branch]);
    let pull = Pull { number: 7, title: String::new(), branch: branch.clone(), state: PullState::Open, draft: false, labels: vec![], merged_as: None };
    *pulls.0.lock().unwrap() = vec![pull];
    let check = held(w.ask_as(&door, Request::CloseDone { id: chat, check_only: false }));
    assert_eq!(check.holds, ["its PR #7 is open, not merged yet"], "{check:?}");

    pulls.0.lock().unwrap()[0].state = PullState::Merged;
    let check = held(w.ask_as(&door, Request::CloseDone { id: chat, check_only: true }));
    assert!(check.done && check.facts.iter().any(|f| f == "its PR #7 is merged"), "{check:?}");
    assert!(listed(&w, chat), "only checked");
    let closed = w.ask_as(&door, Request::CloseDone { id: chat, check_only: false });
    assert!(matches!(closed, Message::Ok | Message::Kept { .. }), "{closed:?}");
    assert!(!listed(&w, chat), "archived");
    // In the archive for the dispatcher, and back as the sidebar's «Вернуть» brings it.
    let Message::Archive { sessions, .. } = w.ask_as(&door, Request::Archive) else { panic!() };
    assert!(sessions.iter().any(|s| s.id == chat), "the dispatcher finds what it archived");
    // The answer waits for its worktree, made again from its pushed branch.
    let back = w.ask_as(&door, Request::Reopen { id: chat, report: true });
    assert!(matches!(back, Message::Reopened { .. }), "{back:?}");
    assert!(listed(&w, chat), "back from the archive");
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&remote).unwrap();
}

#[test]
fn a_chat_at_work_waiting_or_with_a_subtask_at_work_is_never_archived() {
    let mut w = World::new(scratch());
    // The chat's agent and its tools by the tasks' door.
    w.fakes.lock().unwrap().pid = Some(4242);
    let chat = w.create();
    assert_eq!(w.ask(Request::say(chat, "сделай экспорт")), Message::Ok);
    let chat_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
    let task_door = w.client.clone().behind(Door::Task).with_chain(vec![4243, 4242, 1]);
    w.fakes.lock().unwrap().pid = None;
    let check = held(w.ask(Request::CloseDone { id: chat, check_only: false }));
    assert_eq!(check.holds, ["it is at work"], "its turn runs");

    w.agent(approval("p1"));
    let check = held(w.ask(Request::CloseDone { id: chat, check_only: false }));
    assert!(check.holds.iter().any(|h| h == "it waits for the user"), "a permission waits: {check:?}");
    assert_eq!(w.ask(Request::Answer { id: chat, approval: "p1".into(), decision: nova_agent::Decision::Allow }), Message::Ok);

    let (task, provider) = ("ревью".to_string(), Some(Provider::CODEX));
    let sub = Request::Subtask { parent: chat, task, provider, profile: None, model: None, cwd: None, plan: true, key: None, closes: false };
    let Message::Created { id: subtask } = w.ask_as(&task_door, sub) else { panic!() };
    let sub_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
    chat_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    let check = held(w.ask(Request::CloseDone { id: chat, check_only: false }));
    assert_eq!(check.holds, [format!("its subtask {subtask} «ревью»: it is at work")], "its own turn is over, its subtask's is not");
    assert!(listed(&w, chat) && listed(&w, subtask));

    sub_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    // The chat hears its subtask's news and answers it: its turn, then over.
    let check = held(w.ask(Request::CloseDone { id: chat, check_only: true }));
    assert_eq!(check.holds, ["it is at work"], "told of its subtask's end, it works on it");
    chat_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    w.next();
    let check = held(w.ask(Request::CloseDone { id: chat, check_only: true }));
    assert!(check.done && check.holds.is_empty(), "{check:?}");
    assert_eq!(w.ask(Request::CloseDone { id: chat, check_only: false }), Message::Ok);
    assert!(!listed(&w, chat) && !listed(&w, subtask), "archived with its subtask");
}

#[test]
fn a_chat_on_another_model_server_is_seen_by_its_state_only_and_still_judged() {
    let mut w = World::new(scratch());
    let (_, door) = system_door(&mut w);
    let local = w.create_on(Provider::CLAUDE, Some("Шлюз"));
    let brief = w.ask_as(&door, Request::Brief { id: local });
    assert!(matches!(&brief, Message::Error { message } if message.contains("another model server")), "its words stay there: {brief:?}");
    let Message::Sessions { sessions, .. } = w.ask_as(&door, Request::List) else { panic!() };
    let seen = sessions.iter().find(|s| s.id == local).expect("listed by its state");
    assert!(seen.title.is_empty() && seen.agent_session.is_none());
    let check = held(w.ask_as(&door, Request::CloseDone { id: local, check_only: true }));
    assert!(check.done, "nothing at work, outside git: {check:?}");
    let other = w.ask_as(&door, Request::CloseDone { id: 0, check_only: false });
    assert!(matches!(other, Message::Error { .. }), "no such session: {other:?}");
    // Nor a dispatcher, by any door.
    let Message::Created { id: dispatcher } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
    assert!(matches!(w.ask(Request::CloseDone { id: dispatcher, check_only: false }), Message::Error { .. }));
    let task_door = w.client.clone().behind(Door::Task).with_chain(vec![1]);
    assert!(matches!(w.ask_as(&task_door, Request::CloseDone { id: local, check_only: false }), Message::Error { .. }), "the archive is not a task's");
}

#[test]
fn a_chat_in_a_shared_folder_on_another_branch_or_whose_folder_is_gone_is_done_once_its_work_is_merged() {
    let repo = repo_at("close-done-1254");
    let remote = repo.with_extension("remote.git");
    let _ = std::fs::remove_dir_all(&remote);
    run(&repo, &["clone", "-q", "--bare", ".", remote.to_str().unwrap()]);
    run(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
    run(&repo, &["fetch", "-q", "origin"]);
    run(&repo, &["remote", "set-head", "origin", "main"]);
    let mut w = World::new(scratch());
    let pulls = Arc::new(Pulls(Mutex::new(Vec::new())));
    w.hub.set_pull_source(pulls.clone());
    let (_, door) = system_door(&mut w);
    let chat = |w: &mut World| {
        let cwd = repo.to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
        let Message::Created { id } = w.ask(create) else { panic!() };
        id
    };
    let check = |w: &mut World, id: u64| held(w.ask_as(&door, Request::CloseDone { id, check_only: true }));

    // The project's own checkout, clean and all of it in origin/main.
    let shared = chat(&mut w);
    let c = check(&mut w, shared);
    assert!(c.done && c.facts.iter().any(|f| f == "branch main has nothing outside origin/main"), "was: not a worktree of its own: {c:?}");

    // Its worktree moved to another branch, pushed; the PR merged by squash.
    let moved = chat(&mut w);
    assert_eq!(w.ask(Request::Isolate { id: moved, base: Base::Head }), Message::Ok);
    let at = cwd_of(&w, moved);
    run(&at, &["checkout", "-q", "-b", "nova/latency"]);
    commit(&at, "l.txt");
    run(&at, &["push", "-q", "origin", "nova/latency"]);
    let branch = "nova/latency".to_string();
    let open = Pull { number: 1095, title: String::new(), branch, state: PullState::Open, draft: false, labels: vec![], merged_as: None };
    *pulls.0.lock().unwrap() = vec![open];
    let c = check(&mut w, moved);
    assert_eq!(c.holds, ["its PR #1095 is open, not merged yet"], "{c:?}");
    pulls.0.lock().unwrap()[0].state = PullState::Merged;
    let c = check(&mut w, moved);
    assert!(c.done && c.facts.iter().any(|f| f == "its PR #1095 is merged"), "was: another branch is checked out in it: {c:?}");

    // Its worktree deleted by hand after its branch was merged.
    let gone = chat(&mut w);
    assert_eq!(w.ask(Request::Isolate { id: gone, base: Base::Head }), Message::Ok);
    let at = cwd_of(&w, gone);
    let branch = nova_agent::worktree::Tree::of(&at).unwrap().branch();
    commit(&at, "g.txt");
    run(&repo, &["merge", "-q", "--no-ff", "-m", "merge", &branch]);
    run(&repo, &["push", "-q", "origin", "main"]);
    std::fs::remove_dir_all(&at).unwrap();
    let c = check(&mut w, gone);
    assert!(c.done && c.facts.iter().any(|f| f.ends_with(" is gone")), "was: git could not tell what its folder holds: {c:?}");
    assert!(c.facts.contains(&format!("branch {branch} has nothing outside origin/main")), "{c:?}");
    std::fs::remove_dir_all(&repo).unwrap();
    std::fs::remove_dir_all(&remote).unwrap();
}

#[test]
fn a_chat_and_its_subtask_in_one_worktree_do_not_hold_each_other_only_live_work_outside_does() {
    let repo = repo_at("close-done-1277");
    let mut w = World::new(scratch());
    let (_, door) = system_door(&mut w);
    let cwd = repo.to_string_lossy().into_owned();
    let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None };
    let Message::Created { id: chat } = w.ask(create.clone()) else { panic!() };
    assert_eq!(w.ask(Request::Isolate { id: chat, base: Base::Head }), Message::Ok);
    let tree = cwd_of(&w, chat).to_string_lossy().into_owned();
    // Its subtask in its worktree, and a chat of no kin to it there too; all asleep.
    let in_tree = |w: &mut World, parent: Option<u64>| {
        let Message::Created { id } = w.ask(create.clone()) else { panic!() };
        let info = &mut w.hub.sessions.get_mut(&id).unwrap().info;
        (info.cwd, info.parent) = (tree.clone(), parent);
        id
    };
    let (sub, stranger) = (in_tree(&mut w, Some(chat)), in_tree(&mut w, None));
    let check = |w: &mut World, id: u64| held(w.ask_as(&door, Request::CloseDone { id, check_only: true }));
    for id in [chat, sub] {
        let c = check(&mut w, id);
        // Was: «another open session works in its worktree».
        assert!(c.done && c.holds.is_empty(), "{id}: its tree goes whole, a sleeping chat runs nothing there: {c:?}");
    }
    // The stranger at work there now: that is someone else's live work.
    w.ask(Request::say(stranger, "работай"));
    for id in [chat, sub] {
        let c = check(&mut w, id);
        assert_eq!(c.holds, ["another open session works in its worktree"], "{id}: {c:?}");
    }
    std::fs::remove_dir_all(&repo).unwrap();
}

#[test]
fn review_close_done_checks_uncommitted_files_in_a_subtasks_separate_checkout() {
    let mut w = World::new(scratch());
    w.hub.set_pull_source(Arc::new(Pulls(Mutex::new(Vec::new()))));
    let root = w.create();
    let repo = repo_at("review-close-done-child");
    let Message::Created { id: child } = w.ask(Request::Create {
        provider: Provider::CLAUDE, cwd: repo.to_string_lossy().into_owned(), model: None,
        autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: None,
    }) else { panic!("the subtask fixture must exist") };
    w.hub.sessions.get_mut(&child).unwrap().info.parent = Some(root);
    std::fs::write(repo.join("draft.txt"), "unfinished work").unwrap();

    let response = w.ask(Request::CloseDone { id: root, check_only: false });
    assert!(
        matches!(&response, Message::DoneCheck { check }
            if !check.done && check.holds.iter().any(|hold| hold.contains("files not committed"))),
        "a subtask's draft must block archiving the tree: {response:?}",
    );
    assert!(listed(&w, root) && listed(&w, child));
}

#[test]
fn a_subtask_added_while_git_is_checked_keeps_the_tree_open() {
    let (mut w, inbox) = World::detached(scratch());
    let root = w.create();
    let (reply, answer) = std::sync::mpsc::channel();
    assert!(w.hub.close_done(root, false, None, reply).unwrap().is_none());
    let checked = inbox.iter().find_map(|msg| match msg {
        crate::actor::Msg::DoneChecked(checked) => Some(checked),
        _ => None,
    }).unwrap();
    let child = w.create();
    w.hub.sessions.get_mut(&child).unwrap().info.parent = Some(root);

    w.hub.on_done_checked(*checked);
    let check = held(answer.recv().unwrap());
    assert!(!check.done && check.holds.iter().any(|hold| hold.contains("session tree changed")), "{check:?}");
    assert!(listed(&w, root) && listed(&w, child));
}
