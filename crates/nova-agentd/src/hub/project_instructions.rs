// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's dispatcher rewrites its project's instructions
//! ([`Project::instructions`], what every agent of the project is told):
//! [`Request::ProjectInstructions`], its tool `set_project_instructions`.
//! Narrow on purpose: the rest of a project — its folders, roles, what its
//! archive runs — stays the user's ([`Request::SaveProject`] is refused at
//! the dispatcher's door), and only the asking dispatcher's own project is
//! written. The answer says what the text was, so the dispatcher's journal
//! (the tool's call and answer) keeps the old text, the new one and why.
//!
//! [`Request::ProjectInstructions`]: nova_agent::wire::Request::ProjectInstructions
//! [`Request::SaveProject`]: nova_agent::wire::Request::SaveProject

use super::Hub;
use crate::{doors::Door, server::Client};
#[cfg(doc)]
use nova_agent::projects::Project;

impl Hub {
    /// `client`'s dispatcher sets its project's instructions to `text`
    /// (`why`: its reason): what changed, for its journal.
    pub(super) fn set_project_instructions(
        &mut self, client: &Client, text: String, why: String, reply: std::sync::mpsc::Sender<nova_agent::wire::Message>,
    ) -> Result<(), String> {
        let me = match client.door {
            Door::Dispatcher => self.asking_dispatcher(client).ok_or("no dispatcher of yours is known to the service")?,
            Door::Task => return Err("a project's instructions are the user's and its dispatcher's".into()),
            Door::Full => return Err("only a project's dispatcher sets them this way; the user changes a project whole".into()),
        };
        let id = self.project_of_dispatcher(me).ok_or("you are the system's dispatcher: you have no project")?.to_string();
        let expected = self.project(&id)?.revision;
        self.queue_project(super::project_io::Operation::Instructions {
            id, expected, text, why, author: format!("dispatcher:{me}"),
        }, reply)
    }

}

#[cfg(test)]
mod tests {
    use crate::{doors::Door, hub::world::World, journal::tests::scratch};
    use nova_agent::{
        projects::{MemoryStore, Project},
        wire::{Message, Request, Role},
    };

    /// A world with project «Веб» told `instructions`, and the client of its dispatcher's door.
    fn project(instructions: &str) -> (World, String, crate::server::Client) {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let dir = w.dir.join("web");
        std::fs::create_dir_all(&dir).unwrap();
        let made = Project { name: "Веб".into(), folders: vec![dir.to_string_lossy().into()], instructions: instructions.into(), ..Project::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(made) }) else { panic!() };
        assert!(w.hub.list().iter().any(|i| i.role == Role::Dispatcher && i.project.as_deref() == Some(project.id.as_str())));
        let door = w.client.clone().behind(Door::Dispatcher);
        (w, project.id, door)
    }

    fn set(text: &str, why: &str) -> Request {
        Request::ProjectInstructions { text: text.into(), why: why.into() }
    }

    fn kept(w: &mut World, id: &str) -> Project {
        let Message::Projects { projects } = w.ask(Request::Projects) else { panic!() };
        projects.into_iter().find(|p| p.id == id).unwrap()
    }

    #[test]
    fn its_dispatcher_rewrites_only_the_instructions_and_hears_what_they_were() {
        let (mut w, id, door) = project("Отвечай кратко.");
        let roles = kept(&mut w, &id).roles;
        let Message::Said { text } = w.ask_as(&door, set("  Отвечай кратко. Приёмка — по цели.  ", "урок из задачи 5")) else { panic!() };
        assert!(text.contains("«Веб»") && text.contains("They were: «Отвечай кратко.»") && text.contains("Why: урок из задачи 5."), "{text}");
        let now = kept(&mut w, &id);
        assert_eq!(now.instructions, "Отвечай кратко. Приёмка — по цели.");
        assert_eq!(now.roles, roles, "nothing else of the project changes");
        let Message::Said { text } = w.ask_as(&door, set("Отвечай кратко. Приёмка — по цели.", "")) else { panic!() };
        assert!(text.contains("nothing changed"), "{text}");
    }

    #[test]
    fn nobody_else_sets_them_this_way_and_a_change_requires_a_reason() {
        let (mut w, id, door) = project("");
        let refused = |m: Message| matches!(m, Message::Error { .. });
        assert!(refused(w.ask(set("x", ""))), "the user's door changes a project whole");
        let task = w.client.clone().behind(Door::Task);
        assert!(refused(w.ask_as(&task, set("x", ""))), "a task never");
        assert!(refused(w.ask_as(&door, set(&"я".repeat(20_001), ""))), "a changed instruction needs a reason");
        assert_eq!(kept(&mut w, &id).instructions, "");
    }

    #[test]
    fn the_systems_dispatcher_has_no_project_to_write() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        assert!(w.hub.list().iter().any(|i| i.id == id && i.role == Role::Dispatcher));
        let door = w.client.clone().behind(Door::Dispatcher);
        let Message::Error { message } = w.ask_as(&door, set("x", "")) else { panic!() };
        assert!(message.contains("no project"), "{message}");
    }
}
