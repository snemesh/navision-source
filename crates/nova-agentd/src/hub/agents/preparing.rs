// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Filesystem discovery for one start, returned by event and guarded by its snapshot.

use super::{Agent, Ready, Slot};
use crate::{actor::Msg, hub::{self, Hub}};
use nova_agent::{wire::{Item, SessionInfo}, Config, Control, Decision, Endpoint, Event, Picture, projects::Project};
use std::{io, path::PathBuf, cell::RefCell, sync::{Arc, mpsc::Sender}, time::Instant};
use nova_agent::dispatcher_settings::{Command, Revision, Scope};

mod settings;
pub(in crate::hub) use settings::settings_store;
pub(in crate::hub) type SettingsStore = Arc<settings::Tracked>;

/// A start's immutable inputs. Mutable chat state (title, Working, etc.)
/// is deliberately not part of its identity.
#[derive(Clone)]
pub(super) struct Snapshot {
    info: SessionInfo,
    project: Option<Project>,
    endpoint: Option<Endpoint>,
    delegates: bool,
}

impl Snapshot {
    pub(super) fn of(slot: &Slot) -> Self {
        Self { info: slot.info.clone(), project: slot.project.clone(), endpoint: slot.endpoint.clone(), delegates: slot.delegates }
    }

    fn matches(&self, slot: &Slot) -> bool {
        let a = &self.info;
        let b = &slot.info;
        a.provider == b.provider && a.cwd == b.cwd && a.model == b.model && a.autonomy == b.autonomy
            && a.effort == b.effort && a.profile == b.profile && a.account == b.account && a.role == b.role
            && a.parent == b.parent && a.agent_session == b.agent_session && a.autopilot == b.autopilot
            && a.past_only == b.past_only && self.endpoint == slot.endpoint
            && self.project == slot.project && self.delegates == slot.delegates
    }

    pub(super) fn config(&self, models: &hub::Models, knowledge: &[String]) -> Config {
        let mut config = Config {
            model: self.info.model.clone(), autonomy: self.info.autonomy, resume: self.info.agent_session.clone(),
            endpoint: self.endpoint.clone(), account: self.info.account.filter(|_| self.info.profile.is_none()),
            ..Config::new(self.info.provider, &self.info.cwd)
        };
        if knowledge.is_empty() && self.project.is_none() {
            hub::dispatch::configure(&self.info, models, self.project.as_ref(), &mut config);
        } else {
            hub::dispatch::configure_with_knowledge(&self.info, models, self.project.as_ref(), &mut config, knowledge);
        }
        // A project's session with the board's tools is told how to use them ([`crate::board_words`]).
        crate::board_words::give(&mut config, self.info.role, self.project.is_some(), self.delegates);
        if self.delegates || self.info.role == nova_agent::wire::Role::Companion {
            config.env.push((nova_agent::wire::TASK_VAR.into(), self.info.id.to_string()));
        }
        // «Задачи на других устройствах» ([`hub::remote_keep`]), read as the CLI starts.
        hub::published::configure(&self.info, !models().remote_off, &mut config);
        config
    }
}

/// Result of the executor; no CLI has been started until the hub accepts it.
pub struct Prepared {
    snapshot: Snapshot,
    result: Result<(Config, hub::context::Plan, Option<Revision>, Option<String>), String>,
    fresh: Option<settings::Fresh>,
    missing_folder: bool,
}

/// Input accepted before startup, kept in request order.
pub enum StartingInput {
    Message(String, Vec<Picture>),
    Rewind { checkpoint: String, dry: bool },
}

impl StartingInput {
    fn failure(&self, error: &str) -> Option<Event> {
        match self {
            Self::Rewind { checkpoint, dry } => Some(Event::Rewound(nova_agent::Rewound {
                checkpoint: checkpoint.clone(), dry: *dry, files: Vec::new(), error: Some(error.into()), note: None,
            })),
            Self::Message(..) => None,
        }
    }
}

/// Accepted input lives on the hub, never behind a worker's lock or I/O.
#[derive(Default)]
struct Messages {
    items: Vec<StartingInput>,
    bytes: usize,
}

impl Messages {
    fn push(&mut self, text: &str, pictures: &[Picture]) -> io::Result<()> {
        let bytes = pictures.iter().fold(text.len().saturating_add(std::mem::size_of::<StartingInput>()), |n, p| {
            n.saturating_add(p.bytes.len()).saturating_add(p.path.as_os_str().len()).saturating_add(std::mem::size_of::<Picture>())
        });
        self.reserve(bytes)?;
        self.items.push(StartingInput::Message(text.into(), pictures.to_vec()));
        Ok(())
    }

    fn rewind(&mut self, checkpoint: &str, dry: bool) -> io::Result<()> {
        self.reserve(checkpoint.len().saturating_add(std::mem::size_of::<StartingInput>()))?;
        self.items.push(StartingInput::Rewind { checkpoint: checkpoint.into(), dry });
        Ok(())
    }

    fn reserve(&mut self, bytes: usize) -> io::Result<()> {
        // Reuse the existing service byte backlog budget, also for controls.
        // As for CLI Input, one oversized request fits an empty queue; further
        // over-budget input is refused before cloning or journaling it.
        if !self.items.is_empty() && self.bytes.saturating_add(bytes) > crate::server::QUEUE_BYTES as usize {
            return Err(io::Error::new(io::ErrorKind::WouldBlock,
                "Очередь запуска агента заполнена. Дождитесь запуска или нажмите «Стоп» и повторите сообщение."));
        }
        self.bytes = self.bytes.saturating_add(bytes);
        Ok(())
    }
}

#[cfg_attr(not(test), derive(Default))]
struct Pending {
    messages: RefCell<Messages>,
    #[cfg(test)]
    order: u64,
}

#[cfg(test)]
impl Default for Pending {
    fn default() -> Self {
        #[cfg(test)]
        static ORDER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        Self {
            messages: RefCell::default(),
            #[cfg(test)]
            order: ORDER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }
}

impl Agent for Pending {
    fn preparing(&self) -> bool { true }
    #[cfg(test)]
    fn preparation_order(&self) -> u64 { self.order }
    fn prepared_input(&self) -> Vec<StartingInput> {
        std::mem::take(&mut *self.messages.borrow_mut()).items
    }
    fn say(&self, text: &str, pictures: &[Picture]) -> io::Result<()> {
        self.messages.borrow_mut().push(text, pictures)
    }
    fn control(&self, control: &Control) -> io::Result<bool> {
        match control {
            Control::Rewind { checkpoint, dry } => {
                self.messages.borrow_mut().rewind(checkpoint, *dry)?;
                Ok(true)
            }
            _ => Err(io::Error::new(io::ErrorKind::WouldBlock, "Агент ещё запускается. Повторите команду после запуска.")),
        }
    }
    fn interrupt(&self) -> io::Result<()> {
        // Defensive fallback; Hub::interrupt normally calls drop_preparing first.
        Err(io::Error::new(io::ErrorKind::WouldBlock, "agent start is still being prepared"))
    }
    fn answer(&self, _: &str, _: Decision) -> io::Result<()> { Err(io::Error::other("Агент ещё запускается.")) }
    fn reply(&self, _: &str, _: &[String]) -> io::Result<()> { Err(io::Error::other("Агент ещё запускается.")) }
}

impl Slot {
    /// Cancel accepted rewinds on every stop path, including archive/config
    /// changes; the caller owns the central transition to rest.
    pub(super) fn cancel_preparing_controls(&mut self) {
        // A profile lookup, handoff or preparing CLI may fail before the news is heard (#1716).
        if self.updates.unheard() {
            self.round.handling_updates = false;
        }
        let Some(agent) = self.agent.as_ref().filter(|a| a.preparing()) else { return };
        let inputs = agent.prepared_input();
        for input in inputs {
            if let Some(event) = input.failure(crate::words::chat::stopped_before_start()) {
                self.record(Item::Agent { event });
            }
        }
    }

    /// Cancel the pending turn without pretending a CLI was killed.
    pub(in crate::hub) fn drop_preparing(&mut self) -> bool {
        if !self.agent.as_ref().is_some_and(|a| a.preparing()) {
            return false;
        }
        if self.updates.unheard() {
            self.round.handling_updates = false;
        }
        self.stop();
        self.record(Item::Agent { event: Event::TurnFinished {
            ok: false, error: Some(crate::words::chat::stopped_before_start().into()),
        } });
        true
    }

    pub(super) fn prepare(&mut self, models: &hub::Models, inbox: &Sender<Msg>, settings: SettingsStore, ready: &Ready) -> Result<(), String> {
        #[cfg(test)]
        if let Some(discover) = DISCOVERY.with(|d| d.borrow_mut().take()) {
            return self.prepare_using(models, inbox, settings, ready, discover);
        }
        self.prepare_using(models, inbox, settings, ready, |project| Ok(project.knowledge_base()))
    }

    fn prepare_using(
        &mut self, models: &hub::Models, inbox: &Sender<Msg>, settings: SettingsStore, ready: &Ready,
        discover: impl FnOnce(&Project) -> Result<Vec<String>, String> + Send + 'static,
    ) -> Result<(), String> {
        let snapshot = Snapshot::of(self);
        let (id, generation) = (self.info.id, self.generation + 1);
        let (models, inbox, ready) = (models.clone(), inbox.clone(), ready.clone());
        let path: PathBuf = hub::context::file(&self.journal.path());
        let renewed: PathBuf = hub::renew::file(&self.journal.path());
        let (served, set) = (self.compact.window.served, self.compact.window.set);
        nova_panic::spawn(&format!("nova-agentd-prepare-{id}"), move || {
            let mut fresh = None;
            let mut missing_folder = false;
            let result = nova_panic::catch(|| {
                let source = models.clone();
                let chosen = models();
                let frozen = chosen.clone();
                let models: hub::Models = std::sync::Arc::new(move || frozen.clone());
                let scope = match &snapshot.project {
                    Some(project) => Some(Scope::Project { id: project.id.clone() }),
                    // A Dispatcher's secretary speaks with its Dispatcher's soul (#1821): the scope of the project it names.
                    None if snapshot.info.voice_of.is_some() => Some(snapshot.info.project.clone().map_or(Scope::System, |id| Scope::Project { id })),
                    None if snapshot.info.role == nova_agent::wire::Role::Dispatcher => Some(Scope::System),
                    None => None,
                };
                let settings_before = scope.as_ref().map(|scope| settings.execute(Command::Get { scope: scope.clone() }, hub::now_ms()))
                    .transpose()?;
                fresh = settings_before.as_ref().map(|s| settings.freshness(s));
                let settings_before = settings_before.map(|s| s.startup());
                let knowledge = snapshot.project.as_ref().map(discover).transpose()?.unwrap_or_default();
                let local = nova_agent::remote::of(&snapshot.info.cwd).is_none();
                // Preserve Starter's authority: a fake/custom/remote adapter may
                // accept this cwd. Only enrich its error, as the old wake did.
                missing_folder = local && !std::path::Path::new(&snapshot.info.cwd).is_dir();
                let mut config = snapshot.config(&models, &knowledge);
                if local {
                    hub::worktree::tell(&snapshot.info.cwd, &mut config);
                }
                let dispatcher = snapshot.info.role == nova_agent::wire::Role::Dispatcher;
                let revision = settings_before.as_ref().map(|s| s.configure(&mut config, dispatcher));
                let quick = settings_before.as_ref().filter(|_| dispatcher).and_then(|s| s.quick_manner());
                config.instructions = config.instructions.filter(|text| !text.is_empty());
                nova_agent::skills::prepare_cli(&mut config).map_err(|e| e.to_string())?;
                // A thread that goes on in a CLI that keeps its first instructions hears what changed in them, the soul too
                // ([`hub::renew`]).
                hub::renew::hold(&mut config, &renewed);
                let learned = nova_agent::window::known::Learned::read(&path);
                let plan = hub::context::Plan::of(&snapshot.info, config.model(), &models(), &learned, served, set);
                config.context = plan.told();
                if let Some(scope) = scope {
                    let current = settings.execute(Command::Get { scope }, hub::now_ms())?;
                    if settings_before.as_ref().is_none_or(|before| before.saved != current.saved || before.effective != current.effective) {
                        return Err("Настройки изменились во время подготовки агента. Повторите сообщение.".into());
                    }
                }
                if source() != chosen {
                    return Err("Настройки модели изменились во время подготовки агента. Повторите сообщение.".into());
                }
                // Last: its tools, cage and account, and its CLI's files on that environment.
                ready(&mut config, snapshot.info.role)
                    .map_err(|e| format!("Не удалось запустить {}: {e}", snapshot.info.provider.label()))?;
                Ok((config, plan, revision, quick))
            }).unwrap_or_else(|| Err("Не удалось подготовить запуск агента. Повторите сообщение.".into()));
            let _ = inbox.send(Msg::Prepared(id, generation, Box::new(Prepared { snapshot, result, fresh, missing_folder })));
        }).map_err(|e| format!("Не удалось начать подготовку агента: {e}"))?;
        self.generation = generation;
        self.agent = Some(Box::<Pending>::default());
        self.heard_nothing();
        Ok(())
    }
}

impl Hub {
    pub fn on_prepared(&mut self, id: u64, generation: u32, prepared: Prepared, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.generation != generation || !slot.agent.as_ref().is_some_and(|a| a.preparing()) {
            return;
        }
        let result = if prepared.snapshot.matches(slot) && prepared.fresh.as_ref().is_none_or(|f| f.is_current()) {
            prepared.result
        } else {
            Err("Настройки изменились во время подготовки агента. Повторите сообщение.".into())
        };
        let mut inputs: std::collections::VecDeque<_> = slot.agent.as_ref().unwrap().prepared_input().into();
        let has_messages = inputs.iter().any(|input| matches!(input, StartingInput::Message(..)));
        let mut applied = None;
        let mut soul = None;
        let result = result.and_then(|(config, plan, revision, quick)| {
            let (agent, events) = (self.start)(config, slot.info.role)
                .map_err(|e| if prepared.missing_folder {
                    crate::words::tree::no_folder(slot.info.provider.label(), &slot.info.cwd)
                } else {
                    format!("Не удалось запустить {}: {e}", slot.info.provider.label())
                })?;
            slot.compact.window = plan;
            super::follow::forward(id, generation, events, self.inbox.clone(), crate::shots::dir_of(&slot.journal.path()));
            slot.agent = Some(agent);
            slot.started_on();
            slot.started();
            slot.reconfigure = false;
            while let Some(input) = inputs.front() {
                let agent = slot.agent.as_ref().unwrap();
                match input {
                    StartingInput::Message(text, pictures) => agent.say(text, pictures).map_err(|e| e.to_string())?,
                    StartingInput::Rewind { checkpoint, dry } => {
                        let error = match agent.control(&Control::Rewind { checkpoint: checkpoint.clone(), dry: *dry }) {
                            Ok(true) => None,
                            Ok(false) => Some(crate::words::chat::cannot_rewind().to_string()),
                            Err(error) => Some(error.to_string()),
                        };
                        // A rejected control did not fail startup. Report it as
                        // rewind's own outcome, as the live control path does,
                        // and keep the CLI and subsequent requests intact.
                        if let Some(event) = error.as_deref().and_then(|error| input.failure(error)) {
                            slot.record(Item::Agent { event });
                        }
                    }
                }
                inputs.pop_front();
            }
            slot.updates.taken();
            applied = revision;
            soul = Some(quick);
            slot.quiet_since = now;
            if has_messages {
                slot.works(now);
            }
            Ok(())
        });
        if let Err(message) = result {
            tracing::warn!(id, %message, "agent preparation failed");
            // News it was handed is told again with the next event, never lost and never by a timer (#1716).
            if slot.updates.unheard() {
                slot.round.handling_updates = false;
            }
            for input in inputs {
                if let Some(event) = input.failure(&message) {
                    slot.record(Item::Agent { event });
                }
            }
            slot.stop();
            slot.record(Item::Agent { event: Event::TurnFinished { ok: false, error: Some(message) } });
            self.store.save(&slot.info, false);
            slot.cool();
            self.rested(id, true, now);
        }
        if let Some(revision) = applied {
            self.dispatcher_settings_applied(id, generation, revision);
        }
        let started = soul.is_some();
        if let Some(quick) = soul {
            self.soul_started(id, quick);
        }
        // After the soul: a phrase asked while it was being prepared is asked in its manner.
        self.quick_started(id, started);
        self.tell_watchers();
    }
}

#[cfg(test)]
type Discovery = Box<dyn FnOnce(&Project) -> Result<Vec<String>, String> + Send>;

#[cfg(test)]
thread_local! {
    // A per-test executor seam; production always calls Project::knowledge_base.
    static DISCOVERY: RefCell<Option<Discovery>> = RefCell::new(None);
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod control_tests;
