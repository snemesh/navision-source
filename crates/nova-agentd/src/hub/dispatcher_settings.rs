// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Dispatcher settings requests: authorize in memory, perform persistence on a worker.
use super::Hub;
use crate::{doors::Door, server::Client};
use nova_agent::{dispatcher_settings::{Command, Scope}, wire::Message};
use std::sync::mpsc::Sender;

impl Hub {
    pub(super) fn dispatcher_settings_request(&mut self, client: &Client, command: Command, reply: Sender<Message>) -> Result<(), String> {
        let scope = command.scope();
        match client.door {
            Door::Full => (),
            Door::Task => return Err("Настройки диспетчера недоступны задаче.".into()),
            Door::Dispatcher => {
                let me = self.asking_dispatcher(client).ok_or("Не найден диспетчер, отправивший запрос.")?;
                let own = self.project_of_dispatcher(me);
                let allowed = match scope {
                    Scope::Project { id } => own == Some(id.as_str()),
                    Scope::System => own.is_none(),
                    Scope::Defaults => false,
                };
                if !allowed { return Err("Диспетчер может изменять настройки только своей области.".into()); }
            }
        }
        if let Scope::Project { id } = scope {
            if !self.catalog.iter().any(|project| &project.id == id) { return Err("Проект не найден.".into()); }
        }
        if matches!(command, Command::ProjectGet { .. } | Command::ProjectSave { .. } | Command::ProjectHistory { .. }) {
            let author = if matches!(client.door, Door::Dispatcher) {
                format!("dispatcher:{}", self.asking_dispatcher(client).ok_or("Не найден диспетчер.")?)
            } else { "user".into() };
            return self.queue_project(super::project_io::Operation::Settings { command, author }, reply);
        }
        let running: Vec<_> = self.sessions.values().filter(|slot| {
            slot.agent.is_some() && slot.info.role == nova_agent::wire::Role::Dispatcher && match scope {
                Scope::System => slot.info.project.is_none(),
                Scope::Project { id } => slot.info.project.as_ref() == Some(id),
                Scope::Defaults => slot.info.project.is_some(),
            }
        }).map(|slot| nova_agent::dispatcher_settings::Running {
            session: slot.info.id, revision: self.dispatcher_applied.get(&slot.info.id).filter(|(generation, _)| *generation == slot.generation)
                .map(|(_, revision)| revision.clone()),
        }).collect();
        // The Dispatchers this save may reach, by their scope: whose soul it changes are told at once ([`super::soul`]).
        let reached: Vec<(u64, Scope)> = match &command {
            Command::Save { .. } => running.iter().filter_map(|r| self.sessions.get(&r.session)).map(|slot| (slot.info.id,
                slot.info.project.as_ref().map_or(Scope::System, |id| Scope::Project { id: id.clone() }))).collect(),
            _ => Vec::new(),
        };
        let inbox = self.inbox.clone();
        let store = self.dispatcher_settings_store();
        // The built-in text is the person's to edit: a Dispatcher's save keeps their edits as they are.
        let by_dispatcher = matches!(client.door, Door::Dispatcher);
        nova_panic::spawn("nova-dispatcher-settings", move || {
            let before = super::soul::before(&store, &reached);
            let result = nova_panic::catch(|| {
                let command = if by_dispatcher { keep_built_in(&store, command)? } else { command };
                let built_in = match &command { Command::BuiltIn { scope, variant } => Some((scope.clone(), *variant)), _ => None };
                let mut snapshot = store.execute(command, super::now_ms())?;
                if let Some((scope, variant)) = built_in {
                    let manner = nova_agent::soul::words(&snapshot.effective.soul_in_force(), 0).is_some();
                    let text = crate::dispatcher::built_in(!matches!(scope, Scope::System), variant, manner);
                    snapshot.built_in = Some(nova_agent::dispatcher_settings::BuiltIn { variant, text });
                }
                Ok(snapshot)
            });
            if matches!(result, Some(Ok(_))) {
                let changed = super::soul::changed(&store, &reached, &before);
                if !changed.is_empty() { let _ = inbox.send(crate::actor::Msg::Soul(changed)); }
            }
            let result = result
                .unwrap_or_else(|| Err("Сохранение настроек прервано внутренней ошибкой. Повторите запрос.".into()));
            let message = match result {
                Ok(mut snapshot) => {
                    match snapshot.attach_running(running) {
                        Ok(()) => Message::DispatcherSettings { snapshot: Box::new(snapshot) },
                        Err(message) => Message::Error { message },
                    }
                }
                Err(message) => Message::Error { message },
            };
            let _ = reply.send(message);
        }).map_err(|e| format!("Не удалось запустить сохранение настроек: {e}"))?;
        Ok(())
    }

    /// Call only after the configured dispatcher launch succeeds. A stale generation cannot acknowledge a newer start.
    pub fn dispatcher_settings_applied(&mut self, id: u64, generation: u32, revision: nova_agent::dispatcher_settings::Revision) {
        self.dispatcher_applied.retain(|session, (generation, _)| {
            self.sessions.get(session).is_some_and(|slot| slot.agent.is_some() && slot.generation == *generation)
        });
        if self.sessions.get(&id).is_some_and(|slot| slot.generation == generation && slot.agent.as_ref().is_some_and(|a| !a.preparing())
            && slot.info.role == nova_agent::wire::Role::Dispatcher) {
            self.dispatcher_applied.insert(id, (generation, revision));
        }
    }

    /// Shared persistence handle for the startup worker; execute Get there, never on hub.
    pub(super) fn dispatcher_settings_store(&self) -> super::agents::SettingsStore {
        self.dispatcher_settings.clone()
    }

    /// Inject an isolated adapter before handling requests.
    #[cfg(test)]
    pub fn set_dispatcher_settings_store(&mut self, store: std::sync::Arc<dyn nova_agent::dispatcher_settings::store::Store>) {
        self.dispatcher_settings = super::agents::settings_store(store);
    }
}

/// A Dispatcher's save with the person's edits of the built-in text as they are saved: one that leaves them out keeps
/// them, one that changes them is refused.
fn keep_built_in(store: &super::agents::SettingsStore, command: Command) -> Result<Command, String> {
    let Command::Save { scope, expected_revision, mut settings, reason } = command else { return Ok(command) };
    let saved = store.execute(Command::Get { scope: scope.clone() }, super::now_ms())?.record.settings.built_in;
    if settings.built_in.is_empty() {
        settings.built_in = saved;
    } else if settings.built_in.edits != saved.edits {
        return Err("Встроенные правила Диспетчера правит только человек, в Настройках → Диспетчер → «Встроенные».".into());
    }
    Ok(Command::Save { scope, expected_revision, settings, reason })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{dispatcher_settings::{Settings, store::FileStore}, wire::Request};

    #[test]
    fn dispatcher_settings_save_reason_conflict_and_reload_use_an_isolated_store() {
        let mut w = World::new(scratch());
        let path = w.dir.join("dispatcher-settings.json");
        w.hub.set_dispatcher_settings_store(std::sync::Arc::new(FileStore::at(path)));
        let save = |revision, reason: &str| Request::DispatcherSettings { command: Box::new(Command::Save {
            scope: Scope::System, expected_revision: revision, settings: Settings {
                instructions: "Приёмка по цели".into(), ..Settings::default()
            }, reason: reason.into(),
        }) };
        assert!(matches!(w.ask(save(0, " ")), Message::Error { .. }));
        let Message::DispatcherSettings { snapshot } = w.ask(save(0, "урок проверки")) else { panic!() };
        assert_eq!(snapshot.record.revision, 1);
        assert!(snapshot.running.is_empty());
        assert!(matches!(w.ask(save(0, "конфликт")), Message::Error { .. }));
        let Message::DispatcherSettings { snapshot: read } = w.ask(Request::DispatcherSettings {
            command: Box::new(Command::Get { scope: Scope::System }),
        }) else { panic!() };
        assert_eq!(read, snapshot);
    }

    struct OffHub(std::thread::ThreadId);
    impl nova_agent::dispatcher_settings::store::Store for OffHub {
        fn execute(&self, command: Command, _: i64) -> Result<nova_agent::dispatcher_settings::Snapshot, String> {
            assert_ne!(std::thread::current().id(), self.0, "storage must not run on hub");
            Ok(nova_agent::dispatcher_settings::Catalog::default().snapshot(command.scope()))
        }
    }

    #[test]
    fn dispatcher_settings_storage_runs_off_hub_and_task_cannot_access_it() {
        let mut w = World::new(scratch());
        w.hub.set_dispatcher_settings_store(std::sync::Arc::new(OffHub(std::thread::current().id())));
        let get = || Request::DispatcherSettings { command: Box::new(Command::Get { scope: Scope::System }) };
        assert!(matches!(w.ask(get()), Message::DispatcherSettings { .. }));
        let task = w.client.clone().behind(Door::Task);
        assert!(matches!(w.ask_as(&task, get()), Message::Error { .. }));
    }


    #[test]
    fn dispatcher_settings_ack_belongs_only_to_the_successful_launch_generation() {
        let mut w = World::new(scratch());
        w.hub.set_dispatcher_settings_store(std::sync::Arc::new(OffHub(std::thread::current().id())));
        let Message::Created { id } = w.ask(Request::Dispatcher {
            provider: None, model: None, autonomy: None, project: None,
        }) else { panic!() };
        w.ask(Request::say(id, "work"));
        let generation = w.hub.sessions[&id].generation;
        let initial = w.hub.dispatcher_applied[&id].clone();
        let revision = nova_agent::dispatcher_settings::Revision { own: 3, defaults: 0 };
        w.hub.dispatcher_settings_applied(id, generation.wrapping_add(1), revision.clone());
        assert_eq!(w.hub.dispatcher_applied[&id], initial, "stale ack preserves the successful startup ack");
        w.hub.dispatcher_settings_applied(id, generation, revision.clone());
        let Message::DispatcherSettings { snapshot } = w.ask(Request::DispatcherSettings {
            command: Box::new(Command::Get { scope: Scope::System }),
        }) else { panic!() };
        assert_eq!(snapshot.running[0].revision, Some(revision));
        w.hub.sessions.get_mut(&id).unwrap().generation = generation.wrapping_add(1);
        let Message::DispatcherSettings { snapshot } = w.ask(Request::DispatcherSettings {
            command: Box::new(Command::Get { scope: Scope::System }),
        }) else { panic!() };
        assert_eq!(snapshot.running[0].revision, None);
    }

}

#[cfg(test)]
mod built_in_tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::dispatcher_settings::{built_in, store::FileStore, Settings};
    use nova_agent::wire::Request;

    fn edited(text: &str) -> built_in::Wording {
        let base = "Ask once. Say the important thing first.";
        let shown = built_in::lines(base).replace("Ask once.", text);
        built_in::Wording { base: base.into(), seen: Default::default(), edits: built_in::Wording::between(base, &shown, Default::default(), &[]) }
    }

    #[test]
    fn the_settings_are_given_the_built_in_text_and_a_dispatchers_save_keeps_the_persons_edits() {
        let mut w = World::new(scratch());
        let path = w.dir.join("dispatcher-settings.json");
        w.hub.set_dispatcher_settings_store(std::sync::Arc::new(FileStore::at(&path)));
        let Message::DispatcherSettings { snapshot } = w.ask(Request::DispatcherSettings {
            command: Box::new(Command::BuiltIn { scope: Scope::System, variant: Default::default() }),
        }) else { panic!() };
        let given = snapshot.built_in.expect("the built-in text");
        assert!(given.text.contains(&crate::machine()) && given.text.contains("You are the voice of NovaOS"), "{}", given.text);
        let Message::DispatcherSettings { snapshot } = w.ask(Request::DispatcherSettings { command: Box::new(Command::Get { scope: Scope::System }) })
            else { panic!() };
        assert!(snapshot.built_in.is_none(), "a plain Get carries no text");
        let store = super::super::agents::settings_store(std::sync::Arc::new(FileStore::at(&path)));
        let mine = Settings { built_in: Box::new(edited("Ask twice.")), ..Settings::default() };
        store.execute(Command::Save { scope: Scope::System, expected_revision: 0, settings: mine.clone(), reason: "моё".into() }, 1).unwrap();
        // A Dispatcher's save of its own rules leaves the person's edits as they are.
        let rules = Command::Save { scope: Scope::System, expected_revision: 1,
            settings: Settings { instructions: "Проверяй CI".into(), ..Settings::default() }, reason: "правило".into() };
        let Command::Save { settings, .. } = keep_built_in(&store, rules).unwrap() else { panic!() };
        assert_eq!((settings.instructions.as_str(), &settings.built_in.edits), ("Проверяй CI", &mine.built_in.edits));
        let changed = Command::Save { scope: Scope::System, expected_revision: 1,
            settings: Settings { built_in: Box::new(edited("Never ask.")), ..Settings::default() }, reason: "сам".into() };
        assert!(keep_built_in(&store, changed).unwrap_err().contains("только человек"));
        let get = Command::Get { scope: Scope::System };
        assert!(matches!(keep_built_in(&store, get.clone()), Ok(c) if c == get), "reads pass as they are");
    }
}
