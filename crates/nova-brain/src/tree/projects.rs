// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! [`ByProjects`]: the sidebar's groups by the user's real projects
//! ([`nova_agent::projects`]): a group per project, by its name and main
//! folder, for its dispatcher's tasks and for any chat in one of its
//! folders; a chat outside every project is grouped by its folder as
//! [`ByProject`] does, and the chats about the machine itself, «Система»,
//! come last.
//!
//! Which project a chat is of is the service's rule,
//! [`nova_agent::projects::member`] (#1134): the deepest folder when
//! project folders nest, Claude Desktop's worktrees as their repository.
//!
//! The projects are read once off the window's thread when it opens
//! ([`ByProjects::read_user`], called by the window's `main`, never by a
//! test: what a test groups by is its own, not the machine's, #1059);
//! [`Known::set`] gives newer ones (the window, once it lists them from the
//! service), and the file read late does not take their place
//! ([`Known::fill`]). Until they are in, chats group by folder.

use super::{ByProject, Clock, Group, Grouping};
use nova_agent::{
    projects::{member, FileStore, Project, ProjectStore},
    wire::SessionInfo,
};
use std::{
    path::Path,
    sync::{Arc, PoisonError, RwLock},
};

/// The projects the grouping knows, shared with whoever learns newer ones.
#[derive(Clone, Default)]
pub struct Known(Arc<RwLock<Listed>>);

/// The projects known, and whether they came from the service (newer than
/// the file read at the start).
#[derive(Default)]
struct Listed {
    projects: Vec<Project>,
    set: bool,
}

impl Known {
    /// The projects as the service lists them now.
    pub fn set(&self, projects: Vec<Project>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = Listed { projects, set: true };
    }

    /// The projects as read from the file at the start: taken only while
    /// none came by [`Self::set`], which are newer however late the file
    /// is read.
    fn fill(&self, projects: Vec<Project>) {
        let mut listed = self.0.write().unwrap_or_else(PoisonError::into_inner);
        if !listed.set {
            listed.projects = projects;
        }
    }

    /// Project `p` known from now on, in place of an older copy of it.
    pub fn put(&self, p: Project) {
        let mut all = self.0.write().unwrap_or_else(PoisonError::into_inner);
        match all.projects.iter_mut().find(|q| q.id == p.id) {
            Some(q) => *q = p,
            None => all.projects.push(p),
        }
    }

    /// Project `id`, if known.
    pub fn get(&self, id: &str) -> Option<Project> {
        self.with(|projects| projects.iter().find(|p| p.id == id).cloned())
    }

    pub(crate) fn with<T>(&self, f: impl FnOnce(&[Project]) -> T) -> T {
        f(&self.0.read().unwrap_or_else(PoisonError::into_inner).projects)
    }
}

pub struct ByProjects {
    known: Known,
    folders: ByProject,
}

impl ByProjects {
    /// Grouping by `known`, other chats by folder under `home`.
    pub fn new(home: &str, known: Known) -> Self {
        Self { known, folders: ByProject { home: home.to_string() } }
    }

    /// Grouping under the user's home folder; no projects until
    /// [`Self::read_user`] or the service gives them.
    pub fn of_user() -> Self {
        Self::new(&ByProject::of_user().home, Known::default())
    }

    /// The user's projects file into `known`, on a thread of its own (a
    /// job of the window `wake` wakes when they are in): the window's
    /// start, never a test's (`cfg!(test)` of this crate is off in the
    /// window's tests, which then read the machine's file, #1059).
    pub fn read_user(known: Known, wake: &crate::Waker) {
        // It fills `known` when done.
        let _ = Self::read(FileStore::of_user(), known, wake.clone());
    }

    /// `store`'s projects into `known` ([`Known::fill`]), on a thread of
    /// its own (none to join: no thread could be had).
    fn read(store: impl ProjectStore + 'static, known: Known, wake: crate::Waker) -> Option<std::thread::JoinHandle<()>> {
        let spawned = nova_jobs::spawn("nova-brain-projects", wake, move || match store.load() {
            Ok(catalog) => known.fill(catalog.projects),
            Err(err) => tracing::warn!(%err, "the projects cannot be read: the chats are grouped by folder"),
        });
        spawned.inspect_err(|err| tracing::warn!(%err, "no thread to read the projects: the chats are grouped by folder")).ok()
    }

    /// Where newer projects go.
    pub fn known(&self) -> Known {
        self.known.clone()
    }

    fn head(&self, p: &Project) -> Group {
        let home = self.folders.home.trim_end_matches('/');
        let detail = p.folder().map(|f| if home.is_empty() { f.to_string() } else { nova_paths::xdg::tilde_in(Path::new(f), Path::new(home)) }).unwrap_or_default();
        let remote = p.folder().is_some_and(|f| crate::remote::of(f).is_some());
        Group { title: p.name.clone(), detail, project: Some(p.id.clone()), remote }
    }
}

impl Grouping for ByProjects {
    fn group(&self, s: &SessionInfo, clock: &Clock) -> Group {
        // The service's rule; a subtask stands under its parent, so the parent's project is not asked.
        let found = self.known.with(|projects| member::project_of(s, |_| None, projects).map(|p| self.head(p)));
        found.unwrap_or_else(|| self.folders.group(s, clock))
    }

    /// Projects and folders in the order of their latest chat, «Система» last.
    fn rank(&self, group: &Group) -> usize {
        usize::from(group.is_system())
    }

    /// Every project has its group, chats or none.
    fn heads(&self) -> Vec<Group> {
        self.known.with(|projects| projects.iter().map(|p| self.head(p)).collect())
    }

    fn home(&self) -> Option<&str> {
        self.folders.home()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::system;
    use nova_agent::Provider;

    fn at(cwd: &str, project: Option<&str>) -> SessionInfo {
        let mut s: SessionInfo = serde_json::from_value(serde_json::json!({ "id": 1, "provider": Provider::CLAUDE, "cwd": cwd, "state": "idle" })).unwrap();
        s.project = project.map(String::from);
        s
    }

    fn grouping() -> ByProjects {
        let known = Known::default();
        known.set(vec![
            Project { id: "p1".into(), name: "Магазин".into(), folders: vec!["/home/u/projects/shop".into(), "/srv/shop-api".into()], ..Project::default() },
            Project { id: "p2".into(), name: "Система".into(), folders: vec!["/etc/nova".into()], ..Project::default() },
        ]);
        ByProjects::new("/home/u", known)
    }

    #[test]
    fn a_projects_sessions_and_chats_in_its_folders_are_one_group() {
        let g = grouping();
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let shop = Group { title: "Магазин".into(), detail: "~/projects/shop".into(), project: Some("p1".into()), remote: false };
        assert_eq!(g.group(&at("/home/u", Some("p1")), &clock), shop, "its dispatcher, wherever it runs");
        assert_eq!(g.group(&at("/srv/shop-api/src", None), &clock), shop, "a chat in its second folder");
        assert_eq!(g.group(&at("/home/u/projects/shop", None), &clock), shop);
        assert_eq!(g.group(&at("/home/u/projects/shop-382a17e7dbb51f39/wt", None), &clock), shop, "Claude Desktop's worktree of its repository");
        assert_eq!(g.group(&at("/home/u/projects/shop-2", None), &clock).title, "shop-2", "a folder of a like name is not it");
        assert_eq!(g.group(&at("/home/u/projects/blog", None), &clock), Group { title: "blog".into(), detail: "~/projects/blog".into(), project: None, remote: false }, "outside projects: by folder");
        assert_eq!(g.group(&at("/home/u/projects/blog", Some("gone")), &clock).title, "blog", "a forgotten project: by folder");
        assert_eq!(g.group(&at("/home/u", None), &clock), Group { title: system().into(), detail: "этот компьютер".into(), project: None, remote: false });
    }

    #[test]
    fn nested_projects_group_as_the_service_counts_them() {
        // ~/projects kept first, ~/projects/NovaOS inside it (#1134).
        let known = Known::default();
        known.set(vec![
            Project { id: "outer".into(), name: "projects".into(), folders: vec!["/home/u/projects".into()], ..Project::default() },
            Project { id: "p1".into(), name: "NovaOS".into(), folders: vec!["/home/u/projects/NovaOS".into()], ..Project::default() },
        ]);
        let g = ByProjects::new("/home/u", known.clone());
        let clock = Clock { now_ms: 0, offset_s: 0 };
        for cwd in ["/home/u/projects/NovaOS/crates", "/home/u/projects/NovaOS-382a17e7dbb51f39/wt"] {
            let s = at(cwd, None);
            let service = known.with(|all| member::project_of(&s, |_| None, all).map(|p| p.id.clone()));
            assert_eq!((g.group(&s, &clock).project, service), (Some("p1".into()), Some("p1".into())), "{cwd}");
        }
        assert_eq!(g.group(&at("/home/u/projects/blog", None), &clock).project.as_deref(), Some("outer"));
    }

    #[test]
    fn the_system_last_even_beside_a_project_of_its_name() {
        let g = grouping();
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let system = g.group(&at("/", None), &clock);
        let named = g.group(&at("/etc/nova", None), &clock);
        assert_ne!(system, named, "the project keeps its folder");
        assert!(g.rank(&system) > g.rank(&named) && g.rank(&named) == g.rank(&g.group(&at("/srv/shop-api", None), &clock)));
    }

    #[test]
    fn a_project_with_no_chats_still_has_its_group() {
        let g = grouping();
        let clock = Clock { now_ms: 0, offset_s: 0 };
        let sessions = [at("/srv/shop-api", None)];
        let heads: Vec<String> = crate::tree::side_list(&sessions, &clock, "", &g).into_iter().filter_map(|l| if let crate::tree::Side::Head(h) = l { Some(h.title) } else { None }).collect();
        assert_eq!(heads, ["Магазин", "Система"], "the project named Система has a group of its own, after the one with chats");
        assert!(crate::tree::side_list(&sessions, &clock, "магаз", &g).iter().all(|l| !matches!(l, crate::tree::Side::Head(h) if h.title == system())), "a search shows only what it found");
        assert_eq!(g.known().get("p2").map(|p| p.name), Some("Система".into()));
    }

    #[test]
    fn newer_projects_are_taken_as_they_come() {
        let g = ByProjects::new("/home/u", Known::default());
        let clock = Clock { now_ms: 0, offset_s: 0 };
        assert_eq!(g.group(&at("/srv/x", Some("p9")), &clock).title, "x");
        g.known().set(vec![Project { id: "p9".into(), name: "Икс".into(), folders: vec!["/srv/x".into()], ..Project::default() }]);
        assert_eq!(g.group(&at("/srv/x", Some("p9")), &clock), Group { title: "Икс".into(), detail: "/srv/x".into(), project: Some("p9".into()), remote: false });
    }

    #[test]
    fn the_file_read_late_leaves_the_services_list() {
        let project = |id: &str| Project { id: id.into(), name: id.into(), folders: vec![format!("/srv/{id}")], ..Project::default() };
        let known = Known::default();
        known.fill(vec![project("file")]);
        assert_eq!(known.get("file").map(|p| p.id), Some("file".into()), "the file, while the service has not listed");
        known.set(vec![project("listed")]);
        known.fill(Vec::new());
        assert_eq!((known.get("listed").map(|p| p.id), known.get("file")), (Some("listed".into()), None), "the service's list stays");
    }

    #[test]
    fn the_projects_file_is_read_off_the_thread() {
        let catalog = nova_agent::projects::Catalog { projects: vec![Project { id: "p1".into(), name: "Из файла".into(), ..Project::default() }], ..Default::default() };
        let store = nova_agent::projects::MemoryStore::with(catalog);
        let known = Known::default();
        ByProjects::read(store, known.clone(), std::sync::Arc::new(|| {})).expect("a thread").join().unwrap();
        assert_eq!(known.get("p1").map(|p| p.name), Some("Из файла".into()));
    }
}
