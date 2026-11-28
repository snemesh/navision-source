// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A folder's group made a project on first use. A group of the sidebar
//! that is no project yet — chats in a folder under `~/projects` or
//! anywhere else — has the project's own items: «Новая задача в проекте»
//! and «Диспетчер проекта» (its menu, its «+»). Pressing one saves a
//! project of the folder, named as the group, through the service (the only
//! writer of the projects), and once it is saved does what was pressed, as
//! a project's menu does; so every folder of work gets its dispatcher
//! without the project page first (2026-11-10: владелец looked for them in a
//! folder's menu). The project's roles stay empty: its agents run what
//! Settings chooses, as everywhere else, until the user edits it.

use super::{Ask, Form, Project, Reply};
use crate::tree::{Clock, Group, Side};
use crate::BrainApp;

/// What to do with a folder's project once it is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// A new task (chat) in it.
    NewTask,
    /// Show its dispatcher, made if there is none.
    Dispatcher,
}

/// The absolute folder of group `head` if it is a folder that is no project:
/// not «Система», not another computer's, not the cloud's or a day.
/// `home`: the user's home folder, for the head's `~`.
pub fn folder_of(head: &Group, home: &str) -> Option<String> {
    if head.project.is_some() || head.remote || head.is_system() || crate::cloud::is_head(head) {
        return None;
    }
    let detail = head.detail.trim_end_matches('/');
    let path = match detail.strip_prefix('~') {
        Some(rest) if rest.starts_with('/') && !home.is_empty() => format!("{}{rest}", home.trim_end_matches('/')),
        Some(_) => return None,
        None if detail.starts_with('/') => detail.to_string(),
        None => return None,
    };
    (path.len() > 1).then_some(path)
}

/// A new project of `folder`, named `title`.
fn project_of(title: &str, folder: &str) -> Project {
    Project { name: title.to_string(), folders: vec![folder.to_string()], ..Project::default() }
}

impl BrainApp {
    /// The folder of group `key` ([`Group::key`]) that is no project yet,
    /// as the sidebar shows it as of `clock`.
    pub fn group_folder(&self, key: &str, clock: &Clock) -> Option<String> {
        let lines = crate::tree::side_list(&self.sessions, clock, "", self.grouping.as_ref());
        let home = self.grouping.home().map_or_else(|| nova_paths::xdg::home().to_string_lossy().into_owned(), String::from);
        crate::history::with_pasts(lines, self, clock).iter().find_map(|l| match l {
            Side::Head(h) if h.key() == key => folder_of(h, &home),
            _ => None,
        })
    }

    /// «Новая задача» or «Диспетчер проекта» of folder `group`: its folder
    /// saved as a project named as the group, then `then`. Nothing while a
    /// save is with the service, or when the group is no folder.
    pub fn adopt_group(&mut self, group: &crate::tree::GroupId, then: Then, clock: &Clock) {
        let (key, title) = (group.key.as_str(), group.title.as_str());
        let Some(folder) = self.group_folder(key, clock) else { return };
        if self.projects.busy {
            return;
        }
        let project = project_of(title, &folder);
        self.projects.busy = true;
        self.projects.adopting = Some((then, project.clone()));
        self.ask_projects(Ask::Save(Box::new(project)));
    }

    /// The service answered a save: when it was a folder's, what to do
    /// next, what came of it and the project asked for.
    pub(super) fn adopted(&mut self, reply: &Reply) -> Option<(Then, Result<Project, String>, Project)> {
        let Reply::Saved(saved) = reply else { return None };
        let (then, asked) = self.projects.adopting.take()?;
        Some((then, saved.clone().map(|p| *p), asked))
    }

    /// After a folder's save: the project is known at once (the list the
    /// service sends next confirms it) and `then` is done; a refusal opens
    /// the project page on the folder, saying why.
    pub(super) fn after_adopt(&mut self, then: Then, saved: Result<Project, String>, asked: Project) {
        match saved {
            Ok(p) => {
                self.projects.known.put(p.clone());
                if !self.projects.list.iter().any(|q| q.id == p.id) {
                    self.projects.list.push(p.clone());
                }
                match then {
                    Then::NewTask => self.new_chat_in(&p.id),
                    Then::Dispatcher => self.open_project_dispatcher(&p.id),
                }
            }
            Err(err) => {
                self.projects.show(Some(Form::new(asked)));
                self.projects.status = Some(super::said(crate::words::forms::project_unsaved(), &err));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(title: &str, detail: &str) -> Group {
        Group { title: title.into(), detail: detail.into(), project: None, remote: false }
    }

    #[test]
    fn a_folders_group_names_its_folder() {
        assert_eq!(folder_of(&head("NovaOS", "~/projects/NovaOS"), "/home/u").as_deref(), Some("/home/u/projects/NovaOS"));
        assert_eq!(folder_of(&head("srv", "/srv/site/"), "/home/u").as_deref(), Some("/srv/site"));
    }

    #[test]
    fn no_folder_for_a_project_the_machine_another_computer_or_a_day() {
        let project = Group { project: Some("p1".into()), ..head("Веб", "~/projects/web") };
        assert_eq!(folder_of(&project, "/home/u"), None, "already a project");
        assert_eq!(folder_of(&head(crate::tree::system(), "~"), "/home/u"), None, "«Система»");
        let remote = Group { remote: true, ..head("NovaOS · mac", "/Users/s/NovaOS") };
        assert_eq!(folder_of(&remote, "/home/u"), None, "another computer's");
        assert_eq!(folder_of(&head("Сегодня", ""), "/home/u"), None, "a day");
        assert_eq!(folder_of(&head("x", "~"), "/home/u"), None, "home itself is the machine's");
        assert_eq!(folder_of(&head("x", "/"), "/home/u"), None, "and the root");
    }

    #[test]
    fn its_project_is_named_as_the_group() {
        let p = project_of("NovaOS", "/home/u/projects/NovaOS");
        assert!(p.id.is_empty(), "the service gives the id");
        assert_eq!((p.name.as_str(), p.folders.as_slice()), ("NovaOS", &["/home/u/projects/NovaOS".to_string()][..]));
    }
}
