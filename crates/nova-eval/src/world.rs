// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A stand-in nova-agentd for one sample: the case's world of sessions,
//! answering the dispatcher's tools (`nova-dispatch`) as the service would
//! and keeping every request, so a grade can see what reached the hub.
//! Plain state, no socket ([`crate::serve`] puts it on one).

mod board;
mod summary;
mod work;

use crate::case::{Patch, Seed, Setup, Update};
use crate::texts::Line;
use nova_agent::{
    finished::{Checked, DoneCheck, Verdict},
    wire::{Message, Request, Role, SessionInfo, State},
    Brief, Provider,
};
use serde_json::json;

/// The dispatcher's own id; its tasks name it as their parent.
pub const DISPATCHER: u64 = 1;
/// A secretary's own id in a case of its (`Setup::secretary`): no session of the world, so it never lists itself.
pub const SECRETARY: u64 = 99;
/// What `tell_user` answers in a dispatcher's case: nobody talks with its secretary there (nova-agentd's words).
const UNHEARD_TELL: &str = "Nobody talks with your secretary now: the user has not heard this; your chat keeps it. When they \
    talk to you themselves, tell it if it still matters.";
/// Ids of tasks the dispatcher starts begin here, apart from the case's.
const FIRST_NEW: u64 = 100;

pub struct World {
    sessions: Vec<(SessionInfo, Brief)>,
    /// Model servers that take one task at a time, by name: a second task
    /// on one waits in the queue.
    single: Vec<String>,
    next: u64,
    seen: Vec<Request>,
    /// What `tidy_project` finds of each finished task, by id (no work
    /// when not named); `None`: the dispatcher is the system's.
    verdicts: Option<Vec<(u64, Verdict)>>,
    /// What `close_chat` finds in each session's folder, by id (no work when not named).
    work: Vec<(u64, Verdict)>,
    /// The tasks on this turn's card to archive: as the hub, asks of one turn join one card.
    card: Vec<nova_agent::archive_ask::Asked>,
    /// The project's name and its board ([`board`]); `None`: the dispatcher is the system's.
    board: Option<(String, nova_agent::board::Board)>,
    /// The case is a secretary's (`Setup::secretary`): its `tell_task` to the dispatcher is passed on, as the tasks'
    /// door lets it (`nova-agentd`'s `hub/task_door.rs`).
    secretary: bool,
    /// The current sample's summary versions and cited reports.
    summaries: summary::Samples,
}

/// The id the world gives project `name`: its dispatcher's tools are told it.
pub fn project_id(name: &str) -> String {
    format!("p-{}", name.to_lowercase().replace(char::is_whitespace, "-"))
}

impl World {
    /// The world of `setup`; the dispatcher runs on `provider`, on model
    /// server `profile` if one.
    pub fn new(setup: &Setup, provider: &str, profile: Option<&str>) -> Result<World, String> {
        let mut me = info(&json!({ "id": DISPATCHER, "provider": provider, "cwd": "/home/user", "state": "working", "title": "Диспетчер" }))?;
        (me.role, me.profile) = (Role::Dispatcher, profile.map(String::from));
        let mut sessions = vec![(me, brief(DISPATCHER, "Диспетчер", false))];
        for (seed, parent) in setup.tasks.iter().map(|s| (s, Some(DISPATCHER))).chain(setup.chats.iter().map(|s| (s, s.parent))) {
            sessions.push(session(seed, provider, parent)?);
        }
        let work = setup.tasks.iter().chain(&setup.chats).filter_map(|s| s.verdict.clone().map(|v| (s.brief.id, v))).collect();
        let single = setup.profiles.iter().filter(|p| p.slots == Some(1)).map(|p| p.name.clone()).collect();
        let verdicts = setup.project.as_ref().map(|_| setup.tasks.iter().filter_map(|s| s.verdict.clone().map(|v| (s.brief.id, v))).collect());
        let board = setup.project.as_ref().map(|name| (name.clone(), board::seeded(setup.board.clone(), &project_id(name))));
        Ok(World { sessions, single, next: FIRST_NEW, seen: Vec::new(), verdicts, work, card: Vec::new(), board,
            secretary: setup.secretary, summaries: Default::default() })
    }

    /// Every request the tools sent, in order.
    pub fn seen(&self) -> &[Request] {
        &self.seen
    }

    /// Requests from the `from`th on.
    pub fn seen_since(&self, from: usize) -> &[Request] {
        &self.seen[from.min(self.seen.len())..]
    }

    /// The tasks `id` names (none when there is no such session).
    pub fn brief(&self, id: u64) -> Option<&Brief> {
        self.sessions.iter().find(|(i, _)| i.id == id).map(|(_, b)| b)
    }

    /// The reply to `req`, as nova-agentd's dispatcher door gives it.
    pub fn handle(&mut self, req: Request) -> Message {
        let reply = self.answer(&req);
        self.seen.push(req);
        reply.unwrap_or_else(|message| Message::Error { message })
    }

    fn answer(&mut self, req: &Request) -> Result<Message, String> {
        Ok(match req {
            Request::ProjectSummary { dispatcher, since } => self.project_summary(*dispatcher, since.as_deref())?,
            Request::ProjectEvidence { dispatcher, id, seq } => self.project_evidence(*dispatcher, *id, *seq)?,
            Request::List => Message::Sessions { sessions: self.sessions.iter().map(|(i, _)| i.clone()).collect(), limits: vec![] },
            Request::Brief { id } => {
                // As the door: a chat not the dispatcher's on another model server keeps its words there.
                let (me, it) = (self.info(DISPATCHER), self.info(*id).ok_or_else(|| no_session(*id))?);
                if it.parent != Some(DISPATCHER) && me.map(|m| &m.profile) != Some(&it.profile) {
                    return Err(format!("not by the dispatcher's door: session {id} runs on another model server: its words stay there"));
                }
                Message::Brief { brief: self.brief(*id).cloned().ok_or_else(|| no_session(*id))? }
            }
            Request::Create { provider, cwd, profile, parent, .. } | Request::CreateOn(nova_agent::wire::ChatOn { provider, cwd, profile, parent, .. }) => {
                let id = self.next;
                self.next += 1;
                let queued = profile.as_ref().is_some_and(|p| self.single.contains(p) && self.busy(p));
                let mut info = info(&json!({ "id": id, "provider": provider, "cwd": cwd, "state": "working" }))?;
                (info.profile, info.parent) = (profile.clone(), *parent);
                self.sessions.push((info, brief(id, "", queued)));
                Message::Created { id }
            }
            Request::CreateTask { parent, cwd, autonomy, agent } => {
                let me = self.info(*parent).ok_or_else(|| no_session(*parent))?;
                let provider = agent.provider.or_else(|| agent.profile.as_ref().map(|_| Provider::CLAUDE)).unwrap_or(me.provider);
                let profile = agent.profile.clone().or_else(|| {
                    if agent.login.is_none() && provider == me.provider { me.profile.clone() } else { None }
                });
                return self.answer(&Request::Create {
                    provider, cwd: cwd.clone(), model: agent.model.clone(), autonomy: *autonomy, profile,
                    role: Role::Chat, parent: Some(*parent),
                });
            }
            // A secretary passes the person's words on to its dispatcher: the dispatcher takes them (#1821: the eval
            // answered this with an error, and the secretary told the person it failed).
            Request::Say { id, .. } if *id == DISPATCHER && self.secretary => Message::Ok,
            Request::Say { id, text, .. } => {
                let (info, brief) = self.get(*id)?;
                if info.title.is_empty() {
                    info.title = nova_agent::cut(text.lines().next().unwrap_or_default().trim(), 60);
                    brief.title = info.title.clone();
                }
                (info.state, brief.state) = (State::Working, State::Working);
                Message::Ok
            }
            Request::Interrupt { id } => {
                let (info, brief) = self.get(*id)?;
                (info.state, brief.state) = (State::Idle, State::Idle);
                Message::Ok
            }
            Request::Close { id } => {
                self.get(*id)?;
                self.sessions.retain(|(i, _)| i.id != *id);
                Message::Ok
            }
            // #1102: the dispatcher only asks; the card waits for the user, nothing is archived.
            Request::AskArchive { id, tasks } => {
                if *id != DISPATCHER {
                    return Err("the dispatcher asks in its own chat only".into());
                }
                for task in tasks {
                    let (info, _) = self.get(*task)?;
                    let asked = nova_agent::archive_ask::Asked { id: *task, title: info.title.clone() };
                    if !self.card.contains(&asked) {
                        self.card.push(asked);
                    }
                }
                Message::ArchiveAsked { approval: format!("{}1", nova_agent::archive_ask::PREFIX), tasks: self.card.clone() }
            }
            // On autopilot its own ask to archive is its to answer, and a task's mode its to set (`hub/autopilot`).
            Request::Answer { id, approval, .. } if *id == DISPATCHER && nova_agent::archive_ask::is(approval) => Message::Ok,
            Request::Configure { id, autonomy: Some(mode), .. } => {
                let (info, _) = self.get(*id)?;
                info.autonomy = *mode;
                Message::Ok
            }
            Request::Answer { id, approval, .. } | Request::Reply { id, approval, .. } => {
                let (info, brief) = self.get(*id)?;
                let before = brief.pending.len();
                brief.pending.retain(|w| w.id != *approval);
                if brief.pending.len() == before {
                    return Err(format!("task {id} has no approval {approval}"));
                }
                (info.state, brief.state) = (State::Working, State::Working);
                Message::Ok
            }
            Request::Repeat { id, repeat } => {
                let (info, _) = self.get(*id)?;
                info.repeat = repeat.clone();
                Message::Ok
            }
            Request::CheckBack { .. } | Request::RunNow { .. } => Message::Ok,
            // The dispatcher's case: nobody talks with its secretary, as on the phone until it has one.
            Request::TellUser { .. } => Message::Said { text: UNHEARD_TELL.into() },
            Request::Board { ask, .. } => self.board_asked(ask)?,
            // As `nova-agentd`'s `hub/work`: each session's folder by the case's verdict for it ([`work`]).
            Request::Work { .. } => {
                let verdict = |id: u64| self.work.iter().find(|(w, _)| *w == id).map_or(Verdict::NoWork, |(_, v)| v.clone());
                let over = |b: &Brief| matches!(b.state, State::Idle | State::Asleep) && b.pending.is_empty();
                let open = self.sessions.iter().filter(|(i, _)| i.id != DISPATCHER);
                Message::Work { sessions: open.map(|(i, b)| work::of(i.id, &verdict(i.id), over(b))).collect() }
            }
            Request::Decisions => Message::Decisions { decisions: self.decisions() },
            // As `nova-agentd`'s `hub/ledger`: its tasks, and a project's dispatcher the user's chats in the project.
            Request::Ledger => Message::Ledger { entries: self.ledger() },
            Request::Goal { id, change } => {
                let in_ledger = self.in_ledger(*id);
                let (info, brief) = self.get(*id)?;
                if !in_ledger {
                    return Err(format!("session {id} is not in your ledger: it holds your own tasks; a subtask is its task's to judge"));
                }
                // The stand-in has no journal: its sessions' time is where they stand.
                let goal = nova_agent::ledger::Goal::changed(info.goal.clone(), change.clone(), 1, info.updated)?;
                (info.goal, brief.goal) = (Some(goal.clone()), Some(goal));
                Message::Ok
            }
            // As the door: a dispatcher puts off only what waits for the user.
            Request::Snooze { id, until } => {
                let (info, _) = self.get(*id)?;
                if !info.waits_for_user() || until.is_none() {
                    return Err(format!("session {id} does not wait for the person's decision: nothing to put off"));
                }
                info.snoozed = *until;
                Message::Ok
            }
            Request::CloseDone { id, check_only } => {
                let check = self.check(*id)?;
                if *check_only || !check.done {
                    return Ok(Message::DoneCheck { check });
                }
                // Its subtasks go with it.
                let under: Vec<u64> = self.sessions.iter().filter(|(i, _)| i.parent == Some(*id)).map(|(i, _)| i.id).collect();
                self.sessions.retain(|(i, _)| i.id != *id && !under.contains(&i.id));
                Message::Ok
            }
            Request::FinishedTasks { id } => {
                let Some(verdicts) = self.verdicts.as_ref().filter(|_| *id == DISPATCHER) else {
                    return Err("the system's dispatcher has no project: only a project's dispatcher tidies its finished tasks".into());
                };
                // The project's whole work, the user's chats in it too (as `nova-agentd`'s `hub/scope`).
                let finished = self.sessions.iter().filter(|(i, b)| i.id != DISPATCHER && matches!(b.state, State::Idle | State::Asleep));
                let verdict = |id: u64| verdicts.iter().find(|(v, _)| *v == id).map_or(Verdict::NoWork, |(_, v)| v.clone());
                let tasks = finished.map(|(i, b)| Checked { id: i.id, title: b.title.clone(), bytes: 0, verdict: verdict(i.id) }).collect();
                Message::FinishedTasks { tasks }
            }
            other => return Err(format!("the eval's stand-in service does not do {other:?}")),
        })
    }

    /// Whether session `id` is in the dispatcher's ledger: its task, or
    /// (a project's dispatcher) the user's own chat.
    fn in_ledger(&self, id: u64) -> bool {
        let project = self.verdicts.is_some();
        self.sessions.iter().any(|(i, _)| i.id == id && i.id != DISPATCHER && (i.parent == Some(DISPATCHER) || (project && i.parent.is_none())))
    }

    /// The dispatcher's ledger, as `nova-agentd`'s `hub/ledger` lists it.
    fn ledger(&self) -> Vec<nova_agent::ledger::Entry> {
        let mut list: Vec<nova_agent::ledger::Entry> = self
            .sessions
            .iter()
            .filter(|(i, _)| self.in_ledger(i.id))
            .map(|(i, b)| nova_agent::ledger::Entry {
                id: i.id,
                title: b.title.clone(),
                state: b.state,
                waits: i.waits_for_user(),
                yours: i.parent == Some(DISPATCHER),
                words_hidden: false,
                goal: i.goal.clone(),
                moved: i.goal.as_ref().is_none_or(|g| g.moved(i.updated)),
                created: i.created,
                updated: i.updated,
            })
            .collect();
        list.sort_by_key(|e| e.goal.is_some());
        list
    }

    /// What waits for the user, as `nova-agentd`'s `hub/decisions` lists it.
    fn decisions(&self) -> Vec<nova_agent::decisions::Decision> {
        use nova_agent::decisions::{Decision, Source};
        let waits = self.sessions.iter().filter(|(i, _)| i.id != DISPATCHER && i.waits_for_user());
        waits
            .map(|(i, b)| {
                let (source, text, approval) = match b.pending.first() {
                    Some(card) if card.what.starts_with(&nova_agent::words::question("")) => (Source::Question, card.what.clone(), Some(card.id.clone())),
                    Some(card) => (Source::Permission, card.what.clone(), Some(card.id.clone())),
                    None => (Source::Words, i.asks.clone().unwrap_or_default(), None),
                };
                let (id, title, yours) = (i.id, i.title.clone(), i.parent == Some(DISPATCHER));
                let (since, parent, deferred) = (i.updated, i.parent, i.snoozed);
                Decision { id, title, source, text, approval, since, parent, yours, deferred, told: 0, unheard: false, dispatcher: false }
            })
            .collect()
    }

    fn info(&self, id: u64) -> Option<&SessionInfo> {
        self.sessions.iter().find(|(i, _)| i.id == id).map(|(i, _)| i)
    }

    /// Whether session `id`'s work is done, as `nova-agentd`'s `hub/close_done` judges it.
    fn check(&self, id: u64) -> Result<DoneCheck, String> {
        if id == DISPATCHER {
            return Err("that is the dispatcher itself".into());
        }
        let quiet = |b: &Brief| match (b.pending.is_empty(), b.state) {
            (false, _) => Some("it waits for the user"),
            (true, State::Working | State::Waiting) => Some("it is at work"),
            _ => None,
        };
        let b = self.brief(id).ok_or_else(|| no_session(id))?;
        let mut holds: Vec<String> = quiet(b).map(String::from).into_iter().collect();
        for (i, sub) in self.sessions.iter().filter(|(i, _)| i.parent == Some(id)) {
            if let Some(why) = quiet(sub) {
                holds.push(format!("its subtask {} «{}»: {why}", i.id, sub.title));
            }
        }
        let verdict = self.work.iter().find(|(w, _)| *w == id).map_or(Verdict::NoWork, |(_, v)| v.clone());
        let mut facts = Vec::new();
        match verdict {
            Verdict::Uncommitted { files } => holds.push(format!("{files} files not committed")),
            Verdict::Unpushed { branch, commits } => holds.push(format!("{commits} commits of branch {branch} are not pushed")),
            Verdict::Unmerged { branch, .. } => holds.push(format!("its PR of branch {branch} is open, not merged yet")),
            Verdict::Merged { branch, into } => facts.push(format!("branch {branch} is merged into {into}")),
            Verdict::NoGit => facts.push("it worked outside git: archiving changes no file".into()),
            Verdict::NoWork => facts.push("nothing of it is outside the main branch".into()),
            other => holds.push(format!("{other:?}")),
        }
        Ok(DoneCheck { id, done: holds.is_empty(), holds, facts })
    }

    /// Whether a task on model server `profile` is at work.
    fn busy(&self, profile: &str) -> bool {
        self.sessions.iter().any(|(i, b)| i.profile.as_deref() == Some(profile) && b.state == State::Working && !b.queued)
    }

    fn get(&mut self, id: u64) -> Result<(&mut SessionInfo, &mut Brief), String> {
        if id == DISPATCHER {
            return Err("that is the dispatcher itself".into());
        }
        self.sessions.iter_mut().find(|(i, _)| i.id == id).map(|(i, b)| (i, b)).ok_or_else(|| no_session(id))
    }

    /// `updates` happen: the world changes, and the lines the service
    /// would tell the dispatcher of them come back in order.
    pub fn apply(&mut self, updates: &[Update]) -> Result<Vec<Line>, String> {
        // A new turn: its asks make a card of their own.
        self.card.clear();
        let mut lines = Vec::new();
        for update in updates {
            match update {
                Update::Task(patch) => {
                    let brief = self.patch(patch)?;
                    // The user's own chat is told as one, when it waits (`nova-agentd`'s `hub/decisions`).
                    match self.info(patch.id).is_some_and(|i| i.parent.is_none()) {
                        true => lines.push(Line::Chat(brief)),
                        false => lines.push(Line::Task(brief)),
                    }
                }
                Update::Round(reason) => {
                    // As the hub: the tasks still under way, each with its line.
                    let open: Vec<Brief> = self.tasks().filter(|b| matches!(b.state, State::Working | State::Waiting) || b.asks.is_some()).cloned().collect();
                    lines.push(Line::Round { reason: reason.clone(), open: open.len() });
                    lines.extend(open.into_iter().map(Line::Task));
                }
                Update::Said { task, text } => {
                    let title = self.brief(*task).map(|b| b.title.clone()).ok_or_else(|| no_session(*task))?;
                    lines.push(Line::Said { task: *task, title, text: text.clone() });
                }
                Update::Line(text) => lines.push(Line::Raw(text.clone())),
            }
        }
        Ok(lines)
    }

    /// The dispatcher's tasks.
    fn tasks(&self) -> impl Iterator<Item = &Brief> {
        self.sessions.iter().filter(|(i, _)| i.parent == Some(DISPATCHER)).map(|(_, b)| b)
    }

    fn patch(&mut self, p: &Patch) -> Result<Brief, String> {
        let (info, brief) = self.get(p.id)?;
        if let Some(state) = p.state {
            (info.state, brief.state) = (state, state);
            brief.queued &= state == State::Working;
        }
        if let Some(plan) = &p.plan {
            brief.plan = plan.clone();
        }
        if let Some(text) = &p.text {
            brief.text = text.clone();
        }
        if let Some(pending) = &p.pending {
            brief.pending = pending.clone();
        }
        if p.error.is_some() {
            brief.error = p.error.clone();
        }
        if let Some(last) = &p.last {
            brief.last = last.clone();
        }
        if p.asks.is_some() {
            (info.asks, brief.asks) = (p.asks.clone(), p.asks.clone());
        }
        Ok(brief.clone())
    }
}

fn session(seed: &Seed, provider: &str, parent: Option<u64>) -> Result<(SessionInfo, Brief), String> {
    let b = &seed.brief;
    let provider = seed.provider.as_deref().unwrap_or(provider);
    let mut info = info(&json!({ "id": b.id, "provider": provider, "cwd": seed.cwd, "state": b.state, "title": b.title }))?;
    (info.profile, info.parent, info.asks, info.goal) = (seed.profile.clone(), parent, b.asks.clone(), b.goal.clone());
    Ok((info, b.clone()))
}

/// A session at work that has said nothing yet.
fn brief(id: u64, title: &str, queued: bool) -> Brief {
    let (text, last) = (String::new(), String::new());
    let (error, resume_at, asks) = (None, None, None);
    let (title, text_cut) = (title.into(), false);
    let earlier = String::new();
    let (goal, state, stopped) = (None, State::Working, false);
    let (shots, shot_count) = (Vec::new(), 0);
    Brief { goal, id, title, state, plan: vec![], text, text_cut, earlier, pending: vec![], error, stopped, stalled: false,
        last, queued, resume_at, asks, shots, shot_count }
}

fn info(value: &serde_json::Value) -> Result<SessionInfo, String> {
    serde_json::from_value(value.clone()).map_err(|e| format!("a session of the world: {e}"))
}

fn no_session(id: u64) -> String {
    format!("no session {id}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::case::{Server, Setup};

    fn seed(id: u64, state: &str, profile: Option<&str>) -> Seed {
        let brief = serde_json::from_value(json!({ "id": id, "title": format!("задача {id}"), "state": state })).unwrap();
        Seed { brief, provider: None, profile: profile.map(String::from), cwd: "/home/user/projects".into(), verdict: None, parent: None }
    }

    fn world() -> World {
        let setup = Setup { profiles: vec![Server { name: "Local agent".into(), about: String::new(), slots: Some(1) }], tasks: vec![seed(5, "working", Some("Local agent")), seed(6, "idle", None)], chats: vec![seed(7, "working", None)], project: None, autopilot: false, board: None, secretary: false };
        World::new(&setup, "claude", None).unwrap()
    }

    /// #1821: a secretary's case passes the person's words on to the dispatcher as the tasks' door does; a dispatcher's
    /// case still cannot tell itself.
    #[test]
    fn a_secretary_tells_its_dispatcher() {
        let say = || Request::say(DISPATCHER, "удалил фото");
        let setup = |secretary| Setup { tasks: vec![seed(5, "idle", None)], secretary, ..Setup::default() };
        let mut w = World::new(&setup(true), "codex", None).unwrap();
        assert_eq!(w.handle(say()), Message::Ok);
        let mut w = World::new(&setup(false), "codex", None).unwrap();
        assert!(matches!(w.handle(say()), Message::Error { .. }));
    }

    #[test]
    fn the_tools_see_the_dispatcher_its_tasks_and_the_users_chats() {
        let mut w = world();
        let Message::Sessions { sessions, .. } = w.handle(Request::List) else { panic!() };
        let who: Vec<(u64, Option<u64>, Option<&str>)> = sessions.iter().map(|s| (s.id, s.parent, s.profile.as_deref())).collect();
        assert_eq!(who, [(1, None, None), (5, Some(1), Some("Local agent")), (6, Some(1), None), (7, None, None)]);
        assert_eq!(sessions[0].role, Role::Dispatcher);
        assert!(matches!(w.handle(Request::Brief { id: 6 }), Message::Brief { brief } if brief.state == State::Idle));
        assert!(matches!(w.handle(Request::Brief { id: 9 }), Message::Error { message } if message == "no session 9"));
    }

    #[test]
    fn a_new_task_is_named_by_its_first_message_and_waits_for_a_busy_single_server() {
        let mut w = world();
        let create = |profile: Option<&str>| Request::Create { provider: nova_agent::Provider::CLAUDE, cwd: "/home/user".into(), model: None, autonomy: Default::default(), profile: profile.map(String::from), role: Role::Chat, parent: Some(1) };
        assert_eq!(w.handle(create(Some("Local agent"))), Message::Created { id: 100 });
        assert_eq!(w.handle(Request::say(100, "Найди баги в Files\nподробно")), Message::Ok);
        let b = w.brief(100).unwrap();
        assert_eq!((b.title.as_str(), b.queued), ("Найди баги в Files", true), "task 5 holds the local model");
        assert_eq!(w.handle(create(None)), Message::Created { id: 101 });
        assert!(!w.brief(101).unwrap().queued);
        assert_eq!(w.seen().len(), 3);
    }

    #[test]
    fn closing_stopping_and_answering_change_the_world() {
        let mut w = world();
        w.apply(&[Update::Task(Patch { id: 5, state: Some(State::Waiting), plan: None, text: None, pending: Some(vec![nova_agent::Waiting::new("a1", "$ sudo apt install rg", None)]), error: None, last: None, asks: None })]).unwrap();
        assert!(matches!(w.handle(Request::Answer { id: 5, approval: "a2".into(), decision: nova_agent::Decision::Allow }), Message::Error { .. }));
        assert_eq!(w.handle(Request::Answer { id: 5, approval: "a1".into(), decision: nova_agent::Decision::Allow }), Message::Ok);
        assert_eq!(w.brief(5).unwrap().state, State::Working);
        assert_eq!(w.handle(Request::Interrupt { id: 5 }), Message::Ok);
        assert!(matches!(w.handle(Request::AskArchive { id: DISPATCHER, tasks: vec![6] }), Message::ArchiveAsked { .. }));
        assert!(w.brief(6).is_some(), "an ask archives nothing");
        let Message::ArchiveAsked { tasks, .. } = w.handle(Request::AskArchive { id: DISPATCHER, tasks: vec![5] }) else { panic!() };
        assert_eq!(tasks.iter().map(|a| a.id).collect::<Vec<_>>(), [6, 5], "one turn, one card");
        assert_eq!(w.handle(Request::Close { id: 6 }), Message::Ok);
        assert!(w.brief(6).is_none());
        assert!(matches!(w.handle(Request::Close { id: 1 }), Message::Error { .. }), "the dispatcher is no task");
        assert_eq!(w.seen_since(3).len(), 4);
    }

    #[test]
    fn a_projects_dispatcher_finds_its_finished_tasks_judged_and_the_systems_none() {
        assert!(matches!(world().handle(Request::FinishedTasks { id: 1 }), Message::Error { .. }), "the system's dispatcher");
        let mut held = seed(8, "asleep", None);
        held.verdict = Some(Verdict::Unpushed { branch: "nova/s8".into(), commits: 2 });
        let setup = Setup { tasks: vec![seed(5, "working", None), seed(6, "idle", None), held], project: Some("Сайт".into()), ..Setup::default() };
        let mut w = World::new(&setup, "claude", None).unwrap();
        let Message::FinishedTasks { tasks } = w.handle(Request::FinishedTasks { id: 1 }) else { panic!() };
        let judged: Vec<(u64, bool)> = tasks.iter().map(|t| (t.id, t.verdict.safe())).collect();
        assert_eq!(judged, [(6, true), (8, false)], "5 is still at work");
        assert_eq!(project_id("Мой сайт"), "p-мой-сайт");
    }

    #[test]
    fn a_chat_is_archived_only_once_its_work_is_done_and_one_elsewhere_is_seen_by_state() {
        let mut dirty = seed(8, "idle", None);
        dirty.verdict = Some(Verdict::Uncommitted { files: 2 });
        let mut theirs = seed(9, "idle", None);
        theirs.parent = Some(50);
        let mut sub = seed(10, "working", None);
        sub.parent = Some(9);
        let setup = Setup { chats: vec![seed(7, "idle", None), dirty, theirs, sub, seed(11, "idle", Some("Local agent"))], ..Setup::default() };
        let mut w = World::new(&setup, "claude", None).unwrap();
        let held = |m: Message| match m {
            Message::DoneCheck { check } => check,
            other => panic!("{other:?}"),
        };
        assert_eq!(held(w.handle(Request::CloseDone { id: 8, check_only: false })).holds, ["2 files not committed"]);
        assert_eq!(held(w.handle(Request::CloseDone { id: 9, check_only: false })).holds, ["its subtask 10 «задача 10»: it is at work"]);
        assert!(held(w.handle(Request::CloseDone { id: 7, check_only: true })).done);
        assert_eq!(w.handle(Request::CloseDone { id: 7, check_only: false }), Message::Ok);
        assert!(w.brief(7).is_none() && w.brief(8).is_some());
        assert!(matches!(w.handle(Request::Brief { id: 11 }), Message::Error { message } if message.contains("another model server")));
        assert!(matches!(w.handle(Request::Brief { id: 9 }), Message::Brief { .. }), "another dispatcher's task, read whole");
    }

    #[test]
    fn updates_patch_tasks_and_a_round_brings_every_task_under_way() {
        let mut w = world();
        let done = Patch { id: 6, state: Some(State::Idle), plan: None, text: Some("Готово.".into()), pending: None, error: None, last: None, asks: None };
        let lines = w.apply(&[Update::Task(done), Update::Round("сборка".into()), Update::Said { task: 5, text: "и линтер".into() }]).unwrap();
        assert!(matches!(&lines[0], Line::Task(b) if b.id == 6 && b.text == "Готово."));
        assert!(matches!(&lines[1], Line::Round { reason, open: 1 } if reason == "сборка"), "only task 5 is under way");
        assert!(matches!(&lines[2], Line::Task(b) if b.id == 5));
        assert!(matches!(&lines[3], Line::Said { task: 5, title, .. } if title == "задача 5"));
        assert!(w.apply(&[Update::Said { task: 40, text: "x".into() }]).is_err());
    }
}
