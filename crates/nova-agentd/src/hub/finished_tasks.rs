// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's finished work, each session judged for whether archiving
//! it loses work (`Request::FinishedTasks`): the dispatcher is its
//! project's orchestrator and archives the safe ones itself, through the
//! normal close (which tidies the worktree as the project says,
//! [`super::worktree`]). What its work holds is judged by the rule
//! `close_chat` keeps too ([`at_risk`]): files nobody committed, commits no
//! remote has, a pull request open or closed unmerged hold a task; work in
//! the default branch, under a merged pull request, pushed with none, or
//! none at all does not, wherever its folder is or was. A schedule and the
//! user's open chat hold it too. Each held one comes with its reason, for
//! the dispatcher to tell the user or ask the task to finish.
//!
//! git and GitHub are asked on a thread of their own, never on the actor,
//! the pull requests once a repository and only when some pushed work is
//! not merged; nothing is fetched: «pushed» and «merged» are as the
//! repository last heard of its remotes. A stale remote-tracking branch
//! only holds a task back.

use super::at_risk::{self, Risk, Safe};
use super::worktree::git;
use super::{no_session, Hub};
use nova_agent::{
    finished::{Checked, Verdict},
    wire::{Message, Role, State},
    work::{Pull, PullSource},
    worktree::Tree,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
};

/// A finished task as the actor sees it, before git is asked.
pub(super) struct Seen {
    id: u64,
    title: String,
    cwd: String,
    /// The user has its chat open.
    open: bool,
    /// It runs again on a schedule or on events.
    repeats: bool,
    /// A subscription's limit stopped it; it goes on by itself.
    resumes: bool,
    /// The folders of the sessions at work outside its tree.
    others: Vec<String>,
}

impl Hub {
    /// Request::FinishedTasks: the finished sessions of project dispatcher
    /// `id`'s project — its tasks, the user's chats there and their
    /// subtasks — judged on a thread (git and `du`).
    pub(super) fn finished_tasks(&self, id: u64, reply: Sender<Message>) -> Result<Option<Message>, String> {
        self.sessions.get(&id).filter(|s| s.info.role == Role::Dispatcher).ok_or_else(|| no_session(id))?;
        let Some(project) = self.project_of_dispatcher(id) else {
            return Err("the system's dispatcher has no project: only a project's dispatcher tidies its finished tasks".into());
        };
        let seen = self.resting(project);
        let repos = self.folders_of_project(project);
        let source = self.pulls.0.clone();
        let spawned = std::thread::Builder::new().name("nova-agentd-finished-tasks".into()).spawn(move || {
            let _ = reply.send(Message::FinishedTasks { tasks: checked(seen, &repos, &*source) });
        });
        spawned.map(|_| None).map_err(|e| crate::words::tree::thread_failed(&e))
    }

    /// Project `project`'s sessions that rest for good, as the actor sees
    /// them: every session of it ([`super::scope`]), not only those its
    /// dispatcher started, with no turn, card, queue or question in words
    /// in its tree. The window's «Архивировать завершённые»
    /// (`hub/finished`) judges the same ones.
    pub(super) fn resting(&self, project: &str) -> Vec<Seen> {
        self.members(Some(project))
            .filter(|s| matches!(s.info.state, State::Idle | State::Asleep) && !s.turn && s.pending.is_empty() && !s.held)
            // A close takes its subtasks along: not while any of them works (#1121).
            .filter(|s| self.at_work_in(s.info.id).is_none())
            .filter(|s| !s.info.waits_for_user() && !self.under(s.info.id).into_iter()
                .any(|id| self.sessions.get(&id).is_some_and(|child| child.info.waits_for_user())))
            .map(|s| Seen {
                id: s.info.id,
                title: s.info.title.clone(),
                cwd: s.info.cwd.clone(),
                open: !s.subscribers.is_empty(),
                repeats: s.info.repeat.is_some(),
                resumes: s.info.resume_at.is_some(),
                others: self.others_at_work(s.info.id),
            })
            .collect()
    }
}

/// Tasks `seen` judged off the actor (git, GitHub, `du`), by id; `repos`:
/// their project's folders, `source`: its pull requests, asked once a
/// repository.
pub(super) fn checked(seen: Vec<Seen>, repos: &[String], source: &dyn PullSource) -> Vec<Checked> {
    let mut asked: HashMap<PathBuf, Result<Vec<Pull>, String>> = HashMap::new();
    let mut pulls = |repo: &Path| asked.entry(repo.to_path_buf()).or_insert_with(|| source.pulls(repo)).clone();
    let mut tasks: Vec<Checked> = seen.into_iter().map(|s| check(s, repos, &mut pulls)).collect();
    tasks.sort_by_key(|t| t.id);
    tasks
}

/// Task `seen` judged, with what archiving it frees when it is safe.
fn check(seen: Seen, repos: &[String], pulls: &mut dyn FnMut(&Path) -> Result<Vec<Pull>, String>) -> Checked {
    let verdict = before_git(&seen).unwrap_or_else(|| judge(&seen.cwd, repos, &seen.others, pulls));
    let tree = Tree::of(Path::new(&seen.cwd)).filter(git::ours);
    let bytes = match (&tree, verdict.safe()) {
        (Some(tree), true) => super::worktree::clean::usage(&tree.path),
        _ => 0,
    };
    let title = match &tree {
        Some(tree) if seen.title.trim().is_empty() => tree.branch(),
        _ => seen.title,
    };
    Checked { id: seen.id, title, bytes, verdict }
}

/// What holds a task back whatever its folder holds.
fn before_git(seen: &Seen) -> Option<Verdict> {
    if seen.open {
        Some(Verdict::Open)
    } else if seen.repeats {
        Some(Verdict::Repeats)
    } else if seen.resumes {
        Some(Verdict::WillResume)
    } else {
        None
    }
}

/// What archiving a task in folder `cwd` would lose, by the rule of
/// [`at_risk`]; `repos`: its project's folders, `others`: the folders of
/// the sessions at work outside its tree, `pulls`: a repository's pull
/// requests.
fn judge(cwd: &str, repos: &[String], others: &[String], pulls: &mut dyn FnMut(&Path) -> Result<Vec<Pull>, String>) -> Verdict {
    let found = match at_risk::read::read(Path::new(cwd), repos, others, pulls) {
        Ok(found) => found,
        Err(why) => return Verdict::Unclear { why },
    };
    if let Some(risk) = found.risks().into_iter().next() {
        return match risk {
            Risk::Uncommitted { files } => Verdict::Uncommitted { files },
            Risk::Shared => Verdict::Shared,
            Risk::Unpushed { branch, commits } => Verdict::Unpushed { branch, commits },
            Risk::PullOpen { branch, number } => Verdict::PullOpen { branch, number },
            Risk::PullClosed { branch, number } => Verdict::PullClosed { branch, number },
            Risk::PullsUnknown { branch, .. } => Verdict::Unmerged { branch, into: found.main.clone() },
        };
    }
    match found.safe() {
        Safe::NoGit => Verdict::NoGit,
        Safe::Gone => Verdict::Gone { folder: cwd.to_string() },
        Safe::NoWork => Verdict::NoWork,
        Safe::Merged { branch, into } => Verdict::Merged { branch, into },
        Safe::PullMerged { branch, number } => Verdict::PullMerged { branch, number },
        Safe::Pushed { branch } => Verdict::Pushed { branch },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::worktree::git::tests::{commit, repo_at};
    use nova_agent::work::PullState;
    use std::process::Command;

    fn tree(repo: &Path, name: &str) -> Tree {
        let r = git::repo(repo).unwrap().unwrap();
        git::make(repo, &r, name, nova_agent::wire::Base::Head).unwrap()
    }

    fn run(dir: &Path, args: &[&str]) {
        let out = Command::new("git").arg("-C").arg(dir).args(args).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    fn at(t: &Tree) -> String {
        t.path.to_string_lossy().into_owned()
    }

    /// [`judge`] with no project folders and GitHub off.
    fn judged(cwd: &str, others: &[String]) -> Verdict {
        judge(cwd, &[], others, &mut |_| Err("GitHub for agents is off".into()))
    }

    fn seen(open: bool, repeats: bool, resumes: bool) -> Seen {
        Seen { id: 1, title: String::new(), cwd: "/".into(), open, repeats, resumes, others: vec![] }
    }

    #[test]
    fn review_finished_tasks_does_not_mark_a_chat_waiting_for_an_answer_safe() {
        use crate::{hub::world::World, journal::tests::scratch};
        use nova_agent::{projects::{MemoryStore, Project}, wire::Request, Autonomy, Event, Provider};

        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let cwd = w.dir.to_string_lossy().into_owned();
        let project = Project { name: "Проверка экспорта".into(), folders: vec![cwd.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
        let dispatcher = w.hub.list().into_iter().find(|s| {
            s.role == Role::Dispatcher && s.project.as_deref() == Some(project.id.as_str())
        }).unwrap().id;
        assert_eq!(w.ask(Request::Rest { id: dispatcher, rest: true }), Message::Ok);
        let Message::Created { id } = w.ask(Request::Create {
            provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto,
            profile: None, role: Role::Chat, parent: None,
        }) else { panic!() };
        assert_eq!(w.ask(Request::say(id, "Подготовь экспорт")), Message::Ok);
        w.agent(Event::Text {
            id: "question".into(),
            delta: "Чтобы продолжить, нужен формат экспорта. Какой выбрать? Жду вашего решения.".into(),
        });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(w.hub.list().iter().any(|s| s.id == id && s.waits_for_user()));

        let Message::FinishedTasks { tasks } = w.ask(Request::FinishedTasks { id: dispatcher }) else { panic!() };
        assert!(
            !tasks.iter().any(|task| task.id == id && task.verdict.safe()),
            "a waiting chat cannot be offered as safe to archive: {tasks:?}",
        );
    }

    #[test]
    fn an_open_chat_a_schedule_or_a_limit_hold_a_task_whatever_it_holds() {
        assert_eq!(before_git(&seen(true, true, false)), Some(Verdict::Open));
        assert_eq!(before_git(&seen(false, true, true)), Some(Verdict::Repeats));
        assert_eq!(before_git(&seen(false, false, true)), Some(Verdict::WillResume));
        assert_eq!(before_git(&seen(false, false, false)), None);
    }

    #[test]
    fn only_work_merged_into_the_default_branch_or_none_is_safe() {
        let repo = repo_at("tidy");
        let remote = repo.with_extension("remote.git");
        let _ = std::fs::remove_dir_all(&remote);
        run(&repo, &["clone", "-q", "--bare", ".", remote.to_str().unwrap()]);
        run(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
        run(&repo, &["fetch", "-q", "origin"]);
        run(&repo, &["remote", "set-head", "origin", "main"]);
        let (empty, dirty, local, pushed, merged) = (tree(&repo, "s1"), tree(&repo, "s2"), tree(&repo, "s3"), tree(&repo, "s4"), tree(&repo, "s5"));
        std::fs::write(dirty.path.join("x.txt"), "x").unwrap();
        commit(&local.path, "l.txt");
        commit(&pushed.path, "p.txt");
        run(&pushed.path, &["push", "-q", "origin", "nova/s4"]);
        commit(&merged.path, "m.txt");
        run(&merged.path, &["push", "-q", "origin", "nova/s5"]);
        run(&repo, &["merge", "-q", "--no-ff", "-m", "merge s5", "nova/s5"]);
        run(&repo, &["push", "-q", "origin", "main"]);
        let busy: Vec<String> = [&empty, &dirty, &local, &pushed, &merged].iter().map(|t| at(t)).collect();
        assert_eq!(judged(&at(&empty), &[]), Verdict::NoWork);
        assert_eq!(judged(&at(&dirty), &[]), Verdict::Uncommitted { files: 1 });
        assert_eq!(judged(&at(&local), &[]), Verdict::Unpushed { branch: "nova/s3".into(), commits: 1 });
        assert_eq!(judged(&at(&pushed), &[]), Verdict::Unmerged { branch: "nova/s4".into(), into: "origin/main".into() });
        assert_eq!(judged(&at(&merged), &[]), Verdict::Merged { branch: "nova/s5".into(), into: "origin/main".into() });
        // A session outside its tree at work in its worktree: not finished with it.
        assert_eq!(judged(&at(&empty), &[at(&empty)]), Verdict::Shared);
        // The main checkout, clean and all of it in origin/main: nothing of it to lose (#1254).
        assert_eq!(judged(&repo.to_string_lossy(), &[]), Verdict::Merged { branch: "main".into(), into: "origin/main".into() });
        let safe: Vec<bool> = busy.iter().map(|b| judged(b, &[]).safe()).collect();
        assert_eq!(safe, [true, false, false, false, true]);
        std::fs::remove_dir_all(&repo).unwrap();
        std::fs::remove_dir_all(&remote).unwrap();
    }

    /// A repository with a remote `origin` whose HEAD is `main`; its remote's folder.
    fn with_origin(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let repo = repo_at(name);
        let remote = repo.with_extension("remote.git");
        let _ = std::fs::remove_dir_all(&remote);
        run(&repo, &["clone", "-q", "--bare", ".", remote.to_str().unwrap()]);
        run(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
        run(&repo, &["fetch", "-q", "origin"]);
        run(&repo, &["remote", "set-head", "origin", "main"]);
        (repo, remote)
    }

    /// `branch` merged into main the way the train does, and main pushed.
    fn merge(repo: &Path, branch: &str) {
        run(repo, &["merge", "-q", "--no-ff", "-m", &format!("merge {branch}"), branch]);
        run(repo, &["push", "-q", "origin", "main"]);
    }

    fn pull(number: u32, branch: &str, state: PullState) -> Pull {
        Pull { number, title: String::new(), branch: branch.into(), state, draft: false, labels: vec![], merged_as: None }
    }

    #[test]
    fn a_folder_deleted_since_is_judged_by_the_branches_named_after_it() {
        let (repo, remote) = with_origin("tidy-gone");
        // Ours: its branch merged, then its folder deleted (and git's note of it pruned).
        let merged = tree(&repo, "s130");
        commit(&merged.path, "m.txt");
        merge(&repo, "nova/s130");
        // Another tool's worktree beside the repository, on a branch named after its folder.
        let theirs = repo.with_extension("claude").join("demo-project");
        run(&repo, &["worktree", "add", "-q", "-b", "example-org/demo-project", theirs.to_str().unwrap()]);
        commit(&theirs, "t.txt");
        merge(&repo, "example-org/demo-project");
        // Ours again, its commit never pushed: still held with its folder gone.
        let lost = tree(&repo, "s131");
        commit(&lost.path, "l.txt");
        for gone in [&merged.path, &theirs, &lost.path] {
            std::fs::remove_dir_all(gone).unwrap();
        }
        run(&repo, &["worktree", "prune"]);
        let repos = vec![repo.to_string_lossy().into_owned()];
        let gone = |cwd: &Path| judge(&cwd.to_string_lossy(), &repos, &[], &mut |_| Ok(vec![]));
        assert_eq!(gone(&merged.path), Verdict::Merged { branch: "nova/s130".into(), into: "origin/main".into() }, "was: git could not tell");
        assert_eq!(gone(&theirs), Verdict::Merged { branch: "example-org/demo-project".into(), into: "origin/main".into() });
        assert_eq!(gone(&lost.path), Verdict::Unpushed { branch: "nova/s131".into(), commits: 1 });
        // No branch named after it, as chat 159's own: nothing of it is left anywhere.
        let none = repo.join(".nova/worktrees/s159");
        assert_eq!(gone(&none), Verdict::Gone { folder: none.to_string_lossy().into_owned() });
        assert!(gone(&none).safe() && gone(&theirs).safe() && !gone(&lost.path).safe());
        std::fs::remove_dir_all(repo.with_extension("claude")).unwrap();
        std::fs::remove_dir_all(&repo).unwrap();
        std::fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn a_shared_checkout_is_judged_by_what_is_in_it() {
        let (repo, remote) = with_origin("tidy-shared");
        let cwd = repo.to_string_lossy().into_owned();
        let busy = vec![cwd.clone(), cwd.clone()];
        let shared = || judge(&cwd, &[], &busy, &mut |_| Ok(vec![]));
        assert_eq!(shared(), Verdict::Merged { branch: "main".into(), into: "origin/main".into() }, "was: not a worktree of its own");
        // Another tool's worktree, its branch merged: the same. Its folder is ignored there, as Claude Code's is.
        std::fs::write(repo.join(".git/info/exclude"), "/.claude/\n").unwrap();
        let claude = repo.join(".claude/worktrees/ci-example");
        run(&repo, &["worktree", "add", "-q", "-b", "example-org/ci-example", claude.to_str().unwrap()]);
        commit(&claude, "c.txt");
        merge(&repo, "example-org/ci-example");
        let at_claude = judge(&claude.to_string_lossy(), &[], &busy, &mut |_| Ok(vec![]));
        assert_eq!(at_claude, Verdict::Merged { branch: "example-org/ci-example".into(), into: "origin/main".into() });
        // What is really at risk there still holds it.
        std::fs::write(repo.join("draft.txt"), "x").unwrap();
        assert_eq!(shared(), Verdict::Uncommitted { files: 1 });
        commit(&repo, "draft.txt");
        assert_eq!(shared(), Verdict::Unpushed { branch: "main".into(), commits: 1 });
        std::fs::remove_dir_all(&repo).unwrap();
        std::fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn every_branch_a_worktree_went_through_is_judged_with_its_pull_request() {
        let (repo, remote) = with_origin("tidy-branches");
        // Moved to a branch of its own making, pushed it, its PR merged by squash: main has none of its commits.
        let moved = tree(&repo, "s197");
        run(&moved.path, &["checkout", "-q", "-b", "nova/s197-latency"]);
        commit(&moved.path, "l.txt");
        run(&moved.path, &["push", "-q", "origin", "nova/s197-latency"]);
        commit(&repo, "squashed.txt");
        run(&repo, &["push", "-q", "origin", "main"]);
        let merged = vec![pull(1095, "nova/s197-latency", PullState::Merged)];
        let at = at(&moved);
        let judged_with = |pulls: Vec<Pull>| judge(&at, &[], &[], &mut |_| Ok(pulls.clone()));
        assert_eq!(judged_with(merged), Verdict::PullMerged { branch: "nova/s197-latency".into(), number: 1095 }, "was: another branch");
        // Its pull request open: held, as chat 163's.
        assert_eq!(judged_with(vec![pull(1015, "nova/s197-latency", PullState::Open)]), Verdict::PullOpen { branch: "nova/s197-latency".into(), number: 1015 });
        assert_eq!(judged_with(vec![pull(9, "nova/s197-latency", PullState::Closed)]), Verdict::PullClosed { branch: "nova/s197-latency".into(), number: 9 });
        // Pushed with no pull request: on the remote, nothing lost.
        assert_eq!(judged_with(vec![]), Verdict::Pushed { branch: "nova/s197-latency".into() });
        // A branch it left behind holds its commits, though HEAD is back on its own clean one.
        let back = tree(&repo, "s230");
        run(&back.path, &["checkout", "-q", "-b", "nova/s230-plan"]);
        commit(&back.path, "p.txt");
        run(&back.path, &["checkout", "-q", "nova/s230"]);
        let at_back = back.path.to_string_lossy().into_owned();
        let left = judge(&at_back, &[], &[], &mut |_| Ok(vec![]));
        assert_eq!(left, Verdict::Unpushed { branch: "nova/s230-plan".into(), commits: 1 });
        std::fs::remove_dir_all(&repo).unwrap();
        std::fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn without_a_remote_work_merged_into_the_main_checkout_is_safe() {
        let repo = repo_at("tidy-local");
        let (merged, apart) = (tree(&repo, "s1"), tree(&repo, "s2"));
        commit(&merged.path, "m.txt");
        commit(&apart.path, "a.txt");
        run(&repo, &["merge", "-q", "--no-ff", "-m", "merge s1", "nova/s1"]);
        assert_eq!(judged(&at(&merged), &[]), Verdict::Merged { branch: "nova/s1".into(), into: "main".into() });
        assert_eq!(judged(&at(&apart), &[]), Verdict::Unpushed { branch: "nova/s2".into(), commits: 1 });
        std::fs::remove_dir_all(&repo).unwrap();
    }

    #[test]
    fn only_a_projects_dispatcher_is_answered_with_its_own_finished_tasks() {
        use crate::hub::world::World;
        use nova_agent::{projects::Project, wire::Request, Autonomy, Provider};
        let mut w = World::new(crate::journal::tests::scratch());
        let dir = std::env::temp_dir().join(format!("nova-tidy-hub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let folder = dir.to_string_lossy().into_owned();
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(Project { name: "Веб".into(), folders: vec![folder.clone()], ..Project::default() }) }) else { panic!() };
        let dispatcher = |w: &mut World, project: Option<String>| match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        };
        let (system, mine) = (dispatcher(&mut w, None), dispatcher(&mut w, Some(project.id.clone())));
        assert!(matches!(w.ask(Request::FinishedTasks { id: system }), Message::Error { message } if message.contains("no project")));
        let create = |parent| Request::Create { provider: Provider::CLAUDE, cwd: folder.clone(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(parent) };
        let Message::Created { id: task } = w.ask(create(mine)) else { panic!() };
        let Message::Created { id: other } = w.ask(create(system)) else { panic!() };
        let Message::FinishedTasks { tasks } = w.ask(Request::FinishedTasks { id: mine }) else { panic!() };
        assert_eq!(tasks.iter().map(|t| (t.id, &t.verdict)).collect::<Vec<_>>(), [(task, &Verdict::NoGit)], "not {other}, the system's task");
        // Its agent knows it is a project's: its tools tidy the project.
        w.ask(Request::say(mine, "приберись"));
        let env = w.fakes.lock().unwrap().configs.last().unwrap().env.clone();
        assert!(env.contains(&(nova_agent::wire::PROJECT_VAR.to_string(), project.id.clone())), "{env:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_outside_git_loses_nothing() {
        let dir = std::env::temp_dir().join(format!("nova-tidy-nogit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(judged(&dir.to_string_lossy(), &[]), Verdict::NoGit);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
