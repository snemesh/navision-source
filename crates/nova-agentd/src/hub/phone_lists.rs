// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Read-only project projections of the existing List/Decisions state.
use super::Hub;
use crate::server::Client;
use nova_agent::{decisions::Source, wire::{Request, Role, State}};
use nova_phone::{Body, ErrorCode, Question, Task, TaskStatus};

fn status(state: State) -> TaskStatus {
    match state {
        State::Asleep => TaskStatus::Asleep,
        State::Idle => TaskStatus::Idle,
        State::Working => TaskStatus::Working,
        State::Waiting => TaskStatus::Waiting,
        State::Unknown => TaskStatus::Unknown,
    }
}

impl Hub {
    pub fn phone_list(&self, client: &Client, project: &str, request: Request) -> Result<Body, ErrorCode> {
        if !self.catalog.iter().any(|p| p.id == project) { return Err(ErrorCode::Forbidden); }
        match request {
            Request::List => {
                let tasks = self.list_for(client).into_iter()
                    .filter(|s| s.role == Role::Chat && self.phone_member(project, s.id))
                    .map(|s| Task { id: s.id, session: s.id, project: project.into(), title: s.title, status: status(s.state) }).collect();
                Ok(Body::Tasks { project: project.into(), tasks })
            }
            Request::Decisions => {
                let questions = self.decisions(client).into_iter()
                    .filter(|d| matches!(d.source, Source::Question | Source::Words) && self.phone_member(project, d.id))
                    .map(|d| Question {
                        id: d.approval, task: d.id, project: project.into(), prompt: d.text,
                        options: None, revision: None,
                    }).collect();
                Ok(Body::Questions { project: project.into(), questions })
            }
            _ => Err(ErrorCode::Unsupported),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{projects::{MemoryStore, Project}, wire::Message, Approval, Event, Tool};

    #[test]
    fn lists_are_project_scoped_and_permissions_are_withheld() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let mut projects = vec![];
        for name in ["A", "B"] {
            let folder = w.dir.join(name);
            std::fs::create_dir_all(&folder).unwrap();
            let Message::Project { project } = w.ask(Request::SaveProject {
                project: Box::new(Project { name: name.into(), folders: vec![folder.to_string_lossy().into()], ..Project::default() }),
            }) else { panic!() };
            projects.push(project.id);
        }
        let mut tasks = vec![];
        for (index, project) in projects.iter().enumerate() {
            let task = w.create();
            w.ask(Request::JoinProject { id: task, project: project.clone() });
            w.ask(Request::say(task, format!("Task {index}")));
            let event = Event::Approval(Approval { id: format!("question-{index}"), reason: None,
                tool: Tool::Other { name: nova_agent::QUESTION_TOOL.into(), input: serde_json::json!({
                    "questions": [{"question": format!("Continue {index}?"), "options": [{"label":"Yes"},{"label":"No"}]}]
                }) },
            });
            let generation = w.hub.sessions[&task].generation;
            w.hub.on_event(task, generation, event, w.now);
            w.later(std::time::Duration::ZERO);
            tasks.push(task);
        }
        let permission = w.create();
        w.ask(Request::JoinProject { id: permission, project: projects[0].clone() });
        w.ask(Request::say(permission, "permission task"));
        let generation = w.hub.sessions[&permission].generation;
        w.hub.on_event(permission, generation, crate::hub::world::approval("private-command"), w.now);
        w.later(std::time::Duration::ZERO);
        for (index, project) in projects.iter().enumerate() {
            let Body::Questions { questions, .. } = w.hub.phone_list(&w.client, project, Request::Decisions).unwrap() else { panic!() };
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].task, tasks[index]);
            assert!(questions[0].prompt.contains(&format!("Continue {index}?")));
            assert!(questions[0].options.is_none() && questions[0].revision.is_none());
            let Body::Tasks { tasks: list, .. } = w.hub.phone_list(&w.client, project, Request::List).unwrap() else { panic!() };
            assert!(list.iter().any(|t| t.id == tasks[index]));
            assert!(list.iter().all(|t| t.project == *project && t.id != tasks[1-index]));
        }
        assert_eq!(w.hub.phone_list(&w.client, "missing", Request::List), Err(ErrorCode::Forbidden));
        assert_eq!(w.hub.phone_list(&w.client, &projects[0], Request::Answer {
            id: permission, approval: "private-command".into(), decision: nova_agent::Decision::Allow,
        }), Err(ErrorCode::Unsupported));
    }
}
