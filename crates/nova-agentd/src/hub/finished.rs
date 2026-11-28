// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's finished sessions (`Request::Finished`): idle or asleep,
//! resting for good, for the window's «Архивировать завершённые», judged by
//! the one rule the dispatcher's `tidy_project` keeps too
//! ([`super::finished_tasks`]). The ones whose archive loses no work go
//! with what that frees; the window confirms each offered tree with ArchiveFinished,
//! so each tidies its worktree as the project says
//! ([`super::worktree`]). The ones held back (work no remote has, the user's
//! chat open, a schedule) come with why: the menu said «Завершённых задач
//! нет» over tasks the sidebar showed done, and judged a task in the
//! project's own checkout by a stricter rule than the dispatcher.

use super::finished_tasks::checked;
use super::worktree::git;
use super::Hub;
use nova_agent::{
    finished::{Checked, Done, Verdict},
    wire::Message,
    worktree::Tree,
};
use std::collections::{BTreeMap, HashSet};
use std::sync::mpsc::Sender;

/// Whether `tree` may go whole: nothing in it, or only commits a remote has.
pub(super) fn goes(tree: &Tree) -> bool {
    match git::held(tree) {
        git::Held::Nothing => true,
        git::Held::Commits(_) => git::unpushed(tree) == Ok(0),
        git::Held::Other(_) => false,
    }
}

impl super::Slot {
    /// A recorded goal still awaiting acceptance, including new work after an earlier acceptance.
    pub(super) fn open_archive_goal(&self) -> bool {
        self.info.goal.as_ref().is_some_and(|g| g.status.open() || g.input > g.seen)
    }
}

impl Hub {
    /// Request::Finished: the sessions of project `project` that may be
    /// closed, with what that frees, and those held back with why, said
    /// from a thread (git, GitHub and `du`).
    pub(super) fn finished(&self, project: &str, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let project = self.project(project)?;
        let seen = self.resting(&project.id);
        let repos = self.folders_of_project(&project.id);
        // Include children outside the project too: archiving their parent would take them along.
        let parents = self.sessions.values().filter(|s| s.info.role != nova_agent::wire::Role::Companion || s.not_to_archive().is_some())
            .filter_map(|s| s.info.parent.map(|p| (s.info.id, p))).collect();
        let open_goals = self.sessions.values().filter(|s| s.open_archive_goal()).map(|s| s.info.id).collect();
        let source = self.pulls.0.clone();
        let spawned = std::thread::Builder::new().name("nova-agentd-finished".into()).spawn(move || {
            let _ = reply.send(report(checked(seen, &repos, &*source), parents, open_goals));
        });
        spawned.map(|_| None).map_err(|e| crate::words::tree::thread_failed(&e))
    }
}

/// A parent stays if any descendant stays. Each safe tree goes in one close, as it comes back in one reopen.
fn report(mut tasks: Vec<Checked>, parents: BTreeMap<u64, u64>, open_goals: HashSet<u64>) -> Message {
    for task in &mut tasks {
        if task.verdict.safe() && open_goals.contains(&task.id) {
            task.verdict = Verdict::OpenGoal;
            task.bytes = 0;
        }
    }
    let safe: HashSet<_> = tasks.iter().filter(|t| t.verdict.safe()).map(|t| t.id).collect();
    let mut blocked = BTreeMap::new();
    for (&child, &parent) in &parents {
        if safe.contains(&child) { continue; }
        let mut at = parent;
        while safe.contains(&at) && blocked.insert(at, child).is_none() {
            let Some(next) = parents.get(&at) else { break };
            at = *next;
        }
    }
    let (mut sessions, mut kept) = (Vec::new(), Vec::new());
    for mut task in tasks {
        if let Some(&id) = blocked.get(&task.id) {
            task.verdict = Verdict::Subtask { id };
            task.bytes = 0;
        }
        if task.verdict.safe() {
            let mut root = task.id;
            while let Some(&parent) = parents.get(&root) {
                // Subtasks are created after their parents.
                if parent >= root || !safe.contains(&parent) || blocked.contains_key(&parent) { break; }
                root = parent;
            }
            sessions.push(Done { id: task.id, root: (root != task.id).then_some(root), title: task.title, bytes: task.bytes });
        } else {
            kept.push(task);
        }
    }
    Message::Finished { sessions, kept }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::worktree::git::tests::{commit, repo_at};
    use nova_agent::finished::Verdict;
    use std::path::Path;

    fn tree(repo: &Path, name: &str) -> Tree {
        let r = git::repo(repo).unwrap().unwrap();
        git::make(repo, &r, name, nova_agent::wire::Base::Head).unwrap()
    }

    /// #1122: a task that repeats, goes on after the limit or waits in a
    /// queue rests between its turns, and «Архивировать завершённые»
    /// offered it; archiving it stops what the user set it to do. It is
    /// named as held now, with why; a queued one is not finished at all.
    #[test]
    fn what_goes_on_by_itself_is_not_finished() {
        use crate::{hub::world::World, journal::tests::scratch};
        use nova_agent::{projects::{MemoryStore, Project}, wire::{Message, Request, Role}, Autonomy, Provider};
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let root = std::env::temp_dir().join(format!("nova-finished-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let folder = root.to_string_lossy().into_owned();
        let project = Project { name: "Магазин".into(), folders: vec![folder.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
        let mut chat = || {
            let create = Request::Create { provider: Provider::CLAUDE, cwd: folder.clone(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: None };
            let Message::Created { id } = w.ask(create) else { panic!() };
            id
        };
        let (rests, repeats, resumes, queued) = (chat(), chat(), chat(), chat());
        w.hub.sessions.get_mut(&repeats).unwrap().info.repeat = Some(nova_agent::repeat::Repeat::new(nova_agent::repeat::Every::Hour, "Найди баги."));
        w.hub.sessions.get_mut(&resumes).unwrap().info.resume_at = Some(1);
        w.hub.sessions.get_mut(&queued).unwrap().held = true;
        let Message::Finished { sessions, kept } = w.ask(Request::Finished { project: project.id.clone() }) else { panic!() };
        assert_eq!(sessions.iter().map(|d| d.id).collect::<Vec<_>>(), vec![rests], "only what rests for good");
        assert_eq!(kept.iter().map(|k| (k.id, k.verdict.clone())).collect::<Vec<_>>(), vec![(repeats, Verdict::Repeats), (resumes, Verdict::WillResume)]);
        std::fs::remove_dir_all(root).ok();
    }

    #[test]
    fn archive_finished_checks_the_project_the_shown_children_and_their_work_again() {
        use crate::{hub::world::World, journal::tests::scratch};
        use nova_agent::{projects::{MemoryStore, Project}, wire::Request};
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let p = Project { name: "Сайт".into(), folders: vec![w.dir.to_string_lossy().into_owned()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(p) }) else { panic!() };
        let (root, child) = (w.create(), w.create());
        w.hub.sessions.get_mut(&root).unwrap().info.project = Some(project.id.clone());
        w.hub.sessions.get_mut(&child).unwrap().info.parent = Some(root);
        let scan = Request::Finished { project: project.id.clone() };
        let Message::Finished { sessions, .. } = w.ask(scan.clone()) else { panic!() };
        assert_eq!(sessions.iter().map(|s| (s.id, s.root)).collect::<Vec<_>>(), [(root, None), (child, Some(root))]);
        let close = |project: &str, subtasks| Request::ArchiveFinished { id: root, project: project.into(), subtasks };
        let refused = |reply| matches!(reply, Message::DoneCheck { check } if !check.done);
        assert!(refused(w.ask(close("other", vec![child]))));
        assert!(refused(w.ask(close(&project.id, vec![]))));
        w.hub.sessions.get_mut(&child).unwrap().info.repeat = Some(nova_agent::repeat::Repeat::new(nova_agent::repeat::Every::Hour, "проверка"));
        assert!(refused(w.ask(close(&project.id, vec![child]))));
        let Message::Finished { sessions, kept } = w.ask(scan) else { panic!() };
        assert!(sessions.is_empty());
        assert_eq!(kept[0].verdict, Verdict::Subtask { id: child });
        w.hub.sessions.get_mut(&child).unwrap().info.repeat = None;
        w.hub.sessions.get_mut(&child).unwrap().info.goal = Some(Default::default());
        assert!(refused(w.ask(close(&project.id, vec![child]))));
        let Message::Finished { sessions, kept } = w.ask(Request::Finished { project: project.id.clone() }) else { panic!() };
        assert!(sessions.is_empty() && kept.iter().any(|t| t.id == child && t.verdict == Verdict::OpenGoal));
        w.hub.sessions.get_mut(&child).unwrap().info.goal.as_mut().unwrap().status = nova_agent::ledger::Status::Reached;
        assert_eq!(w.ask(close(&project.id, vec![child])), Message::Ok);
        assert!(!w.hub.sessions.contains_key(&child) && !w.hub.sessions.contains_key(&root));
    }

    fn run(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// The menu judges a resting task by the rule the dispatcher's
    /// `tidy_project` keeps (`hub/finished_tasks`): a task in the project's
    /// own checkout whose work is all in origin/main goes too, and one held
    /// back by work no remote has is named with why — the menu said
    /// «Завершённых задач нет» over tasks with the sidebar's check.
    #[test]
    fn the_menu_offers_what_the_dispatcher_finds_safe_and_names_what_it_keeps() {
        use crate::{hub::world::World, journal::tests::scratch};
        use nova_agent::{projects::{MemoryStore, Project}, wire::{Request, Role}, Autonomy, Provider};
        let repo = repo_at("finished-menu");
        let remote = repo.with_extension("remote.git");
        let _ = std::fs::remove_dir_all(&remote);
        run(&repo, &["clone", "-q", "--bare", ".", remote.to_str().unwrap()]);
        run(&repo, &["remote", "add", "origin", remote.to_str().unwrap()]);
        run(&repo, &["fetch", "-q", "origin"]);
        run(&repo, &["remote", "set-head", "origin", "main"]);
        let ahead = tree(&repo, "s2");
        commit(&ahead.path, "a.txt");
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let folder = repo.to_string_lossy().into_owned();
        let project = Project { name: "Магазин".into(), folders: vec![folder.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
        let mut chat = |cwd: String| {
            let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: None };
            let Message::Created { id } = w.ask(create) else { panic!() };
            id
        };
        let (main, held) = (chat(folder.clone()), chat(ahead.path.to_string_lossy().into_owned()));
        let Message::Finished { sessions, kept } = w.ask(Request::Finished { project: project.id.clone() }) else { panic!() };
        assert_eq!(sessions.iter().map(|d| d.id).collect::<Vec<_>>(), vec![main], "its checkout, all in origin/main: {sessions:?}");
        assert_eq!(kept.iter().map(|k| (k.id, k.verdict.clone())).collect::<Vec<_>>(), vec![(held, Verdict::Unpushed { branch: "nova/s2".into(), commits: 1 })]);
        std::fs::remove_dir_all(&repo).unwrap();
        std::fs::remove_dir_all(&remote).unwrap();
    }
}
