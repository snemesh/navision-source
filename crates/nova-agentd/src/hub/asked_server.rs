// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a project dispatcher's task may run on the model server its
//! dispatcher named (`start_task`'s `profile`). A project's tasks run on its
//! tasks role, which the user chose; a server of the user's own (a local
//! model) only when that role names it or the user asked for it in words.
//! The service decides, not the tool's description: on 2026-11-11 the
//! NovaOS project's dispatcher put a task on «Local agent» by itself, the
//! task went quiet, and the user had asked for nothing of the kind.
//!
//! «Asked» is read in the user's own latest messages to the dispatcher
//! (never the service's updates): the server's name, or plain words for a
//! local model («на локальной», «local model»).

use super::Hub;
use nova_agent::wire::{Item, Role};

/// How many of the user's latest messages to the dispatcher are read: the
/// one that asked for the work and a couple before it («запускай их на
/// локальной» … «давай»). An older wish is not this task's.
const HEARD: usize = 3;

/// Words that ask for a local model whatever the server is called
/// (lower case, stems: «локальной», «локальную», «локалке»; not «локал»,
/// which «локализация» holds too).
const LOCAL: [&str; 4] = ["локальн", "локалк", "local model", "local llm"];

/// Whether the user's messages `said` name model server `name` or a local
/// model.
pub(super) fn named(said: &[&str], name: &str) -> bool {
    let name = name.trim().to_lowercase();
    said.iter().map(|s| s.to_lowercase()).any(|s| (!name.is_empty() && s.contains(&name)) || LOCAL.iter().any(|w| s.contains(w)))
}

impl Hub {
    /// Whether the user asked dispatcher `id` for model server `profile`
    /// in their latest messages to it.
    pub(super) fn user_asked_for(&self, id: u64, profile: &str) -> bool {
        let Some(slot) = self.sessions.get(&id).filter(|s| s.info.role == Role::Dispatcher) else { return false };
        let said: Vec<&str> = slot
            .journal
            .entries()
            .iter()
            .rev()
            .filter_map(|e| match &e.item {
                Item::User { text, source: None, .. } => Some(text.as_str()),
                _ => None,
            })
            .take(HEARD)
            .collect();
        named(&said, profile)
    }
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn the_server_by_its_name_or_a_local_model_in_words() {
        assert!(named(&["Запусти поиск багов на Local agent"], "Local agent"));
        assert!(named(&["давай", "гоняй это на локальной модели"], "Ollama"), "plain words for a local model");
        assert!(named(&["пусть это делает local model"], "Шлюз"));
        assert!(named(&["на шлюзе, пожалуйста"], "Шлюз"), "any case");
        assert!(!named(&["проверь задачи проекта и перезапусти упавшую"], "Local agent"), "nothing said of a server");
        assert!(!named(&[], "Local agent"));
        assert!(!named(&["что-нибудь"], " "), "an empty name names nothing");
        assert!(!named(&["почини локализацию"], "Local agent"), "a word that only starts alike");
    }

    /// The live case of 2026-11-11: the NovaOS project's dispatcher named
    /// «Local agent» for a task by itself.
    #[test]
    fn a_projects_task_goes_to_a_model_server_only_when_the_role_or_the_user_names_it() {
        use crate::hub::world::World;
        use crate::journal::tests::scratch;
        use nova_agent::{
            projects::{AgentChoice, MemoryStore, Project},
            wire::{Message, Request, Role},
            Autonomy, Provider,
        };
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let folder = std::env::temp_dir().to_string_lossy().into_owned();
        let mut p = Project { name: "NovaOS".into(), folders: vec![folder.clone()], ..Project::default() };
        p.roles.tasks = Some(AgentChoice::new(Provider::CLAUDE));
        let Message::Project { project: p } = w.ask(Request::SaveProject { project: Box::new(p) }) else { panic!() };
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: Some(p.id.clone()) }) else { panic!() };
        let task = |w: &mut World| {
            let create = Request::Create { provider: Provider::CLAUDE, cwd: folder.clone(), model: None, autonomy: Autonomy::Auto, profile: Some("Local agent".into()), role: Role::Chat, parent: Some(d) };
            let Message::Created { id } = w.ask(create) else { panic!() };
            w.hub.list().into_iter().find(|i| i.id == id).unwrap().profile
        };
        w.ask(Request::say(d, "проконтролируй задачи проекта"));
        assert_eq!(task(&mut w), None, "the user asked for no server: the tasks role's agent");
        w.ask(Request::say(d, "а поиск багов запусти на локальной модели"));
        assert_eq!(task(&mut w).as_deref(), Some("Local agent"), "the user asked");
        // The role names a server: always that one.
        let mut q = (*p).clone();
        q.roles.tasks = Some(AgentChoice { profile: Some("Шлюз".into()), ..AgentChoice::new(Provider::CLAUDE) });
        w.ask(Request::SaveProject { project: Box::new(q) });
        assert_eq!(task(&mut w).as_deref(), Some("Шлюз"));
    }
}
