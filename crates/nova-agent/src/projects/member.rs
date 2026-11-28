// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which project a session is of: the one rule the service, the
//! dispatcher's door and every tool of a project's dispatcher share, so
//! that «the project's tasks» mean the same sessions everywhere
//! (`docs/brain-ui/projects.md`, «Чьи сессии видит Диспетчер проекта»).
//!
//! In order, the first that answers:
//! 1. A dispatcher is of the project it was started for (the system's is of none).
//! 2. A session joined to a project the user keeps (`SessionInfo::project`):
//!    the dispatcher's tasks, chats started by «Новая задача в проекте».
//! 3. A session with a parent is of its parent's project, at any depth: a
//!    subtask of a project's chat, a task of a dispatcher. A task of the
//!    system's dispatcher is of no project wherever it works, so that two
//!    dispatchers never share a session.
//! 4. Else by its folder, the topmost session's: the project whose folder
//!    holds it, the deepest one when project folders nest
//!    (`~/projects` and `~/projects/NovaOS`: a chat in
//!    `~/projects/NovaOS/.nova/worktrees/s1` is NovaOS's). A folder of
//!    Claude Desktop's worktrees of a repository (`~/projects/NovaOS-<16 hex>/wt`)
//!    stands for the repository's ([`repository`]).
//!
//! The Помощник's window groups its sidebar and starts new chats by the
//! same functions (#1134): two rules drifted apart once.

use super::Project;
use crate::wire::{Role, SessionInfo};

/// How many parents up the chain is followed: subtasks nest a few levels
/// at most (`docs/system-brain/subtasks.md`), and whatever the sessions
/// say, a loop of parents ends here.
const DEPTH: usize = 8;

/// The project of `info` among `projects`; `session` finds a session by id
/// (its parent). `None`: of no project.
pub fn project_of<'a, 'p>(info: &'a SessionInfo, session: impl Fn(u64) -> Option<&'a SessionInfo>, projects: &'p [Project]) -> Option<&'p Project> {
    let known = |id: &Option<String>| id.as_deref().and_then(|id| projects.iter().find(|p| p.id == id));
    let mut at = info;
    for _ in 0..=DEPTH {
        if at.role == Role::Dispatcher {
            return known(&at.project);
        }
        if let Some(p) = known(&at.project) {
            return Some(p);
        }
        match at.parent.and_then(&session) {
            Some(parent) => at = parent,
            None => break,
        }
    }
    by_folder(&at.cwd, projects)
}

/// The project whose folder holds `cwd` (or the repository Claude Desktop
/// made `cwd` a worktree of, [`repository`]): the deepest folder when
/// several do, the first project kept when two name the same folder.
pub fn by_folder<'p>(cwd: &str, projects: &'p [Project]) -> Option<&'p Project> {
    let repo = repository(cwd);
    let paths = [Some(cwd), repo.as_deref()];
    let held = |f: &String| paths.iter().flatten().any(|path| holds(f, path));
    let depth = |p: &Project| p.folders.iter().filter(|f| held(f)).map(|f| f.trim_end_matches('/').len()).max();
    let mut best: Option<(&Project, usize)> = None;
    for p in projects {
        if let Some(d) = depth(p) {
            if best.is_none_or(|(_, b)| d > b) {
                best = Some((p, d));
            }
        }
    }
    best.map(|(p, _)| p)
}

/// A folder's name without the hash Claude Desktop gives the folder of a
/// repository's worktrees («NovaOS-382a17e7dbb51f39» → «NovaOS»).
pub fn folder_name(folder: &str) -> &str {
    match folder.rsplit_once('-') {
        Some((name, hash)) if !name.is_empty() && hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => name,
        _ => folder,
    }
}

/// `path` in the repository Claude Desktop made a worktree folder of
/// («~/projects/NovaOS-382a17e7dbb51f39/wt» → «~/projects/NovaOS/wt»);
/// `None` when no folder of it is one.
pub fn repository(path: &str) -> Option<String> {
    let out = path.split('/').map(folder_name).collect::<Vec<_>>().join("/");
    (out != path).then_some(out)
}

/// Whether folder `folder` is `path` or holds it.
pub(super) fn holds(folder: &str, path: &str) -> bool {
    let (folder, path) = (folder.trim_end_matches('/'), path.trim_end_matches('/'));
    (folder.is_empty() && path.starts_with('/')) || path == folder || path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn project(id: &str, folders: &[&str]) -> Project {
        Project { id: id.into(), name: id.into(), folders: folders.iter().map(|f| f.to_string()).collect(), ..Project::default() }
    }

    fn session(id: u64, cwd: &str, role: Role, parent: Option<u64>, project: Option<&str>) -> SessionInfo {
        let mut info: SessionInfo = serde_json::from_str(&format!(r#"{{"id":{id},"provider":"claude","cwd":"{cwd}","state":"idle"}}"#)).unwrap();
        (info.role, info.parent, info.project) = (role, parent, project.map(String::from));
        info
    }

    /// Two projects side by side and one inside a third: `web` in
    /// ~/projects/web, `nova` in ~/projects/NovaOS, `all` over ~/projects.
    fn projects() -> Vec<Project> {
        vec![project("all", &["/home/u/projects"]), project("nova", &["/home/u/projects/NovaOS/"]), project("web", &["/home/u/projects/web", "/srv/web"])]
    }

    fn of(list: &[SessionInfo], id: u64) -> Option<String> {
        let by: HashMap<u64, &SessionInfo> = list.iter().map(|s| (s.id, s)).collect();
        let all = projects();
        project_of(by[&id], |p| by.get(&p).copied(), &all).map(|p| p.id.clone())
    }

    #[test]
    fn the_deepest_folder_wins_and_a_worktree_is_its_projects() {
        let all = projects();
        let at = |cwd| by_folder(cwd, &all).map(|p| p.id.as_str());
        assert_eq!(at("/home/u/projects/NovaOS"), Some("nova"));
        assert_eq!(at("/home/u/projects/NovaOS/.nova/worktrees/s190"), Some("nova"), "a worktree inside the project");
        assert_eq!(at("/home/u/projects/NovaOS-old"), Some("all"), "a folder named alike is not inside");
        assert_eq!(at("/home/u/projects/web/src/"), Some("web"));
        assert_eq!(at("/srv/web"), Some("web"), "any of its folders");
        assert_eq!(at("/home/u/projects"), Some("all"));
        assert_eq!(at("/home/u"), None);
        assert_eq!(at("/home/u/projects/NovaOS-382a17e7dbb51f39/wt"), Some("nova"), "Claude Desktop's worktree: its repository's (#1134)");
        assert_eq!(at("/home/u/projects/NovaOS-382a17e7dbb51f3"), Some("all"), "a hash is 16 hex digits");
        let twins = [project("a", &["/p"]), project("b", &["/p"])];
        assert_eq!(by_folder("/p/x", &twins).map(|p| p.id.as_str()), Some("a"), "the first kept, not whichever");
    }

    #[test]
    fn joined_parented_or_by_folder() {
        let list = [
            session(1, "/home/u/projects/NovaOS", Role::Dispatcher, None, Some("nova")),
            session(2, "/home/u/projects/NovaOS/.nova/worktrees/s2", Role::Chat, Some(1), Some("nova")),
            // A subtask of the task: no project of its own.
            session(3, "/tmp/elsewhere", Role::Chat, Some(2), None),
            // The user's chat started in the project (joined) and one only working there.
            session(4, "/home/u", Role::Chat, None, Some("nova")),
            session(5, "/home/u/projects/NovaOS/.nova/worktrees/s5", Role::Chat, None, None),
            // A subtask of that chat, wherever it works.
            session(6, "/tmp", Role::Chat, Some(5), None),
            // The other project's.
            session(7, "/home/u/projects/web", Role::Chat, None, None),
            // A joined project wins over the folder.
            session(8, "/home/u/projects/web", Role::Chat, None, Some("nova")),
            // A project forgotten since: by its folder.
            session(9, "/home/u/projects/web", Role::Chat, None, Some("gone")),
            session(10, "/home/u", Role::Chat, None, None),
        ];
        let want = [(1, Some("nova")), (2, Some("nova")), (3, Some("nova")), (4, Some("nova")), (5, Some("nova")), (6, Some("nova")), (7, Some("web")), (8, Some("nova")), (9, Some("web")), (10, None)];
        for (id, project) in want {
            assert_eq!(of(&list, id).as_deref(), project, "session {id}");
        }
    }

    #[test]
    fn dispatchers_never_share_a_session() {
        let list = [
            // The system's dispatcher works in ~ and its task in a project's folder.
            session(1, "/home/u", Role::Dispatcher, None, None),
            session(2, "/home/u/projects/NovaOS", Role::Chat, Some(1), None),
            session(3, "/home/u/projects/NovaOS/x", Role::Chat, Some(2), None),
            // A project's dispatcher is of its own project, never of the one its folder is in.
            session(4, "/home/u/projects/NovaOS", Role::Dispatcher, None, Some("web")),
            // The system's dispatcher itself, in a project's folder.
            session(5, "/home/u/projects/web", Role::Dispatcher, None, None),
        ];
        for (id, project) in [(1, None), (2, None), (3, None), (4, Some("web")), (5, None)] {
            assert_eq!(of(&list, id).as_deref(), project, "session {id}");
        }
    }

    #[test]
    fn a_loop_of_parents_ends() {
        let list = [session(1, "/home/u/projects/web", Role::Chat, Some(2), None), session(2, "/home/u/projects/web", Role::Chat, Some(1), None)];
        assert_eq!(of(&list, 1).as_deref(), Some("web"));
        let orphan = [session(1, "/home/u/projects/NovaOS", Role::Chat, Some(99), None)];
        assert_eq!(of(&orphan, 1).as_deref(), Some("nova"), "a parent gone: its own folder");
    }
}
