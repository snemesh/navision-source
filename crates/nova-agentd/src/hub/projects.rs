// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's projects ([`nova_agent::projects`]): the requests that list,
//! keep and forget them, and what a project's sessions run — a task the
//! agent of the project's tasks role, every session the roles and
//! instructions as kept now (`dispatch::configure` reads them as each
//! agent starts). The dispatcher of a project is in [`super::dispatch`]; a
//! project has it from the moment it is made (and one made before that
//! gets it at the service's next start).
//!
//! The service is the only writer. All request mutations use project_io,
//! an ordered worker queue; reads on hub use the last committed cache. A project's sessions keep a copy of it
//! ([`super::Slot::project`]) made anew on every save, so starting an agent
//! reads nothing from the disk.

use super::Hub;
use nova_agent::{
    projects::{Catalog, Project, ProjectStore},
    wire::Role,
    Provider,
};

impl Hub {
    /// Keep projects in `store` from now on (the daemon: the user's file).
    pub fn set_projects(&mut self, store: Box<dyn ProjectStore>) {
        let loaded = store.load();
        self.project_io = super::project_io::State::with(store);
        match loaded {
            Ok(catalog) => {
                drop(self.refresh(&catalog));
                // Projects made before every project had one get theirs now.
                for project in &catalog.projects {
                    self.give_dispatcher(&project.id);
                }
            }
            Err(err) => tracing::warn!(%err, "the projects cannot be read: their sessions run with the system's roles"),
        }
    }

    /// Project `id` has its dispatcher from the start, not from the first
    /// «Диспетчер проекта»: made now if it has none. It sleeps until spoken
    /// to — no agent runs for it — so a project costs nothing more.
    pub(super) fn give_dispatcher(&mut self, id: &str) {
        let has = self.sessions.values().any(|s| s.info.role == Role::Dispatcher && s.info.project.as_deref() == Some(id));
        if has {
            return;
        }
        match self.dispatcher(None, None, None, Some(id.to_string())) {
            Ok(dispatcher) => tracing::info!(project = id, dispatcher, "a project's dispatcher is made with the project"),
            Err(err) => tracing::warn!(project = id, %err, "a project's dispatcher cannot be made: the first «Диспетчер проекта» tries again"),
        }
    }

    /// Committed snapshots only. No request handler reads project storage.
    pub(super) fn projects(&self) -> Result<Vec<Project>, String> { Ok(self.catalog.clone()) }

    pub(super) fn project(&self, id: &str) -> Result<Project, String> {
        self.catalog.iter().find(|p| p.id == id).cloned().ok_or_else(|| no_project(id))
    }

    pub(super) fn save_project(&mut self, project: Project, reply: std::sync::mpsc::Sender<nova_agent::wire::Message>) -> Result<(), String> {
        self.queue_project(super::project_io::Operation::Save(Box::new(project)), reply)
    }

    pub(super) fn delete_project(&mut self, id: String, reply: std::sync::mpsc::Sender<nova_agent::wire::Message>) -> Result<(), String> {
        let expected = self.project(&id)?.revision;
        self.queue_project(super::project_io::Operation::Delete { id, expected }, reply)
    }

    /// Called only after the deletion is durable and the new catalog has been published.
    pub(super) fn project_deleted(&mut self, id: &str) {
        let dispatchers: Vec<u64> =
            self.sessions.values().filter(|s| s.info.role == Role::Dispatcher && s.info.project.as_deref() == Some(id)).map(|s| s.info.id).collect();
        for d in &dispatchers {
            match self.close(*d, None) {
                Ok(_) => tracing::info!(project = id, dispatcher = d, "a deleted project's dispatcher goes to the archive"),
                Err(err) => tracing::warn!(project = id, dispatcher = d, %err, "a deleted project's dispatcher stays"),
            }
        }
        if !dispatchers.is_empty() {
            // Its CLI session is the history's again.
            self.tell_history();
        }
    }

    /// The durable catalog is `catalog` now (our write, or someone else's,
    /// #1331): sessions take it, the dispatchers of projects gone go to the
    /// archive as a deletion here sends them, new projects get theirs, and
    /// the windows following the list hear the projects.
    pub(super) fn catalog_changed(&mut self, catalog: &Catalog) {
        let had: Vec<String> = self.catalog.iter().map(|p| p.id.clone()).collect();
        self.apply_projects(catalog);
        for gone in had.iter().filter(|id| catalog.get(id).is_none()) {
            tracing::info!(project = gone.as_str(), "a project is gone from projects.json");
            self.project_deleted(gone);
        }
        for p in catalog.projects.iter().filter(|p| !had.contains(&p.id)) {
            self.give_dispatcher(&p.id);
        }
    }

    /// Give every session its project as `catalog` has it; those whose
    /// project changed take it from their agents' next start ([`Hub::change`]:
    /// not while a command it left running would die with it).
    pub(super) fn apply_projects(&mut self, catalog: &Catalog) {
        for id in self.refresh(catalog) {
            if let Err(err) = self.change(id, |_| {}) {
                tracing::warn!(id, %err, "a project's session does not take its new roles");
            }
        }
    }

    /// Every session's copy of its project, made anew: the sessions whose
    /// copy changed.
    fn refresh(&mut self, catalog: &Catalog) -> Vec<u64> {
        self.phone_catalog_changing(catalog);
        let news = self.catalog != catalog.projects;
        self.catalog = catalog.projects.clone();
        if news {
            self.tell_projects();
        }
        let mut changed = Vec::new();
        for slot in self.sessions.values_mut() {
            let now = slot.info.project.as_deref().and_then(|id| catalog.get(id)).cloned();
            if now != slot.project {
                slot.project = now;
                changed.push(slot.info.id);
            }
        }
        changed
    }

    /// Session `id` joins project `project` at the user's word (a chat
    /// started in the project's group): its agent takes the project from
    /// its next start, as after a save.
    pub(super) fn join(&mut self, id: u64, project: &str) -> Result<(), String> {
        if !self.sessions.contains_key(&id) {
            return Err(format!("no session {id}"));
        }
        let project = self.project(project)?;
        self.join_project(id, Some(project));
        if let Err(err) = self.change(id, |_| {}) {
            tracing::warn!(id, %err, "a chat does not take its project yet");
        }
        Ok(())
    }

    /// Session `id` belongs to `project` (a project's dispatcher or task).
    pub(super) fn join_project(&mut self, id: u64, project: Option<Project>) {
        let Some(project) = project else { return };
        if self.sessions.get(&id).is_some_and(|s| s.info.project.as_deref() != Some(project.id.as_str())) {
            self.phone_scope_changing(id);
        }
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        slot.info.project = Some(project.id.clone());
        slot.project = Some(project);
        self.store.save(&slot.info, false);
    }

    /// The agent of a task of dispatcher `parent`: a project's dispatcher
    /// starts its tasks on the CLI of the project's tasks role, whatever it
    /// names (the user chose it); the model it names applies only on the
    /// CLI it was named for. A model server: the role's, else the one it
    /// names only when the user asked for it ([`super::asked_server`]),
    /// else none. Its project goes with it. Anything else is as asked.
    pub(super) fn task_agent(&self, parent: Option<u64>, provider: Provider, model: Option<String>, profile: Option<String>) -> (Provider, Option<String>, Option<String>, Option<Project>) {
        let Some((dispatcher, project)) = parent.and_then(|p| self.sessions.get(&p)).and_then(|s| Some((s.info.id, s.project.clone()?))) else {
            return (provider, model, profile, None);
        };
        let asked = profile.filter(|p| {
            let heard = self.user_asked_for(dispatcher, p);
            if !heard {
                tracing::info!(dispatcher, profile = %p, "a project's task runs on its tasks role, not on a model server the user did not ask for");
            }
            heard
        });
        match project.roles.tasks.clone() {
            Some(choice) if choice.provider != provider => (choice.provider, None, choice.profile().map(String::from), Some(project)),
            Some(choice) => (provider, model, choice.profile().map(String::from).or(asked), Some(project)),
            None => (provider, model, asked, Some(project)),
        }
    }
}

fn no_project(id: &str) -> String {
    format!("no project {id}")
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        projects::{AgentChoice, MemoryStore, Project},
        wire::{Message, Request, Role},
        Autonomy, Provider,
    };

    pub fn folder() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    fn save(w: &mut World, project: Project) -> Project {
        match w.ask(Request::SaveProject { project: Box::new(project) }) {
            Message::Project { project } => *project,
            other => panic!("{other:?}"),
        }
    }

    fn listed(w: &mut World) -> Vec<Project> {
        match w.ask(Request::Projects) {
            Message::Projects { projects } => projects,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_chat_joins_a_project_and_gets_its_instructions() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let p = save(&mut w, Project { name: "Веб".into(), folders: vec![folder()], instructions: "Тесты обязательны.".into(), ..Project::default() });
        let id = w.create();
        assert_eq!(w.ask(Request::JoinProject { id, project: p.id.clone() }), Message::Ok);
        assert_eq!(w.hub.list().into_iter().find(|i| i.id == id).unwrap().project.as_deref(), Some(p.id.as_str()));
        let before = w.fakes.lock().unwrap().configs.len();
        w.ask(Request::say(id, "привет"));
        // Its own agent's: its project's dispatcher hears of the new work and may start after it.
        let told = w.fakes.lock().unwrap().configs[before].instructions.clone().unwrap_or_default();
        assert!(told.contains("Тесты обязательны.") && told.contains("started this chat"), "{told}");
        assert!(matches!(w.ask(Request::JoinProject { id, project: "gone".into() }), Message::Error { .. }), "no such project");
        assert!(matches!(w.ask(Request::JoinProject { id: 999, project: p.id.clone() }), Message::Error { .. }), "no such session");
    }

    /// 2026-11-11: a project's dispatcher came only with the first
    /// «Диспетчер проекта», so its tasks had nobody to follow them.
    #[test]
    fn a_project_has_its_dispatcher_from_the_start_and_an_older_one_gets_it() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let dispatchers = |w: &World, id: &str| -> Vec<nova_agent::wire::SessionInfo> {
            w.hub.list().into_iter().filter(|i| i.role == Role::Dispatcher && i.project.as_deref() == Some(id)).collect()
        };
        let p = save(&mut w, Project { name: "Веб".into(), folders: vec![folder()], ..Project::default() });
        let made = dispatchers(&w, &p.id);
        assert_eq!(made.len(), 1, "made with the project");
        assert_eq!((made[0].state, made[0].cwd.as_str()), (nova_agent::wire::State::Asleep, folder().as_str()), "asleep in its folder: nothing runs");
        save(&mut w, Project { instructions: "Тесты обязательны.".into(), ..p.clone() });
        assert_eq!(dispatchers(&w, &p.id).len(), 1, "a change makes no second one");
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some(p.id.clone()) }) else { panic!() };
        assert_eq!(id, made[0].id, "«Диспетчер проекта» opens that one");
        // A project kept before this: the service's next start gives it one.
        let older = Project { id: "p-older".into(), name: "API".into(), folders: vec![folder()], ..Project::default() };
        w.hub.set_projects(Box::new(MemoryStore::with(nova_agent::projects::Catalog { projects: vec![p.clone(), older], ..Default::default() })));
        assert_eq!(dispatchers(&w, "p-older").len(), 1);
        assert_eq!(dispatchers(&w, &p.id).len(), 1);
    }

    #[test]
    fn made_changed_and_forgotten() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        assert!(listed(&mut w).is_empty());
        let made = save(&mut w, Project { name: "Веб".into(), folders: vec![folder()], ..Project::default() });
        assert!(made.id.starts_with('p'), "the service names it: {}", made.id);
        let changed = save(&mut w, Project { instructions: "Тесты обязательны.".into(), ..made.clone() });
        assert_eq!(listed(&mut w), std::slice::from_ref(&changed), "in place, not a second one");
        let other = save(&mut w, Project { name: "API".into(), folders: vec![folder()], ..Project::default() });
        assert_ne!(other.id, made.id);
        assert_eq!(w.ask(Request::DeleteProject { id: made.id.clone() }), Message::Ok);
        assert_eq!(listed(&mut w), [other]);
        assert!(matches!(w.ask(Request::DeleteProject { id: made.id.clone() }), Message::Error { .. }));
        assert!(matches!(w.ask(Request::SaveProject { project: Box::new(changed) }), Message::Error { .. }), "a forgotten id is not made again");
    }

    #[test]
    fn a_deleted_projects_dispatcher_goes_to_the_archive_and_its_tasks_stay() {
        let mut w = World::new(scratch());
        w.hub.set_projects(Box::new(MemoryStore::default()));
        let p = save(&mut w, Project { name: "Веб".into(), folders: vec![folder()], ..Project::default() });
        let other = save(&mut w, Project { name: "API".into(), folders: vec![folder()], ..Project::default() });
        let dispatcher = |w: &World, id: &str| w.hub.list().into_iter().find(|i| i.role == Role::Dispatcher && i.project.as_deref() == Some(id)).map(|i| i.id);
        let d = dispatcher(&w, &p.id).expect("made with the project");
        let create = Request::Create { provider: Provider::CLAUDE, cwd: folder(), model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: task } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::DeleteProject { id: p.id.clone() }), Message::Ok);
        let open: Vec<u64> = w.hub.list().into_iter().map(|i| i.id).collect();
        assert!(!open.contains(&d), "its dispatcher is archived: {open:?}");
        assert!(open.contains(&task), "its task stays: {open:?}");
        assert!(dispatcher(&w, &other.id).is_some(), "another project's dispatcher stays");
    }

    #[test]
    fn what_cannot_be_kept_is_refused_with_why() {
        let mut w = World::new(scratch());
        let refused = |w: &mut World, project| match w.ask(Request::SaveProject { project: Box::new(project) }) {
            Message::Error { message } => message,
            other => panic!("{other:?}"),
        };
        assert!(refused(&mut w, Project { name: "x".into(), folders: vec!["/no/such/folder".into()], ..Project::default() }).contains("not a folder"));
        assert!(refused(&mut w, Project { name: "".into(), folders: vec![folder()], ..Project::default() }).contains("name"));
        assert!(listed(&mut w).is_empty());
    }

    #[test]
    fn a_projects_task_runs_its_tasks_role() {
        let mut w = World::new(scratch());
        let mut p = Project { name: "Веб".into(), folders: vec![folder()], ..Project::default() };
        p.roles.tasks = Some(AgentChoice { model: Some("gpt-6".into()), ..AgentChoice::new(Provider::CODEX) });
        let p = save(&mut w, p);
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some(p.id.clone()) }) else { panic!() };
        // What the dispatcher's tool sends: its own CLI, a model for it.
        let create = Request::Create { provider: Provider::CLAUDE, cwd: folder(), model: Some("opus".into()), autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        let task = w.hub.list().into_iter().find(|i| i.id == t).unwrap();
        assert_eq!((task.provider, task.model.as_deref(), task.project.as_deref()), (Provider::CODEX, None, Some(p.id.as_str())), "the role's CLI; the model was named for another");
        w.ask(Request::say(t, "сделай"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!(config.model.as_deref(), Some("gpt-6"), "the role's model");
        // A chat outside projects is as asked.
        let id = w.create();
        assert_eq!(w.hub.list().into_iter().find(|i| i.id == id).unwrap().project, None);
    }

    fn dispatcher_of(w: &mut World, project: Option<&str>) -> u64 {
        match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: project.map(String::from) }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    /// A project of Codex dispatching, Claude tasks with Sonnet subagents.
    fn mixed(w: &mut World) -> Project {
        let mut p = Project { name: "Веб".into(), folders: vec![folder()], instructions: "Только TypeScript.".into(), ..Project::default() };
        p.roles.dispatcher = Some(AgentChoice { model: Some("gpt-6".into()), effort: Some("low".into()), ..AgentChoice::new(Provider::CODEX) });
        p.roles.tasks = Some(AgentChoice { model: Some("opus".into()), ..AgentChoice::new(Provider::CLAUDE) });
        p.roles.subtasks = Some(AgentChoice { model: Some("sonnet".into()), ..AgentChoice::new(Provider::CLAUDE) });
        save(w, p)
    }

    #[test]
    fn a_dispatcher_per_project_beside_the_systems() {
        let mut w = World::new(scratch());
        let p = mixed(&mut w);
        let system = dispatcher_of(&mut w, None);
        let d = dispatcher_of(&mut w, Some(&p.id));
        assert_ne!(system, d);
        assert_eq!(dispatcher_of(&mut w, Some(&p.id)), d, "the same one");
        assert_eq!(dispatcher_of(&mut w, None), system);
        let info = w.hub.list().into_iter().find(|i| i.id == d).unwrap();
        assert_eq!((info.provider, info.cwd.as_str(), info.title.as_str(), info.project.as_deref()), (Provider::CODEX, folder().trim_end_matches('/'), "Диспетчер · Веб", Some(p.id.as_str())));
        w.ask(Request::say(d, "привет"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.model.as_deref(), config.effort.as_deref(), config.read_only), (Some("gpt-6"), Some("low"), false), "its role's model and effort, full access by default");
        let told = config.instructions.unwrap_or_default();
        assert!(told.contains("«Веб»") && told.contains("dispatcher") && told.contains("Только TypeScript."), "{told}");
        assert!(told.contains("knowledge base"), "where its rules and architecture are: {told}");
        w.ask(Request::say(system, "привет"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.provider, config.model.as_deref()), (Provider::CLAUDE, Some("haiku")), "the system's is as before");
        let told = config.instructions.unwrap_or_default();
        assert!(told.starts_with("YOUR MANNER") && !told.contains("«Веб»"), "only its soul, no project's: {told}");
        assert!(matches!(w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: Some("nope".into()) }), Message::Error { .. }));
    }

    #[test]
    fn a_task_gives_its_subagents_the_subtasks_model_where_the_cli_takes_it() {
        let mut w = World::new(scratch());
        let p = mixed(&mut w);
        let d = dispatcher_of(&mut w, Some(&p.id));
        let create = Request::Create { provider: Provider::CODEX, cwd: folder(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create.clone()) else { panic!() };
        w.ask(Request::say(t, "сделай"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!((config.provider, config.model.as_deref(), config.subagent_model.as_deref()), (Provider::CLAUDE, Some("opus"), Some("sonnet")));
        assert!(config.instructions.unwrap_or_default().contains("one of its tasks"));
        // Subtasks on another CLI than the task's: its subagents are its own.
        let mut q = p.clone();
        q.roles.subtasks = Some(AgentChoice { model: Some("gpt-6-luna".into()), ..AgentChoice::new(Provider::CODEX) });
        q.knowledge = vec!["docs/rules.md".into()];
        save(&mut w, q);
        let Message::Created { id: t2 } = w.ask(create) else { panic!() };
        w.ask(Request::say(t2, "ещё"));
        let config = w.fakes.lock().unwrap().configs.last().unwrap().clone();
        assert_eq!(config.subagent_model, None);
        let told = config.instructions.unwrap_or_default();
        let rules = format!("{}/docs/rules.md", folder().trim_end_matches('/'));
        assert!(told.contains(&format!("knowledge base: {rules}.")) && told.contains("Before you change anything"), "a task reads the knowledge base: {told}");
    }

    #[test]
    fn the_dispatchers_door_tells_two_dispatchers_apart_by_their_processes() {
        let mut w = World::new(scratch());
        let p = mixed(&mut w);
        let system = dispatcher_of(&mut w, None);
        let d = dispatcher_of(&mut w, Some(&p.id));
        for (id, pid) in [(system, 100), (d, 200)] {
            w.fakes.lock().unwrap().pid = Some(pid);
            w.ask(Request::say(id, "привет"));
        }
        let create = |parent| Request::Create { provider: Provider::CODEX, cwd: folder(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(parent) };
        let Message::Created { id: t } = w.ask(create(d)) else { panic!() };
        let client = w.client.clone();
        let door = |chain: Vec<u32>| client.clone().behind(crate::doors::Door::Dispatcher).with_chain(chain);
        // The project's tools (a child of its CLI, pid 200) see its own and start under it only.
        let theirs = door(vec![777, 200, 1]);
        let Message::Sessions { sessions, .. } = w.ask_as(&theirs, Request::List) else { panic!() };
        let ids: std::collections::BTreeSet<u64> = sessions.iter().map(|s| s.id).collect();
        assert!(ids.contains(&d) && ids.contains(&t) && !ids.contains(&system), "its own and its task, no other dispatcher: {ids:?}");
        assert!(matches!(w.ask_as(&theirs, create(system)), Message::Error { .. }), "not under the system's");
        assert!(matches!(w.ask_as(&theirs, Request::Projects), Message::Error { .. }), "projects are the user's");
        // The system's tools read the project's task as another dispatcher's work, never act on it.
        let Message::Sessions { sessions, .. } = w.ask_as(&door(vec![555, 100]), Request::List) else { panic!() };
        let ids: Vec<u64> = sessions.iter().map(|s| s.id).collect();
        assert!(ids.contains(&system) && !ids.contains(&d), "{ids:?}");
        assert!(matches!(w.ask_as(&door(vec![555, 100]), Request::Brief { id: t }), Message::Brief { .. }), "the voice answers what it does");
        assert!(matches!(w.ask_as(&door(vec![555, 100]), Request::say(t, "x")), Message::Error { .. }), "telling it is its dispatcher's");
        // Nobody's process with two dispatchers about: refused.
        assert!(matches!(w.ask_as(&door(vec![9]), Request::Brief { id: t }), Message::Error { .. }));
    }

    #[test]
    fn a_saved_project_reaches_an_idle_agent_and_a_service_restart() {
        let dir = scratch();
        let store = std::sync::Arc::new(MemoryStore::default());
        let shared = || Box::new(Shared(store.clone())) as Box<dyn nova_agent::projects::ProjectStore>;
        let mut w = World::new(dir.clone());
        w.hub.set_projects(shared());
        let p = mixed(&mut w);
        let d = dispatcher_of(&mut w, Some(&p.id));
        w.ask(Request::say(d, "привет"));
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        let mut q = p.clone();
        q.roles.dispatcher.as_mut().unwrap().model = Some("gpt-6-luna".into());
        // Each later edit starts from the newly acknowledged project revision.
        let p = save(&mut w, q);
        assert_eq!(w.hub.list().into_iter().find(|i| i.id == d).unwrap().state, nova_agent::wire::State::Asleep, "stopped: the next message starts it anew");
        w.ask(Request::say(d, "ещё"));
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().model.as_deref(), Some("gpt-6-luna"));
        // A command left running under the idle agent: not killed by an edit.
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        w.fakes.lock().unwrap().commands = 1;
        save(&mut w, Project { instructions: "Иначе.".into(), ..p.clone() });
        assert_eq!(w.hub.list().into_iter().find(|i| i.id == d).unwrap().state, nova_agent::wire::State::Idle, "its build goes on");
        w.fakes.lock().unwrap().commands = 0;
        w.hub.shutdown();
        drop(w);
        let mut w = World::new(dir);
        w.hub.set_projects(shared());
        assert_eq!(dispatcher_of(&mut w, Some(&p.id)), d, "still the project's");
        w.ask(Request::say(d, "снова"));
        assert!(w.fakes.lock().unwrap().configs.last().unwrap().instructions.as_deref().unwrap_or_default().contains("«Веб»"));
    }

    /// One store seen by two hubs in turn, as the file is.
    struct Shared(std::sync::Arc<MemoryStore>);

    impl nova_agent::projects::ProjectStore for Shared {
        fn load(&self) -> Result<nova_agent::projects::Catalog, nova_agent::projects::StoreError> {
            self.0.load()
        }
        fn save(&self, catalog: &nova_agent::projects::Catalog) -> Result<(), nova_agent::projects::StoreError> {
            self.0.save(catalog)
        }
    }
}
