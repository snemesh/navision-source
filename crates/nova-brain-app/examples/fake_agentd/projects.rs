// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Projects as the service keeps them, in memory: listed, saved (a new one
//! named `p1`, `p2`… — checked as the service checks them, a folder that
//! is not there refused), deleted; a dispatcher per project in its main
//! folder on the CLI of its dispatcher role; a task of a project's
//! dispatcher on the CLI of its tasks role; a chat joined to a project.

use super::dispatcher::dispatcher_session;
use super::world::World;
use nova_agent::{
    projects::Project,
    wire::{Message, Role},
    Provider,
};

impl World {
    pub(crate) fn save_project(&mut self, project: Project) -> Message {
        let mut project = match project.checked() {
            Ok(p) => p,
            Err(message) => return Message::Error { message },
        };
        if let Some(f) = project.folders.iter().find(|f| !std::path::Path::new(f).is_dir()) {
            return Message::Error { message: format!("{f} is not a folder") };
        }
        if project.id.is_empty() {
            self.made += 1;
            project.id = format!("p{}", self.made);
            self.projects.push(project.clone());
        } else {
            let Some(kept) = self.projects.iter_mut().find(|p| p.id == project.id) else {
                return Message::Error { message: format!("no project {}", project.id) };
            };
            *kept = project.clone();
        }
        Message::Project { project: Box::new(project) }
    }

    pub(crate) fn delete_project(&mut self, id: &str) -> Message {
        let before = self.projects.len();
        self.projects.retain(|p| p.id != id);
        if self.projects.len() == before {
            return Message::Error { message: format!("no project {id}") };
        }
        Message::Ok
    }

    pub(crate) fn join_project(&mut self, id: u64, project: String) -> Message {
        if !self.projects.iter().any(|p| p.id == project) {
            return Message::Error { message: format!("no project {project}") };
        }
        match self.sessions.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.project = Some(project);
                Message::Ok
            }
            None => Message::Error { message: format!("no session {id}") },
        }
    }

    /// The dispatcher of `project` (`None`: the system's), made on first ask.
    pub(crate) fn dispatcher(&mut self, project: Option<String>) -> Message {
        if let Some(d) = self.sessions.iter().find(|s| s.role == Role::Dispatcher && s.project == project) {
            return Message::Created { id: d.id };
        }
        let p = match &project {
            Some(id) => match self.projects.iter().find(|p| p.id == *id) {
                Some(p) => Some(p.clone()),
                None => return Message::Error { message: format!("no project {id}") },
            },
            None => None,
        };
        let id = self.next_id;
        self.next_id += 1;
        let mut s = dispatcher_session(id);
        if let Some(p) = p {
            s.cwd = p.folder().unwrap_or("/").to_string();
            s.title = format!("Диспетчер · {}", p.name);
            if let Some(c) = &p.roles.dispatcher {
                s.provider = c.provider;
                s.model = c.model().map(String::from);
            }
            s.project = Some(p.id);
        }
        self.sessions.insert(0, s);
        Message::Created { id }
    }

    /// The CLI, folder and project of a task dispatcher `id` starts.
    pub(crate) fn task_agent(&self, id: u64, home: &str) -> (Provider, String, Option<String>) {
        let project = self.sessions.iter().find(|s| s.id == id).and_then(|d| d.project.clone()).and_then(|p| self.projects.iter().find(|x| x.id == p).cloned());
        match project {
            Some(p) => (p.roles.tasks.as_ref().map_or(Provider::CLAUDE, |c| c.provider), p.folder().unwrap_or(home).to_string(), Some(p.id)),
            None => (Provider::CLAUDE, home.to_string(), None),
        }
    }
}
