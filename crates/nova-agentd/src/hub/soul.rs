// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Настройка души» of running Dispatchers: the quick voice's block, and the one note the main voice
//! gets ahead of its next message when the person changes the soul (no restart, nothing else changes).
use super::Hub;
use nova_agent::dispatcher_settings::{Command, Scope};

/// What a session's voices have of its soul now.
#[derive(Default)]
pub(super) struct Voices {
    /// The quick voice's block ([`nova_agent::soul::quick_words`]); `None`: none, the plain manner.
    pub(super) quick: Option<String>,
    /// A changed soul the running agent has not been told yet.
    note: Option<String>,
}

impl Hub {
    /// A save changed the soul these running Dispatchers have: each one's voices take it now.
    pub fn on_soul(&mut self, changed: Vec<(u64, Option<String>, String)>) {
        for (id, quick, note) in changed {
            if let Some(slot) = self.sessions.get_mut(&id) {
                tracing::info!(id, "soul: changed while it runs; told with its next message");
                slot.soul.quick = quick;
                slot.soul.note = Some(note);
            }
        }
    }

    /// Session `id` started with `quick` as its soul: what it was told at launch is the latest.
    pub(super) fn soul_started(&mut self, id: u64, quick: Option<String>) {
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.soul = Voices { quick, note: None };
        }
    }

    /// The note of a changed soul, once: it goes ahead of the next message.
    pub(super) fn soul_note(&mut self, id: u64) -> Option<String> {
        self.sessions.get_mut(&id).and_then(|slot| slot.soul.note.take())
    }

    /// The quick voice's block of session `id`'s soul, or nothing.
    pub(super) fn soul_quick(&self, id: u64) -> String {
        self.sessions.get(&id).and_then(|slot| slot.soul.quick.clone()).unwrap_or_default()
    }
}

/// Of `running` Dispatchers (session and scope), those whose soul in force differs between the
/// snapshots read `before` and `after` a save, with their new quick block and note.
pub(super) fn changed(
    store: &super::agents::SettingsStore, running: &[(u64, Scope)], before: &[Option<nova_agent::soul::Soul>],
) -> Vec<(u64, Option<String>, String)> {
    running.iter().zip(before).filter_map(|((id, scope), old)| {
        let now = store.execute(Command::Get { scope: scope.clone() }, super::now_ms()).ok()?.effective.soul_in_force();
        (old.as_ref() != Some(&now)).then(|| (*id, nova_agent::soul::quick_words(&now), nova_agent::soul::changed_note(&now)))
    }).collect()
}

/// The soul in force of each scope now, before a save.
pub(super) fn before(store: &super::agents::SettingsStore, running: &[(u64, Scope)]) -> Vec<Option<nova_agent::soul::Soul>> {
    running.iter().map(|(_, scope)| {
        store.execute(Command::Get { scope: scope.clone() }, super::now_ms()).ok().map(|s| s.effective.soul_in_force())
    }).collect()
}

#[cfg(test)]
mod tests {
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{dispatcher_settings::{store::FileStore, Command, Scope, Settings}, soul::{Profile, Soul}, wire::{Message, Request}};

    #[test]
    fn a_changed_soul_reaches_the_running_dispatcher_once_and_its_quick_voice_at_once() {
        let mut w = World::new(scratch());
        let path = w.dir.join("dispatcher-settings.json");
        w.hub.set_dispatcher_settings_store(std::sync::Arc::new(FileStore::at(path)));
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        w.ask(Request::say(id, "привет"));
        assert!(w.hub.soul_quick(id).contains("игривая"), "it started with the playful soul");
        let mut academic = Soul::default();
        academic.choose(Profile::Academic);
        let save = Request::DispatcherSettings { command: Box::new(Command::Save { scope: Scope::System, expected_revision: 0,
            settings: Settings { soul: Some(academic), ..Settings::default() }, reason: "Настройка души: академик".into() }) };
        assert!(matches!(w.ask(save), Message::DispatcherSettings { .. }));
        assert!(w.hub.soul_quick(id).contains("внимательный учёный"), "the quick voice has the new character now");
        w.ask(Request::say(id, "как дела?"));
        w.ask(Request::say(id, "и ещё"));
        let said = w.fakes.lock().unwrap().said.clone();
        let told: Vec<_> = said.iter().filter(|s| s.contains("changed your manner")).collect();
        assert_eq!(told.len(), 1, "told once, ahead of the next message: {said:?}");
        assert!(told[0].contains("внимательный учёный") && told[0].ends_with("как дела?"));
    }
}
