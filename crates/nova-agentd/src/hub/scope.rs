// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's sessions as the service counts them: the one rule of
//! [`member`] over the projects kept now ([`Hub::catalog`]). The list by a
//! project dispatcher's door, its briefs and messages, rounds,
//! `tidy_project`, `project_status` and the window's «Архивировать
//! завершённые» all ask here, so «the project's tasks» are the same
//! sessions everywhere: the dispatcher's tasks, the user's chats in the
//! project, their subtasks and chats working in its folders.
//!
//! Nothing here reads the disk: the projects are the copy the hub keeps
//! from the last load or save.

use super::{Hub, Slot};
use nova_agent::{
    projects::member,
    wire::{Role, SessionInfo},
};

impl Hub {
    /// The project session `info` is of (its id); `None`: of none.
    pub(super) fn project_of(&self, info: &SessionInfo) -> Option<&str> {
        member::project_of(info, |p| self.sessions.get(&p).map(|s| &s.info), &self.catalog).map(|p| p.id.as_str())
    }

    /// The folders of project `project`, as the hub keeps it now; none for
    /// a project forgotten since.
    pub(super) fn folders_of_project(&self, project: &str) -> Vec<String> {
        self.catalog.iter().find(|p| p.id == project).map(|p| p.folders.clone()).unwrap_or_default()
    }

    /// Where session `id` works and its project's folders (file links v1, `phone::serve::links`): the folders a phone
    /// may open the files of that the session's agent names. `None`: no such session.
    #[cfg(any(test, feature = "phone-owner"))]
    pub(crate) fn phone_folders(&self, id: u64) -> Option<(String, Vec<String>)> {
        let info = &self.sessions.get(&id)?.info;
        let project = self.project_of(info).map(|p| self.folders_of_project(p)).unwrap_or_default();
        Some((info.cwd.clone(), project))
    }

    /// The sessions of project `project` (`None`: of no project) a
    /// dispatcher looks after: never a dispatcher, nor a chat's voice.
    pub(super) fn members<'a>(&'a self, project: Option<&'a str>) -> impl Iterator<Item = &'a Slot> + 'a {
        self.sessions.values().filter(move |s| !matches!(s.info.role, Role::Dispatcher | Role::Companion) && self.project_of(&s.info) == project)
    }

    /// The project dispatcher `id` looks after, as the user started it
    /// (`None`: the system's dispatcher, or no such dispatcher). A project
    /// forgotten since still names its id: its dispatcher then sees no
    /// sessions, never the system's whole list.
    pub(super) fn project_of_dispatcher(&self, id: u64) -> Option<&str> {
        self.sessions.get(&id).filter(|s| s.info.role == Role::Dispatcher).and_then(|s| s.info.project.as_deref())
    }

    /// Whether session `id` is task of dispatcher `me`, or a subtask of one.
    pub(super) fn is_task_of(&self, id: u64, me: u64) -> bool {
        let mut at = id;
        // Subtasks nest a few levels; a loop of parents ends here.
        for _ in 0..8 {
            match self.sessions.get(&at).and_then(|s| s.info.parent) {
                Some(p) if p == me => return true,
                Some(p) => at = p,
                None => return false,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        projects::{MemoryStore, Project},
        wire::{Message, Request, Role},
        Autonomy, Provider,
    };

    fn save(w: &mut World, name: &str, folder: &str) -> String {
        std::fs::create_dir_all(folder).unwrap();
        match w.ask(Request::SaveProject { project: Box::new(Project { name: name.into(), folders: vec![folder.into()], ..Project::default() }) }) {
            Message::Project { project } => project.id,
            other => panic!("{other:?}"),
        }
    }

    fn chat(w: &mut World, cwd: &str) -> u64 {
        let create = Request::Create { provider: Provider::CLAUDE, cwd: cwd.into(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: None };
        match w.ask(create) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn members_are_counted_by_the_one_rule_and_nested_folders_go_to_the_deepest() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let root = std::env::temp_dir().join(format!("nova-scope-{}", std::process::id()));
        let (outer, inner) = (root.to_string_lossy().into_owned(), root.join("inner").to_string_lossy().into_owned());
        let (a, b) = (save(&mut w, "Внешний", &outer), save(&mut w, "Внутренний", &inner));
        let tree = format!("{inner}/.nova/worktrees/s1");
        std::fs::create_dir_all(&tree).unwrap();
        let (in_a, in_b) = (chat(&mut w, &outer), chat(&mut w, &tree));
        let elsewhere = chat(&mut w, "/");
        let ids = |p: Option<&str>| w.hub.members(p).map(|s| s.info.id).collect::<Vec<_>>();
        assert_eq!(ids(Some(&a)), vec![in_a]);
        assert_eq!(ids(Some(&b)), vec![in_b], "the deeper project's, not both");
        assert_eq!(ids(None), vec![elsewhere]);
        assert_eq!(w.ask(Request::JoinProject { id: elsewhere, project: b.clone() }), Message::Ok);
        assert_eq!(w.hub.members(Some(&b)).count(), 2, "joined by the user's word");
        std::fs::remove_dir_all(root).ok();
    }

    fn dispatcher(w: &mut World, project: Option<&str>, pid: u32) -> u64 {
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: project.map(String::from) }) else { panic!() };
        w.fakes.lock().unwrap().pid = Some(pid);
        w.ask(Request::say(id, "привет"));
        id
    }

    #[test]
    fn each_projects_dispatcher_runs_its_own_project_and_never_the_others() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let root = std::env::temp_dir().join(format!("nova-scope-two-{}", std::process::id()));
        let (fa, fb) = (root.join("a").to_string_lossy().into_owned(), root.join("b").to_string_lossy().into_owned());
        let (a, b) = (save(&mut w, "А", &fa), save(&mut w, "Б", &fb));
        let system = dispatcher(&mut w, None, 100);
        let (da, db) = (dispatcher(&mut w, Some(&a), 200), dispatcher(&mut w, Some(&b), 300));
        // The user's chat started in project A, one only working in its folder, and B's task.
        let joined = chat(&mut w, "/");
        assert_eq!(w.ask(Request::JoinProject { id: joined, project: a.clone() }), Message::Ok);
        let in_folder = chat(&mut w, &fa);
        let task_b = {
            let create = Request::Create { provider: Provider::CLAUDE, cwd: fb.clone(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(db) };
            let Message::Created { id } = w.ask(create) else { panic!() };
            id
        };
        let door = |w: &World, pid: u32| w.client.clone().behind(crate::doors::Door::Dispatcher).with_chain(vec![777, pid]);
        let listed = |w: &mut World, pid: u32| {
            let Message::Sessions { sessions, .. } = w.ask_as(&door(w, pid), Request::List) else { panic!() };
            sessions.into_iter().map(|s| s.id).collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(listed(&mut w, 200), [da, joined, in_folder].into(), "A's dispatcher: itself and the user's work in A");
        assert_eq!(listed(&mut w, 300), [db, task_b].into(), "B's: its task, nothing of A's");
        assert!(listed(&mut w, 100).is_superset(&[system, joined, in_folder, task_b].into()), "the system's sees all as before");
        let (as_a, as_b) = (door(&w, 200), door(&w, 300));
        assert!(matches!(w.ask_as(&as_a, Request::Brief { id: joined }), Message::Brief { .. }), "A reads the user's chat in A");
        assert!(matches!(w.ask_as(&as_a, Request::say(in_folder, "как дела?")), Message::Ok | Message::Said { .. }), "and tells it");
        for req in [Request::Brief { id: task_b }, Request::say(task_b, "x"), Request::AskArchive { id: da, tasks: vec![task_b] }, Request::Interrupt { id: task_b }] {
            assert!(matches!(w.ask_as(&as_a, req.clone()), Message::Error { .. }), "A never reaches B's: {req:?}");
        }
        assert!(matches!(w.ask_as(&as_b, Request::Brief { id: joined }), Message::Error { .. }), "nor B A's");
        assert!(matches!(w.ask_as(&as_a, Request::Interrupt { id: joined }), Message::Error { .. }), "stopping the user's chat is the user's");
        // A quiet chat of the user's in the project: its dispatcher may ask the user to archive it, never archive it (#1102).
        assert!(matches!(w.ask_as(&as_a, Request::Close { id: joined }), Message::Error { .. }), "not by its own hand");
        assert!(matches!(w.ask_as(&as_a, Request::AskArchive { id: da, tasks: vec![joined] }), Message::ArchiveAsked { .. }), "asked");
        assert!(w.hub.list().iter().any(|s| s.id == joined), "and still open until the user allows it");
        std::fs::remove_dir_all(root).ok();
    }
}
