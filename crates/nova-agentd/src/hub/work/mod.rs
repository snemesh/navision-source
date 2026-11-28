// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a project's work stands (`Request::Work`, [`nova_agent::work`]):
//! the dispatcher's project status. The sessions are chosen on the actor —
//! the project's open ones, never a dispatcher — and git and GitHub are
//! asked on a thread of its own ([`read`]), which answers the request; the
//! pull requests of each repository once ([`PullSource`]), and only when a
//! session there works on a branch of its own. By the dispatcher's door
//! only its own project's work is told.

mod git;

use super::{finished, Hub};
use crate::{doors::Door, server::Client};
use nova_agent::{
    wire::{Message, State},
    work::{Pull, PullSource, Work},
    worktree::Tree,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{mpsc::Sender, Arc},
};

/// [`Work::why`] of a folder outside git.
pub(super) const NOT_IN_GIT: &str = "not in git";

/// Where the pull requests come from: `gh`, or a test's.
pub(super) struct Pulls(pub(super) Arc<dyn PullSource>);

impl Default for Pulls {
    fn default() -> Self {
        Pulls(Arc::new(nova_agent::work::Gh))
    }
}

/// A session asked about.
struct Asked {
    id: u64,
    cwd: String,
    /// Its turn is over and nothing of it waits for the user.
    quiet: bool,
}

impl Hub {
    /// Tests: where the pull requests come from.
    #[cfg(test)]
    pub fn set_pull_source(&mut self, source: Arc<dyn PullSource>) {
        self.pulls = Pulls(source);
    }

    /// Request::Work: the work of project `project`'s open sessions (`None`:
    /// of those in no project), said from a thread.
    pub(super) fn work(&self, client: &Client, project: Option<String>, reply: Sender<Message>) -> Result<Option<Message>, String> {
        if client.door == Door::Dispatcher {
            let mine = self.asking_dispatcher(client).and_then(|id| self.sessions.get(&id)).map(|s| s.info.project.clone());
            if mine.as_ref() != Some(&project) {
                return Err(format!("{}: the dispatcher sees the work of its own project only", super::door::REFUSED));
            }
        }
        if let Some(id) = &project {
            self.catalog.iter().find(|p| p.id == *id).ok_or_else(|| format!("no project {id}"))?;
        }
        // The project's sessions by the one rule every dispatcher's tool keeps ([`super::scope`]).
        let asked: Vec<Asked> = self
            .members(project.as_deref())
            .map(|s| Asked {
                id: s.info.id,
                cwd: s.info.cwd.clone(),
                quiet: matches!(s.info.state, State::Idle | State::Asleep) && !s.turn && s.pending.is_empty(),
            })
            .collect();
        let busy: Vec<String> = self.sessions.values().map(|s| s.info.cwd.clone()).collect();
        let source = self.pulls.0.clone();
        let spawned = std::thread::Builder::new().name("nova-agentd-work".into()).spawn(move || {
            let _ = reply.send(Message::Work { sessions: read(asked, &busy, source.as_ref()) });
        });
        spawned.map(|_| None).map_err(|e| crate::words::tree::thread_failed(&e))
    }
}

/// The work of each of `asked`; `busy`: the folders of every open session
/// (a worktree two work in is not finished). Blocks on git and GitHub.
fn read(asked: Vec<Asked>, busy: &[String], source: &dyn PullSource) -> Vec<Work> {
    let mut pulls: HashMap<PathBuf, Result<Vec<Pull>, String>> = HashMap::new();
    asked.into_iter().map(|a| work_of(a, busy, &mut |repo| pulls.entry(repo.to_path_buf()).or_insert_with(|| source.pulls(repo)).clone())).collect()
}

/// The work of `a`; `pulls`: the pull requests of a repository.
fn work_of(a: Asked, busy: &[String], pulls: &mut dyn FnMut(&Path) -> Result<Vec<Pull>, String>) -> Work {
    let mut work = Work { id: a.id, ..Work::default() };
    match git::facts(Path::new(&a.cwd)) {
        Ok(Some((repo, mut g))) => {
            // A branch of its own: the main one has no pull request to tell.
            if !g.branch.is_empty() && !g.main.ends_with(&format!("/{}", g.branch)) && g.main != g.branch {
                match pulls(&repo) {
                    Ok(list) => g.find_pull(&list),
                    Err(why) => g.pulls_unknown = why,
                }
            }
            work.finished = a.quiet && g.own_tree && finished_tree(&a.cwd, busy);
            work.git = Some(g);
        }
        Ok(None) => work.why = NOT_IN_GIT.into(),
        Err(err) => work.why = err,
    }
    work
}

/// Whether the worktree at `cwd` may go losing nothing and no other open
/// session works in it.
fn finished_tree(cwd: &str, busy: &[String]) -> bool {
    let Some(tree) = Tree::of(Path::new(cwd)) else { return false };
    let shared = busy.iter().filter(|b| Tree::of(Path::new(b)).is_some_and(|t| t.path == tree.path)).count() > 1;
    !shared && finished::goes(&tree)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::worktree::git::{self as wt, tests::{commit, repo_at}};
    use nova_agent::work::PullState;
    use std::sync::Mutex;

    /// Pull requests as a test sets them, and the folders they were asked for.
    struct Fixed(Result<Vec<Pull>, String>, Mutex<Vec<PathBuf>>);

    impl PullSource for Fixed {
        fn pulls(&self, dir: &Path) -> Result<Vec<Pull>, String> {
            self.1.lock().unwrap().push(dir.to_path_buf());
            self.0.clone()
        }
    }

    fn pull(number: u32, branch: &str, state: PullState) -> Pull {
        Pull { number, title: String::new(), branch: branch.into(), state, draft: false, labels: vec!["train".into()], merged_as: None }
    }

    #[test]
    fn the_work_tells_each_branch_its_pull_request_asked_once_a_repository() {
        let repo = repo_at("work-read");
        let r = wt::repo(&repo).unwrap().unwrap();
        let (merged, open) = (wt::make(&repo, &r, "s1", nova_agent::wire::Base::Head).unwrap(), wt::make(&repo, &r, "s2", nova_agent::wire::Base::Head).unwrap());
        commit(&open.path, "b.txt");
        let at = |t: &Tree| t.path.to_string_lossy().into_owned();
        let source = Fixed(Ok(vec![pull(7, "nova/s2", PullState::Open), pull(5, "nova/s1", PullState::Merged)]), Mutex::default());
        let asked = vec![
            Asked { id: 1, cwd: at(&merged), quiet: true },
            Asked { id: 2, cwd: at(&open), quiet: true },
            Asked { id: 3, cwd: repo.to_string_lossy().into_owned(), quiet: true },
            Asked { id: 4, cwd: "/nonexistent-nova".into(), quiet: true },
        ];
        let busy = vec![at(&merged), at(&open)];
        let work = read(asked, &busy, &source);
        assert_eq!(source.1.lock().unwrap().len(), 1, "one list for the repository");
        let pr = |w: &Work| w.git.as_ref().and_then(|g| g.pull.as_ref()).map(|p| (p.number, p.state));
        assert_eq!(pr(&work[0]), Some((5, PullState::Merged)));
        assert!(work[0].finished, "a clean worktree of a quiet task may go");
        assert_eq!(pr(&work[1]), Some((7, PullState::Open)));
        assert!(!work[1].finished, "its commit is not pushed");
        assert_eq!(work[2].git.as_ref().map(|g| (g.branch.as_str(), g.pull.is_none())), Some(("main", true)), "the main branch has none");
        assert!(work[3].git.is_none() && !work[3].why.is_empty(), "{:?}", work[3]);
        // Without GitHub the git part is told all the same, and why there are no pull requests.
        let off = Fixed(Err("GitHub for agents is off".into()), Mutex::default());
        let work = read(vec![Asked { id: 2, cwd: at(&open), quiet: false }], &busy, &off);
        let g = work[0].git.as_ref().unwrap();
        assert_eq!((g.ahead, g.pulls_unknown.as_str(), work[0].finished), (1, "GitHub for agents is off", false));
        let _ = std::fs::remove_dir_all(repo);
    }

    #[test]
    fn a_projects_dispatcher_hears_of_its_own_projects_work_only() {
        use crate::hub::world::World;
        use nova_agent::{projects::Project, wire::{Request, Role}, Autonomy, Provider};
        let mut w = World::new(crate::journal::tests::scratch());
        w.hub.set_pull_source(Arc::new(Fixed(Ok(vec![]), Mutex::default())));
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let project = Project { name: "Веб".into(), folders: vec![folder.clone()], ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
        let dispatcher = |w: &mut World, project: Option<String>| match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        };
        let system = dispatcher(&mut w, None);
        let d = dispatcher(&mut w, Some(project.id.clone()));
        for (id, pid) in [(system, 100), (d, 200)] {
            w.fakes.lock().unwrap().pid = Some(pid);
            w.ask(Request::say(id, "привет"));
        }
        let create = Request::Create { provider: Provider::CLAUDE, cwd: folder, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: task } = w.ask(create) else { panic!() };
        let theirs = w.client.clone().behind(Door::Dispatcher).with_chain(vec![777, 200]);
        let Message::Work { sessions } = w.ask_as(&theirs, Request::Work { project: Some(project.id.clone()) }) else { panic!() };
        assert_eq!(sessions.iter().map(|s| s.id).collect::<Vec<_>>(), [task], "its task, no dispatcher");
        assert_eq!(sessions[0].why, "not in git");
        assert!(matches!(w.ask_as(&theirs, Request::Work { project: None }), Message::Error { .. }), "not the system's work");
        let system_door = w.client.clone().behind(Door::Dispatcher).with_chain(vec![555, 100]);
        assert!(matches!(w.ask_as(&system_door, Request::Work { project: Some(project.id.clone()) }), Message::Error { .. }), "nor the system's of a project");
        // The user's window asks for any.
        assert!(matches!(w.ask(Request::Work { project: Some(project.id) }), Message::Work { .. }));
    }
}
