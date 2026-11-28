// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The dispatcher — the voice of NovaOS — and its tasks.
//!
//! The dispatcher is a session of its own role: the system's one for
//! everything outside projects, made on first use, and one per project,
//! made with the project ([`super::projects`]); each is kept like any
//! other. A project's runs the agent of the project's dispatcher role, in
//! its main folder, and its tasks the agent of its tasks role. It runs the
//! dispatcher's model chosen in «Роли» (else the voice's, else a fast one)
//! that only looks and talks; real work goes to task sessions it starts with its tools
//! (`nova-dispatch`), ordinary chats that name it as their parent. The hub
//! follows its tasks: a turn's end, an approval, a plan step done or a
//! failure queue a line for the dispatcher ([`super::updates`]), and once
//! it is idle and someone listens, the lines go to it in one message
//! marked as the service's ([`UPDATES`]), so it can tell the user. It is
//! never interrupted: while it works (the user speaks to it), the lines
//! wait. Everything here is driven by events; nothing polls.

use super::{no_session, updates, Hub, Slot};
use crate::server::Client;
use nova_agent::{
    projects::{self, Project},
    role_agents::AgentRole,
    roles::{self, RoleModels},
    wire::{Message, Role, State, DISPATCHER_VAR, UPDATES},
    Autonomy, Brief, Config, Provider,
};
use std::{path::Path, sync::mpsc::Sender, sync::Arc, time::Instant};



/// Reads the models chosen for the voice and its tasks (tests give a stand-in).
pub type Models = Arc<dyn Fn() -> RoleModels + Send + Sync>;

/// The choice in Settings → Помощник, read from the compositor's settings.
pub fn from_settings() -> Models {
    Arc::new(|| RoleModels::read(&roles::settings_path()))
}

/// What an agent is started with from Settings → Помощник and its
/// project (`project`, the session's), read as it starts. Unless the
/// session has a model of its own (picked for it, or its profile's), the
/// dispatcher runs its project's dispatcher model, else the dispatcher's
/// of «Роли», else the voice's (as before it had a role), else the fast one; a task its project's tasks model, else the
/// tasks' model of Settings or the CLI's default. Every session thinks
/// with its own effort, else its project role's, else its role's in
/// Settings (chats, the voice, the dispatcher — else the voice's —, tasks), except on a profile: another server
/// may not know it. A project role counts on its own CLI only. The
/// dispatcher has eyes only (its tools are its hands) and its own id for
/// its tools. A project's task gives its subagents the subtasks role's
/// model and effort, where the CLI takes them; every agent of a project —
/// a chat the user started in it too — is told the project and its
/// instructions. Without a project's, Settings' subtasks model and effort.
pub fn configure(info: &nova_agent::wire::SessionInfo, models: &Models, project: Option<&Project>, config: &mut Config) {
    // Callers that need discovery use Slot::wake's executor. Side answers
    // discard instructions and need no filesystem scan.
    configure_with_knowledge(info, models, project, config, &[]);
}

pub(super) fn configure_with_knowledge(
    info: &nova_agent::wire::SessionInfo, models: &Models, project: Option<&Project>, config: &mut Config, knowledge: &[String],
) {
    let own = config.model.is_some() || config.endpoint.is_some();
    let chosen = models();
    // What it says from now on is in the language chosen by then.
    chosen.speak();
    let efforts = &chosen.efforts;
    let part = projects::Role::of_session(info.role, info.parent);
    let choice = |role| project.and_then(|p| p.roles.on(role, info.provider));
    let mine = part.or_else(|| project.map(|_| projects::Role::Tasks)).and_then(choice);
    let task = info.parent.is_some() || project.is_some();
    if !own {
        let role_model = mine.filter(|_| info.role != Role::Companion).and_then(|c| c.model());
        config.model = role_model.or_else(|| chosen.session_model(info.provider, info.role, task, info.voice_of.is_some())).map(String::from);
    }
    if info.role == Role::Companion {
        config.read_only = true;
        if let Some(chat) = info.parent.or(info.voice_of) {
            config.env.push((crate::companion::CHAT_VAR.into(), chat.to_string()));
        }
        if info.voice_of.is_some() {
            config.env.push((crate::companion::SECRETARY_VAR.into(), "1".into()));
        }
    } else if info.role == Role::Dispatcher {
        // «План» is its tasks' mode: the dispatcher itself has eyes only
        // then, and in plan mode the CLI would ask for each of its own
        // tools (seen live 2026-10-28: nine cards in ten minutes, and none
        // answered while nobody listens).
        if config.autonomy == Autonomy::Plan {
            config.autonomy = Autonomy::Ask;
        }
        // Hands of its own with full access, else eyes only (`dispatch_access`).
        config.read_only = !super::dispatch_access::hands(config.autonomy);
        config.env.push((DISPATCHER_VAR.into(), info.id.to_string()));
        // On autopilot it is told so, and its tools say so ([`nova_agent::autopilot`]).
        if info.autopilot {
            config.env.push((nova_agent::autopilot::VAR.into(), "1".into()));
        }
        // A project's dispatcher: its tools tidy the project's finished tasks.
        if let Some(project) = project {
            config.env.push((nova_agent::wire::PROJECT_VAR.into(), project.id.clone()));
        }
        // Its project's skills, the user's and NovaOS's manager ([`super::dispatch_skills`]).
        super::dispatch_skills::give(info.provider, project, config);
    } else if info.parent.is_some() {
        // A project's subtasks role, else «Роли»' subtasks.
        match choice(projects::Role::Subtasks) {
            Some(sub) => {
                config.subagent_model = sub.model().map(String::from);
                config.subagent_effort = sub.effort().map(String::from);
            }
            None if config.endpoint.is_none() => {
                config.subagent_model = chosen.subtasks.get(info.provider).map(String::from);
                config.subagent_effort = efforts.subtasks.get(info.provider).map(String::from);
            }
            None => {}
        }
    }
    if config.endpoint.is_none() {
        let inherited = mine.filter(|_| info.role != Role::Companion).and_then(|c| c.effort());
        config.effort = info.effort.as_deref().or(inherited)
            .or_else(|| chosen.session_effort(info.provider, info.role, task, config.model.as_deref())).map(String::from);
    }
    match (project, part) {
        // A task is told where the project's knowledge base is, read as it starts (as Settings are).
        (Some(project), Some(projects::Role::Tasks)) => {
            let base = projects::knowledge::task_words(knowledge);
            config.instructions = Some(format!("{}{base}", project.context(projects::Role::Tasks)));
        }
        // Its dispatcher checks every task against it and keeps it, itself when it has hands (`docs/system-brain/dispatcher.md`).
        (Some(project), Some(projects::Role::Dispatcher)) => {
            let base = projects::knowledge::knowledge_words(knowledge, !config.read_only);
            config.instructions = Some(format!("{}\n\n{base}", project.context(projects::Role::Dispatcher)));
        }
        (Some(project), Some(part)) => config.instructions = Some(project.context(part)),
        // A chat the user started in the project (`JoinProject`).
        (Some(project), None) => config.instructions = Some(project.chat_context()),
        (None, _) => {}
    }
    // Ordinary project chats/tasks get sources, never the manager or its tools.
    if project.is_some() && info.role != Role::Dispatcher {
        super::dispatch_skills::give_task(info.provider, project, config);
    }
    // A project's dispatcher: what skills it has and that it loads, writes and improves them ([`super::dispatch_skills`]).
    if info.role == Role::Dispatcher && project.is_some() {
        let skills = super::dispatch_skills::skills_words(info.provider, project, !config.read_only);
        config.instructions = Some(format!("{}\n\n{skills}", config.instructions.take().unwrap_or_default()).trim_start().to_string());
    }
    // In the background nobody reads its answer as it comes: it asks with a card (#1280).
    if info.parent.is_some() && info.role == Role::Chat {
        if info.provider == Provider::CLAUDE {
            for key in ["CLAUDE_CODE_PROMPT_CACHE_TTL", "CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL"] {
                config.env.push((key.into(), "5m".into()));
            }
        }
        let tests = "Run each required test, linter or repository check directly with nova-test-summary -- COMMAND ARGS. \
                     Read its short receipt as printed. Piping through tail or tee can mask a failing exit status. \
                     Finish any project-required docs and lessons before the final green run so its receipt matches the delivered tree. \
                     Report the command, exit, full source and log reference so the dispatcher can check adjacent behavior.";
        config.instructions = Some(format!("{}{}\n\n{tests}", config.instructions.take().unwrap_or_default(), nova_agent::asks::TOLD).trim_start().to_string());
    }
}

impl Hub {
    /// The dispatcher of `project` (`None`: the system's), made now if there
    /// is none. `model` and `autonomy` change the one there like
    /// [`Hub::configure`]. A project's is made on the CLI of its dispatcher
    /// role (else `provider`), on the role's profile or subscription, in its
    /// main folder.
    pub(super) fn dispatcher(&mut self, provider: Option<Provider>, model: Option<String>, autonomy: Option<Autonomy>, project: Option<String>) -> Result<u64, String> {
        let project = project.map(|id| self.project(&id)).transpose()?;
        let of = project.as_ref().map(|p| p.id.clone());
        let found = self.sessions.values().find(|s| s.info.role == Role::Dispatcher && s.info.project == of).map(|s| (s.info.id, s.info.model.clone(), s.info.autonomy));
        if let Some((id, now_model, now_autonomy)) = found {
            let model = model.filter(|m| Some(m) != now_model.as_ref() && !(m.is_empty() && now_model.is_none()));
            let autonomy = autonomy.filter(|a| *a != now_autonomy);
            if model.is_some() || autonomy.is_some() {
                self.configure(id, model, autonomy)?;
            }
            return Ok(id);
        }
        // A sandbox copy's dispatcher lives in the copy's home (#704).
        let home = Some(nova_paths::xdg::agents_home()).filter(|h| h.is_dir()).map_or_else(|| "/".into(), |h| h.to_string_lossy().into_owned());
        let role = project.as_ref().and_then(|p| p.roles.dispatcher.clone());
        let cwd = project.as_ref().and_then(|p| p.folder()).filter(|f| Path::new(f).is_dir()).map_or(home, String::from);
        let model = model.filter(|m| !m.is_empty());
        let place = match &role {
            Some(r) => self.on_role_login(self.place(None, r.provider, r.profile().map(String::from), model), Some(r)),
            // The dispatcher's agent of «Роли», else the voice's, else the CLI asked for.
            None => {
                let agents = (self.models)().agents;
                let role = if agents.dispatcher.is_some() { AgentRole::Dispatcher } else { AgentRole::Voice };
                let chosen = agents.of(role).map(|r| r.agent.provider);
                self.place(Some(role), chosen.or(provider).unwrap_or_default(), None, model)
            }
        };
        let autonomy = autonomy.unwrap_or(super::dispatch_access::DEFAULT);
        let id = self.create_at(place, &cwd, autonomy, Role::Dispatcher, None)?;

        if let Some(slot) = self.sessions.get_mut(&id) {
            let title = crate::words::tasks::dispatcher();
            slot.info.title = project.as_ref().map_or_else(|| title.to_string(), |p| format!("{title} · {}", p.name));
            self.store.save(&slot.info, false);
        }
        self.join_project(id, project);
        Ok(id)
    }

    /// Session `id` at a glance; `None` when its journal is being read
    /// back first ([`Hub::on_loaded`] replies).
    pub(super) fn brief(&mut self, client: &Client, id: u64, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if slot.journal.is_loaded() {
            return Ok(Some(Message::Brief { brief: slot.brief_for(client) }));
        }
        self.wait_for_journal(id, client, super::Wants::Brief, reply);
        Ok(None)
    }

    /// Queue task `task`'s `line` for its dispatcher `parent`.
    pub(super) fn tell_dispatcher(&mut self, parent: u64, task: u64, line: String, event: Option<updates::JournalEvent>) {
        // What its ledger says of the task: no goal yet, or the goal to judge its result by ([`super::ledger`]).
        let line = self.with_goal(parent, task, line);
        let own = self.sessions.get(&task).is_some_and(|s| s.info.parent == Some(parent));
        let line = if own { self.with_update_facts(parent, task, line) } else { line };
        if let Some(dispatcher) = self.sessions.get_mut(&parent).filter(|s| s.info.role == Role::Dispatcher) {
            if dispatcher.updates.task_line(task, line, updates::Attention::Wake, event) {
                dispatcher.round.news();
            }
        }
    }

    /// Tell every dispatcher, and every task with subtasks, that may hear
    /// now its queued updates ([`super::parents`]).
    pub(super) fn deliver(&mut self, now: Instant) {
        let owing: Vec<u64> = self.sessions.values().filter(|s| s.may_hear()).map(|s| s.info.id).collect();
        for id in owing.iter().copied() {
            // A question the person did not hear is not told again into a paused microphone: it would only be unheard
            // again, and owed again, every few minutes. It goes when they are back (`Hub::talk` wakes this step).
            if !self.sessions.get(&id).is_some_and(|s| s.talk.paused()) {
                self.settle_owed(id);
            }
            // A wait answered before it was told is no news ([`super::decisions`]).
            let waiting = self.waiting_under(id);
            if let Some(slot) = self.sessions.get_mut(&id) {
                slot.updates.drop_waits(|task| waiting.contains(&task));
            }
        }
        for id in owing {
            if self.sessions.get(&id).is_some_and(|s| s.updates.has_scoped_words()) && self.must_wait(id) { continue; }
            let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.may_hear()) else { continue };
            let role = slot.info.role;
            let Some(mut batch) = slot.updates.take_batch(now) else { continue };
            let text = batch.for_session(self, id);
            // What its scribe holds open rides with the news, never waking it by itself ([`super::scribe`]).
            let before = text.len();
            let text = if role == Role::Dispatcher { self.scribing.ride(id, text) } else { text };
            batch.appended(&text[before..]);
            // On autopilot its mode is said with the news it decides about ([`super::autopilot`]).
            let on = role == Role::Dispatcher && self.sessions.get(&id).is_some_and(|s| s.info.autopilot);
            // Off, while something under it waits for the user: that only the user answers it ([`super::autopilot`]).
            let said = match on {
                true => {
                    let mut news = super::autopilot::reminded(&text);
                    if let Some(wait) = &self.sessions[&id].info.asks {
                        news.push('\n');
                        news.push_str(&crate::words::autopilot::held_step(wait));
                    }
                    news
                },
                false if role == Role::Dispatcher && !self.waiting_under(id).is_empty() => super::autopilot::reminded_off(&text),
                false => text.clone(),
            };
            // Queue the checkpoint on the journal writer before handing the turn to the CLI.
            if on {
                if let Some(slot) = self.sessions.get_mut(&id) {
                    slot.round.handling_updates = true;
                }
                self.keep_promises();
            }
            // No quick phrase on news: it is the Dispatcher's own work, and the person waits on nothing there; the quick voice
            // fills only the wait for an answer to their words, and its phrase on a first tool too (22.11, chat 749: 486
            // turns of news to 54 of the person's words, a phrase on most).
            match self.say_as(id, &said, &[], Some(UPDATES), now) {
                // A CLI still starting has not heard it yet: told again if it never starts (#1716).
                Ok(()) => {
                    if let Some(slot) = self.sessions.get_mut(&id).filter(|s| {
                        s.resolving.is_some() || s.handing_wait.is_some() || s.agent.as_ref().is_some_and(|a| a.preparing())
                    }) {
                        slot.updates.handed(batch);
                    }
                }
                Err(err) => {
                    tracing::warn!(id, %err, "cannot tell the session its tasks' updates: kept for the next news");
                    if let Some(slot) = self.sessions.get_mut(&id) {
                        slot.round.handling_updates = false;
                        slot.updates.put_back(batch);
                    }
                }
            }
            // Rounds are a dispatcher's: a task hears of its subtasks by their news.
            if role == Role::Dispatcher {
                self.after_told(id, now);
            }
        }
    }

    /// Resume an interrupted managerial turn with a fresh review of state,
    /// since a tool invoked before the interruption may already have succeeded.
    pub(super) fn recover_interrupted_updates(&mut self, ids: &[u64]) {
        for id in ids {
            if self.held.has(*id) {
                continue;
            }
            if let Some(slot) = self.sessions.get_mut(id) {
                if !std::mem::take(&mut slot.round.handling_updates) {
                    continue;
                }
                slot.updates.recover(crate::words::autopilot::interrupted_updates().into());
            }
        }
    }

    /// When updates held back by their pace are due (a dispatcher that
    /// cannot hear now is told when what it waits for happens).
    pub(super) fn updates_deadline(&self) -> Option<Instant> {
        self.sessions.values().filter(|s| s.may_hear()).filter_map(|s| {
            let due = s.updates.held_until()?;
            (!s.updates.has_scoped_words() || !self.must_wait(s.info.id)).then_some(due)
        }).min()
    }
}

impl Slot {
    /// The session at a glance, from the window of its journal in memory
    /// and its latest plan, also one older than the window.
    pub(super) fn brief(&self) -> Brief {
        self.brief_cut(nova_agent::BRIEF_TEXT)
    }

    /// Its brief as `client` asks it: a task by its door reads its
    /// subtask's answer whole, as its result, and a dispatcher its task's
    /// ([`nova_agent::ANSWER_TEXT`]); the user's window shows a glance.
    pub(super) fn brief_for(&self, client: &Client) -> Brief {
        use crate::doors::Door;
        match client.door {
            Door::Task | Door::Dispatcher => {
                // An agent reads a card's lines; the card whole is the user's window's (#1782).
                let mut brief = self.brief_cut(nova_agent::ANSWER_TEXT);
                brief.pending.iter_mut().for_each(|w| w.tool = None);
                brief
            }
            Door::Full => self.brief(),
        }
    }

    pub(super) fn brief_cut(&self, answer: usize) -> Brief {
        let mut brief = Brief::with_answer(&self.info, self.journal.entries(), &self.pending, answer);
        brief.queued = self.held;
        if brief.plan.is_empty() {
            brief.plan = self.journal.plan().map(<[_]>::to_vec).unwrap_or_default();
        }
        brief
    }

    /// Task news worth telling its dispatcher, as a line.
    pub(super) fn update_line(&self) -> String {
        let brief = self.brief();
        updates::line_resting(&brief, Some(self), None)
    }

    /// A dispatcher with updates that may hear them now: someone listens,
    /// or it does not rest (it follows its tasks for the user who is away,
    /// [`super::rounds`]); and it neither works nor waits (the user is not
    /// speaking to it). A task with subtasks: [`super::parents`].
    fn may_hear(&self) -> bool {
        // An ask to archive waits for the user, not its agent: it hears meanwhile (`archive_ask`).
        let free = matches!(self.info.state, State::Idle | State::Asleep) && self.resolving.is_none() && !self.waits_for_answer();
        match self.info.role {
            // On autopilot it decides for a user who is away: it hears whether it rests or not.
            Role::Dispatcher => {
                let listening = !self.subscribers.is_empty() || !self.info.rest || self.info.autopilot;
                (self.updates.wakes() || self.updates.has_questions()) && listening && free && (self.info.asks.is_none() || self.info.autopilot)
            }
            Role::Chat => self.parent_may_hear() && free,
            // A chat's companion hears its chat only while someone talks through it.
            Role::Companion => !self.updates.is_empty() && !self.subscribers.is_empty() && free,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::{updates::GAP, world::World};
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Request},
        Event, PlanItem, PlanStatus,
    };
    use std::time::Duration;

    fn dispatcher(w: &mut World) -> u64 {
        match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    /// A task of dispatcher `parent`, told `text`; its agent is the latest stand-in.
    fn task(w: &mut World, parent: u64, text: &str) -> u64 {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(parent) }) else { panic!() };
        assert_eq!(w.ask(Request::say(id, text)), Message::Ok);
        id
    }

    /// What the dispatcher's agent was told by the service.
    fn told(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    #[test]
    fn one_dispatcher_per_user_made_on_first_use_and_kept_over_a_restart() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        let id = dispatcher(&mut w);
        assert_eq!(dispatcher(&mut w), id, "the same one");
        let info = w.hub.list().into_iter().find(|i| i.id == id).unwrap();
        assert_eq!((info.role, info.title.as_str(), info.autonomy, info.provider), (Role::Dispatcher, "Диспетчер", Autonomy::Auto, Provider::CLAUDE));
        assert!(Path::new(&info.cwd).is_dir());
        w.ask(Request::say(id, "привет"));
        let config = w.fakes.lock().unwrap().configs[0].clone();
        assert_eq!((config.model.as_deref(), config.read_only), (Some("haiku"), false), "a fast model, with hands of its own in «Без вопросов»");
        assert!(config.env.contains(&(DISPATCHER_VAR.to_string(), id.to_string())));
        assert_eq!(w.hub.list()[0].title, "Диспетчер", "its first message does not rename it");
        w.hub.shutdown();
        drop(w);
        let mut w = World::new(dir);
        assert_eq!(dispatcher(&mut w), id, "still there after a restart");
        assert_eq!(w.hub.list().len(), 1);
    }

    #[test]
    fn a_model_thinks_with_its_own_effort_when_its_role_chooses_none() {
        let mut w = World::new(scratch());
        {
            let mut m = w.models.lock().unwrap();
            m.tasks.set(Provider::CLAUDE, Some("opus".into()));
            m.models.set_effort(Provider::CLAUDE, "opus", Some("high".into()));
            m.efforts.voice.set(Provider::CLAUDE, Some("low".into()));
        }
        let d = dispatcher(&mut w);
        w.ask(Request::say(d, "привет"));
        task(&mut w, d, "прогони тесты");
        let efforts: Vec<Option<String>> = w.fakes.lock().unwrap().configs.iter().map(|c| c.effort.clone()).collect();
        assert_eq!(efforts, [Some("low".into()), Some("high".into())], "the voice's role wins; the task's opus has its own");
    }

    /// The user asked: the dispatcher's model is chosen in Settings like
    /// the other roles', and the dispatcher takes it from there.
    #[test]
    fn a_dispatcher_runs_the_model_and_effort_of_its_role_else_the_voices() {
        let mut w = World::new(scratch());
        {
            let mut m = w.models.lock().unwrap();
            m.voice.set(Provider::CLAUDE, Some("haiku".into()));
            m.efforts.voice.set(Provider::CLAUDE, Some("low".into()));
        }
        let d = dispatcher(&mut w);
        w.ask(Request::say(d, "привет"));
        let first = w.fakes.lock().unwrap().configs.last().cloned().unwrap();
        assert_eq!((first.model.as_deref(), first.effort.as_deref()), (Some("haiku"), Some("low")), "no dispatcher's choice: the voice's, as before");
        {
            let mut m = w.models.lock().unwrap();
            m.dispatcher.set(Provider::CLAUDE, Some("opus".into()));
            m.efforts.dispatcher.set(Provider::CLAUDE, Some("high".into()));
        }
        // A project's dispatcher made now, and the system's started again: both read «Роли» as they start.
        w.hub.set_projects(Box::new(nova_agent::projects::MemoryStore::default()));
        let project = nova_agent::projects::Project { name: "Веб".into(), folders: vec![std::env::temp_dir().to_string_lossy().into_owned()], ..Default::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
        let pd = w.hub.list().into_iter().find(|i| i.role == Role::Dispatcher && i.project.as_deref() == Some(project.id.as_str())).unwrap().id;
        w.ask(Request::say(pd, "как проект?"));
        let made = w.fakes.lock().unwrap().configs.last().cloned().unwrap();
        assert_eq!((made.model.as_deref(), made.effort.as_deref()), (Some("opus"), Some("high")), "the dispatcher's role");
    }

    #[test]
    fn short_cache_belongs_only_to_claude_workers_and_test_receipts_to_all_workers() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let mut info = w.hub.list().into_iter().find(|i| i.id == d).unwrap();
        for (role, parent, worker) in [(Role::Chat, Some(d), true), (Role::Chat, None, false),
                                       (Role::Companion, Some(d), false), (Role::Dispatcher, None, false)] {
            for provider in [Provider::CLAUDE, Provider::CODEX] {
                info.role = role;
                info.parent = parent;
                info.provider = provider;
                let mut config = Config::new(provider, "/");
                configure(&info, &w.hub.models, None, &mut config);
                for key in ["CLAUDE_CODE_PROMPT_CACHE_TTL", "CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL"] {
                    let ttl = config.env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
                    assert_eq!(ttl, (worker && provider == Provider::CLAUDE).then_some("5m"));
                }
                let instructions = config.instructions.as_deref().unwrap_or_default();
                for part in ["nova-test-summary -- COMMAND", "tail or tee", "full source and log reference"] {
                    assert_eq!(instructions.contains(part), worker);
                }
            }
        }
    }

    #[test]
    fn the_voice_and_its_tasks_run_the_models_chosen_in_settings() {
        let mut w = World::new(scratch());
        {
            let mut m = w.models.lock().unwrap();
            m.voice.set(Provider::CLAUDE, Some("sonnet".into()));
            m.tasks.set(Provider::CLAUDE, Some("opus".into()));
            m.efforts.voice.set(Provider::CLAUDE, Some("low".into()));
            m.efforts.tasks.set(Provider::CLAUDE, Some("max".into()));
            m.efforts.chats.set(Provider::CLAUDE, Some("high".into()));
            m.subtasks.set(Provider::CLAUDE, Some("haiku".into()));
            m.efforts.subtasks.set(Provider::CLAUDE, Some("low".into()));
        }
        let d = dispatcher(&mut w);
        w.ask(Request::say(d, "привет"));
        task(&mut w, d, "прогони тесты");
        let chat = w.create();
        w.ask(Request::say(chat, "привет"));
        let models: Vec<Option<String>> = w.fakes.lock().unwrap().configs.iter().map(|c| c.model.clone()).collect();
        assert_eq!(models, [Some("sonnet".into()), Some("opus".into()), None], "voice, task, then a chat of its own");
        let efforts: Vec<Option<String>> = w.fakes.lock().unwrap().configs.iter().map(|c| c.effort.clone()).collect();
        assert_eq!(efforts, [Some("low".into()), Some("max".into()), Some("high".into())], "each role's effort");
        let subagents: Vec<(Option<String>, Option<String>)> = w.fakes.lock().unwrap().configs.iter().map(|c| (c.subagent_model.clone(), c.subagent_effort.clone())).collect();
        assert_eq!(subagents[1], (Some("haiku".into()), Some("low".into())), "a task's subagents");
        assert_eq!(subagents[2], (None, None), "a chat has none of its own");

        // A model the dispatcher names for a task, or one picked for the voice, wins.
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: Some("haiku".into()), autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) }) else { panic!() };
        w.ask(Request::say(id, "быстро"));
        assert_eq!(w.fakes.lock().unwrap().configs.last().unwrap().model.as_deref(), Some("haiku"));

        // Settings back to the defaults: the fast model, the CLI's own.
        *w.models.lock().unwrap() = Default::default();
        let mut config = Config::new(Provider::CLAUDE, "/");
        let info = w.hub.list().into_iter().find(|i| i.id == d).unwrap();
        configure(&info, &w.hub.models, None, &mut config);
        assert_eq!(config.model.as_deref(), Some("haiku"));
    }

    #[test]
    fn a_dispatcher_in_plan_mode_runs_its_own_tools_and_its_tasks_plan() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Plan), project: None }) else { panic!() };
        w.ask(Request::say(d, "три задачи"));
        let config = w.fakes.lock().unwrap().configs[0].clone();
        assert_eq!((config.autonomy, config.read_only), (Autonomy::Ask, true), "eyes only, its tools without a card");
        assert_eq!(w.hub.list().into_iter().find(|i| i.id == d).unwrap().autonomy, Autonomy::Plan, "its tasks' mode stays the user's");
    }

    #[test]
    fn a_task_names_a_dispatcher_as_its_parent() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "прогони тесты NovaOS");
        let info = w.hub.list().into_iter().find(|i| i.id == t).unwrap();
        assert_eq!((info.parent, info.role, info.title.as_str()), (Some(d), Role::Chat, "прогони тесты NovaOS"));
        assert!(!w.fakes.lock().unwrap().configs[0].read_only, "a task works as any chat");
        let chat = w.create();
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let reply = w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(chat) });
        assert!(matches!(reply, Message::Error { .. }), "only a dispatcher has tasks: {reply:?}");
    }

    #[test]
    fn updates_wait_until_the_dispatcher_is_idle_and_come_batched() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        // The user speaks: the dispatcher works and starts a task.
        w.ask(Request::say(d, "поставь задачу"));
        let dispatcher_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        let t = task(&mut w, d, "прогони тесты");
        let step = |t: &str, s| PlanItem { text: t.into(), status: s };
        w.agent(Event::Plan { items: vec![step("собрать", PlanStatus::Done), step("тесты", PlanStatus::InProgress)] });
        w.agent(nova_agent::Event::Approval(nova_agent::Approval { id: "a1".into(), tool: nova_agent::Tool::Command { command: "sudo apt install ripgrep".into(), cwd: None }, reason: None }));
        assert!(told(&w).is_empty(), "never mid-turn");
        // The dispatcher's turn ends: the updates go at once, as one message with the latest line.
        dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        let off = crate::words::autopilot::off_reminder();
        assert_eq!(told(&w), [format!("[обновления задач]\n{off}\nЗадача {t} «прогони тесты»: план 1/2, ждёт разрешения: $ sudo apt install ripgrep")]);
        let seen = w.seen();
        let marked = seen.iter().find_map(|e| match &e.item {
            Item::User { text, source, .. } if text.starts_with(nova_agent::words::updates()) => Some(source.clone()),
            _ => None,
        });
        assert_eq!(marked, Some(Some(UPDATES.to_string())), "journaled as the service's");
        assert_eq!(w.hub.sessions[&d].info.state, State::Working, "and the dispatcher narrates");
        dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        // The task's turn ends soon after: held back by the pace.
        w.ask(Request::Answer { id: t, approval: "a1".into(), decision: nova_agent::Decision::Allow });
        let task_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        task_agent.send(Event::Text { id: "x".into(), delta: "Все тесты прошли.".into() }).unwrap();
        w.next();
        task_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert_eq!(told(&w).len(), 1, "not twice within the gap");
        let due = w.hub.next_deadline().unwrap();
        assert!(due <= w.now + GAP, "a timer for the pace, not a poll");
        w.later(GAP);
        let all = told(&w);
        assert_eq!(all.len(), 2);
        assert!(all[1].ends_with("план 1/2, остановилась, ответ: «Все тесты прошли.»; цели в журнале нет"), "steps left in the plan: {}", all[1]);
    }

    #[test]
    fn the_dispatcher_hears_what_the_user_said_to_its_task_and_not_its_own_words() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        let t = task(&mut w, d, "добавь mul");
        assert!(told(&w).iter().all(|m| !m.contains("человек")), "the brief is the dispatcher's, not the user's: {:?}", told(&w));
        w.later(GAP);
        // The user opens the task and answers it there.
        let task_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        assert_eq!(w.ask(Request::say(t, "да")), Message::Ok);
        assert_eq!(told(&w).pop().unwrap(), format!("[обновления задач]\nЗадача {t} «добавь mul»: человек сам написал ей: «да»"), "an idle dispatcher hears it at once");
        // It narrates; the task ends meanwhile; its line waits for the dispatcher's turn.
        let dispatcher_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        task_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.later(GAP);
        assert_eq!(told(&w).pop().unwrap(), format!("[обновления задач]\nЗадача {t} «добавь mul»: закончила; цели в журнале нет"));
        // The dispatcher's own words to its task are no news to it.
        let client = w.client.clone().behind(crate::doors::Door::Dispatcher);
        let before = told(&w).len();
        assert_eq!(w.ask_as(&client, Request::say(t, "продолжай")), Message::Ok);
        w.later(GAP);
        assert!(told(&w)[before..].iter().all(|m| !m.contains("человек")), "{:?}", told(&w));
    }

    #[test]
    fn a_resting_dispatcher_nobody_listens_to_is_told_nothing_until_someone_attaches() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        assert_eq!(w.ask(Request::Rest { id: d, rest: true }), Message::Ok);
        let t = task(&mut w, d, "сделай");
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(GAP * 10);
        assert!(told(&w).is_empty(), "a dispatcher nobody hears is not woken up");
        assert_eq!(w.hub.next_deadline().map(|at| at > w.now + Duration::from_secs(60)), Some(true), "only the task's idle sleep is due");
        w.ask(Request::Attach { id: d, after: 0 });
        assert_eq!(told(&w), [format!("[обновления задач]\nЗадача {t} «сделай»: закончила; цели в журнале нет")]);
    }

    #[test]
    fn a_closed_task_has_nothing_more_to_tell_and_chats_tell_nobody() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::say(d, "две задачи"));
        let dispatcher_agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        let t = task(&mut w, d, "первая");
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::Close { id: t });
        let chat = w.create();
        w.ask(Request::say(chat, "просто чат"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::Attach { id: d, after: 0 });
        dispatcher_agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert!(told(&w).is_empty());
    }

    #[test]
    fn a_brief_of_a_sleeping_task_reads_its_journal_back() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        let t = task(&mut w, d, "собери");
        w.agent(Event::Text { id: "x".into(), delta: "Собрал.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::agents::IDLE_SLEEP);
        assert!(!w.hub.sessions[&t].journal.is_loaded(), "asleep, unloaded");
        let Message::Brief { brief } = w.ask(Request::Brief { id: t }) else { panic!() };
        assert_eq!((brief.text.as_str(), brief.state, brief.title.as_str()), ("Собрал.", State::Asleep, "собери"));
        assert!(matches!(w.ask(Request::Brief { id: 99 }), Message::Error { .. }));
    }

    /// A research task's report was told to the user up to its fourth
    /// section: the dispatcher's door read a glance of it (323, 2026-11-13).
    #[test]
    fn a_dispatcher_reads_its_tasks_answer_whole() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        let t = task(&mut w, d, "исследуй");
        let report = format!("## Отчёт\n{}## Русский язык\nподдерживается", "строка отчёта; ".repeat(300));
        w.agent(Event::Text { id: "r".into(), delta: report.clone() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let updates = told(&w);
        assert_eq!(updates.len(), 1);
        assert!(updates[0].contains(&report), "the dispatcher receives the result in the completion that starts its review");
        let folder = &w.hub.sessions[&t].info.cwd;
        assert!(updates[0].contains(&crate::words::tasks::full_report_at(folder)), "the full report names its actual working folder");
        let client = w.client.clone().behind(crate::doors::Door::Dispatcher);
        let Message::Brief { brief } = w.ask_as(&client, Request::Brief { id: t }) else { panic!() };
        assert_eq!((brief.text.as_str(), brief.text_cut), (report.as_str(), false), "the report whole, by the dispatcher's door");
        let Message::Brief { brief } = w.ask(Request::Brief { id: t }) else { panic!() };
        assert!(brief.text_cut && brief.text.chars().count() <= nova_agent::BRIEF_TEXT + 1, "a glance in the user's window");
    }

    fn background_job(id: &str, state: nova_agent::JobState) -> Event {
        Event::Job(nova_agent::Job { id: id.into(), kind: nova_agent::JobKind::Command, title: "build".into(),
            state, call: None, steps: 0, output: None })
    }

    #[test]
    fn a_turn_ending_with_registered_jobs_delivers_the_words_and_the_expected_notification() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        let t = task(&mut w, d, "собери");
        w.agent(background_job("done", nova_agent::JobState::Done));
        w.agent(background_job("build", nova_agent::JobState::Running));
        w.agent(background_job("lint", nova_agent::JobState::Running));
        let words = "Пока идёт сборка — ждать результата фоновой команды.\n\n[молчу]";
        w.agent(Event::Text { id: "r".into(), delta: words.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let updates = told(&w);
        assert_eq!(updates.len(), 1);
        let slot = &w.hub.sessions[&t];
        let running = crate::words::tasks::registered_jobs(2);
        assert!(updates[0].contains(words) && updates[0].contains(&running));
        assert!(updates[0].contains(&nova_agent::words::board::folder(&slot.info.cwd)));
        assert!(!updates[0].contains(&crate::words::tasks::full_report_at(&slot.info.cwd)));
        assert!(slot.update_line().contains(&running), "a batched overview also carries the registered count");

        let mut brief = slot.brief();
        brief.asks = Some("Какой проект собирать?".into());
        assert!(updates::line_resting(&brief, Some(slot), None).contains("Какой проект собирать?"));
        brief.asks = None;
        brief.error = Some("compiler unavailable".into());
        assert!(updates::line_resting(&brief, Some(slot), None).contains("compiler unavailable"));
    }

    #[test]
    fn the_job_has_finished_and_the_same_words_are_an_ordinary_report() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        let t = task(&mut w, d, "собери");
        w.agent(background_job("build", nova_agent::JobState::Running));
        w.agent(background_job("build", nova_agent::JobState::Done));
        let words = "Пока идёт сборка — ждать результата фоновой команды.\n\n[молчу]";
        w.agent(Event::Text { id: "r".into(), delta: words.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let updates = told(&w);
        assert_eq!(updates.len(), 1);
        assert!(updates[0].contains(words) && updates[0].contains(&crate::words::tasks::full_report_at(&w.hub.sessions[&t].info.cwd)));
        assert!(!updates[0].contains(&crate::words::tasks::registered_jobs(1)));
    }

    #[test]
    fn queued_results_keep_the_overview_short_and_never_quote_a_later_turn() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Rest { id: d, rest: true });
        let finish = |w: &mut World, title: &str, report: &str| {
            let id = task(w, d, title);
            w.agent(Event::Text { id: "r".into(), delta: report.into() });
            w.agent(Event::TurnFinished { ok: true, error: None });
            id
        };
        let report = format!("{}конец отчёта", "проверено ".repeat(200));
        let t = finish(&mut w, "проверка A", &report);
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        let background = w.hub.sessions[&t].journal.last_seq();
        assert!(w.hub.review_line(d, t, background).is_none(), "a background turn without words has no report of its own");
        finish(&mut w, "проверка B", &report);
        let client = w.client.clone().behind(crate::doors::Door::Dispatcher);
        w.ask_as(&client, Request::say(t, "следующий ход"));
        let original = w.hub.sessions[&t].journal.entries().iter().find(|e|
            matches!(e.item, Item::Agent { event: Event::TurnFinished { .. } })).unwrap().seq;
        assert!(w.hub.review_line(d, t, original).is_none(), "the old event is still queued, its journal has moved on");
        w.ask(Request::Attach { id: d, after: 0 });
        let updates = told(&w);
        assert_eq!(updates.len(), 1);
        assert!(updates[0].contains("проверка A") && updates[0].contains("проверка B"));
        assert!(!updates[0].contains("конец отчёта"), "several results stay an overview");
        assert!(!updates[0].contains(&crate::words::tasks::full_report_at(&w.hub.sessions[&t].info.cwd)));
    }

    #[test]
    fn a_report_larger_than_a_task_status_response_remains_a_preview() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        let t = task(&mut w, d, "подробное исследование");
        let report = format!("{}середина{}", "я".repeat(800), "я".repeat(nova_agent::ANSWER_TEXT));
        w.agent(Event::Text { id: "r".into(), delta: report });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let updates = told(&w);
        assert_eq!(updates.len(), 1);
        assert!(updates[0].contains("яяя") && !updates[0].contains("середина"), "the full report needs an explicit read");
        assert!(!updates[0].contains(&crate::words::tasks::full_report_at(&w.hub.sessions[&t].info.cwd)));
    }

    #[test]
    fn a_short_complete_answer_also_names_its_folder_only_to_its_owner() {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w);
        w.ask(Request::Attach { id: d, after: 0 });
        let t = task(&mut w, d, "проверь");
        w.agent(Event::Text { id: "r".into(), delta: "Проверка прошла".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let slot = &w.hub.sessions[&t];
        let updates = told(&w);
        assert_eq!(updates.len(), 1);
        assert!(updates[0].contains(&crate::words::tasks::full_report_at(&slot.info.cwd)) && updates[0].contains("Проверка прошла"));
        assert!(w.hub.review_line(d + 100, t, slot.journal.last_seq()).is_none());
    }
}
