// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the dispatcher may ask by its own door ([`Door::Dispatcher`]):
//! what its tools (`nova-dispatch`) need, on its own tasks and, for a
//! project's dispatcher, on the rest of its project's work. Its agent is a
//! Claude Code or Codex session like any other, so whatever its tools may
//! do, its own commands could do too: it must never answer its own
//! approvals, free itself or its tasks (autonomy), or reach sessions
//! outside its reach. Every request is named: a new one is decided here
//! before it builds.
//!
//! It archives by a card in its own chat ([`Request::AskArchive`],
//! `hub/archive_ask`) that it answers itself, never another chat's card,
//! and never closes (#1102; since 2026-11-20 the user is not asked).
//!
//! Its reach ([`Seen`]): its tasks and their subtasks whole. A project's
//! dispatcher also reads, tells and asks to archive (when nothing of it is under
//! way) every other session of its project — the user's chats there, their
//! subtasks, chats working in its folders ([`super::scope`]) — and sees
//! nothing of another project's. The system's dispatcher, the voice the
//! user talks to instead of looking at the sidebar, reads every other chat
//! and task (the user's chats, other dispatchers' tasks, their subtasks)
//! as it reads its own, and archives one only once its work is done
//! (`CloseDone`, [`super::close_done`]); telling, answering and stopping
//! them stay the user's. A chat on another model server than the
//! dispatcher's is seen by its state only, by any dispatcher: its words
//! stay there ([`seen_by`]).
//!
//! The dispatcher is a session of its role ([`Role::Dispatcher`]), not
//! whoever the client says it is: the door is bound into dispatchers'
//! cages alone. With several (the system's and one per project) the one
//! asking is the one whose CLI the caller descends from, as the kernel
//! says ([`crate::server::Client::chain`]); with one, it is that one.

use super::Hub;
use crate::{doors::Door, server::Client};
use nova_agent::board::view::Ask;
use nova_agent::{
    wire::{Request, Role, SessionInfo},
    Autonomy,
};

/// Said before the reason a request by the dispatcher's door is refused.
pub const REFUSED: &str = "not by the dispatcher's door";

/// What the door needs to know of the sessions.
pub trait Seen {
    /// The session above `id` (`Some(None)`: none); `None`: no such session.
    fn parent_of(&self, id: u64) -> Option<Option<u64>>;
    /// Session `id` when it is in the asking dispatcher's reach besides its
    /// tasks: of its project, for a project's dispatcher; any chat or task
    /// but a dispatcher and a chat's voice, for the system's. `None`: out of
    /// its reach, or the dispatcher itself.
    fn theirs(&self, id: u64) -> Option<Theirs>;
    /// Whether the asking dispatcher is the one that looks after session
    /// `id` ([`Hub::overseer`]): another dispatcher's task, or a chat of a
    /// project that has a dispatcher of its own, is not the system's to
    /// decide for on autopilot ([`super::autopilot`]).
    fn overseen(&self, id: u64) -> bool {
        let _ = id;
        true
    }
}

/// A session of a project's dispatcher's project.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Theirs {
    /// It runs on another model server than the dispatcher: its words stay
    /// there, as [`seen_by`] keeps its title.
    pub elsewhere: bool,
    /// Why archiving it now — with all under it — would cut work short or
    /// take it from under the user ([`Hub::not_to_archive`]); `None`: it may go.
    pub busy: Option<String>,
    /// It is of the asking dispatcher's project, which tells it; `false`:
    /// the system's dispatcher, which reads it and archives it only once
    /// its work is done (`CloseDone`).
    pub project: bool,
}

/// Why the dispatcher (`me`: its id and the autonomy the user gave its
/// tasks) may not ask `req`, or `None` when it may.
pub fn refusal(req: &Request, me: Option<(u64, Autonomy)>, seen: &impl Seen) -> Option<String> {
    use Request as R;
    let Some((me, autonomy)) = me else { return Some("there is no dispatcher".into()) };
    // Its task, or a subtask of one at any depth (`docs/system-brain/subtasks.md`).
    let task = |id: u64| {
        let mut at = id;
        for _ in 0..8 {
            match seen.parent_of(at) {
                None => return Some(format!("no session {id}")),
                Some(Some(parent)) if parent == me => return None,
                Some(Some(parent)) => at = parent,
                Some(None) => break,
            }
        }
        Some(format!("session {id} is not the dispatcher's task"))
    };
    // The rest of its project's work: read (where the words may go), told, asked to archive when nothing of it — nor under it — is under way.
    let theirs = |id: u64| seen.theirs(id).filter(|_| id != me);
    let read = |id: u64| {
        task(id).and_then(|why| match theirs(id) {
            Some(t) if t.elsewhere => Some(format!("session {id} runs on another model server: its words stay there")),
            Some(_) => None,
            None => Some(why),
        })
    };
    let tell = |id: u64| {
        task(id).and_then(|why| match theirs(id) {
            Some(t) if t.project => None,
            Some(_) => Some(format!("session {id} is the user's: the dispatcher reads it and archives it once its work is done (close_chat)")),
            None => Some(why),
        })
    };
    let archive = |id: u64| {
        task(id).and_then(|why| match theirs(id) {
            Some(t) => t.busy.map(|busy| format!("session {id} is the user's work in the project and not to archive now ({busy}): that is the user's call")),
            None => Some(why),
        })
    };
    // Archived once checked done ([`super::close_done`]): its task, or what else it reaches.
    let archive_done = |id: u64| task(id).filter(|_| theirs(id).is_none());
    // Answering, stopping and its schedule stay the user's.
    let own = |id: u64| {
        task(id).map(|why| match theirs(id) {
            Some(t) if t.project => {
                format!("session {id} is the user's work in the project: the dispatcher reads, tells and asks to archive it, the rest is the user's")
            }
            Some(_) => format!("session {id} is the user's: the dispatcher reads it and archives it once its work is done, the rest is the user's"),
            None => why,
        })
    };
    let task_refusal = |parent, role, wanted| {
        if role != Role::Chat || parent != Some(me) {
            Some("the dispatcher starts its own tasks only".into())
        } else if freer(wanted, autonomy) {
            Some("a task's autonomy is the user's choice: the dispatcher's own".into())
        } else {
            None
        }
    };
    match req {
        // Seeing: the list (cut to its reach, [`Hub::list_for`]) and briefs.
        R::List | R::TurnInput { .. } => None,
        R::Brief { id } => read(*id),
        // Where its project's work stands; the hub tells its own project's only (`hub/work`).
        R::Work { .. } => None,
        // Its tasks: started under it, with the autonomy the user chose for them.
        R::Create { role, parent, autonomy: wanted, .. } => task_refusal(*parent, *role, *wanted),
        R::CreateOn(_) => Some("an explicit chat executor is chosen by the user".into()),
        R::CreateTask { parent, autonomy: wanted, .. } => task_refusal(Some(*parent), Role::Chat, *wanted),
        R::Say { id, attachments, .. } => {
            if attachments.is_empty() {
                tell(*id)
            } else {
                Some("files are given by the user".into())
            }
        }
        // Answering a task's approval is the user's word passed on (its tool
        // asks the user first); its own approvals are never its to answer.
        // A command out of the cage is not passed on: «ask the user first»
        // is words in a tool's description, and a dispatcher that skipped
        // them would let its own task out. The user allows it in the
        // window; refusing is anyone's.
        R::Answer { id, approval, decision } if approval.starts_with(super::host::PREFIX) && *decision != nova_agent::Decision::Deny => {
            own(*id).or_else(|| Some("a command out of the sandbox is allowed by the user, in the chat's window".into()))
        }
        // Archiving goes by a card in the dispatcher's chat (#1102), which it
        // answers itself (`hub/archive_ask`): a record of what it archived.
        // What it may ask about is what it could archive.
        R::CloseDone { id, .. } => archive_done(*id),
        R::Close { .. } | R::CloseTree { .. } => Some("archive by close_task: it puts the tasks on a card in your chat and answers it".into()),
        R::AskArchive { id, tasks } => {
            if *id != me {
                Some("the dispatcher asks in its own chat only".into())
            } else {
                tasks.iter().find_map(|t| archive(*t))
            }
        }
        // A spoken answer is the user's own voice, heard by their window (`hub/voiced`).
        R::AnswerSaid { .. } | R::Asked { .. } => Some("a spoken answer is the user's own".into()),
        // Its own ask to archive is its own to answer, autopilot or not (the person's rule of 2026-11-20).
        R::Answer { id, approval, .. } if nova_agent::archive_ask::is(approval) => {
            (*id != me).then(|| "a dispatcher answers the asks to archive in its own chat only".into())
        }
        R::Answer { id, .. } | R::Reply { id, .. } | R::Interrupt { id } | R::StopJob { id, .. } | R::CancelResume { id } => own(*id),
        // When it looks at its tasks again is its own call; resting is the user's.
        R::CheckBack { id, .. } => (*id != me).then(|| "the dispatcher asks rounds of its own only".into()),
        R::SettleItem { id, .. } => (*id != me).then(|| "the dispatcher settles its own scribe's items only".into()),
        // What it tells the person goes to its own secretary ([`super::secretary`]).
        R::TellUser { id, .. } => (*id != me).then(|| "a dispatcher tells the person through its own secretary only".into()),
        // A project's dispatcher looks whether its project's finished work
        // may go (`hub/finished_tasks`); it closes the safe ones by `Close`.
        R::FinishedTasks { id } => (*id != me).then(|| "the dispatcher looks at its own tasks only".into()),
        R::ProjectSummary { dispatcher, .. } | R::ProjectEvidence { dispatcher, .. } =>
            (*dispatcher != me).then(|| "the dispatcher reads its own project's summary only".into()),
        R::Rest { .. } => Some("whether the dispatcher rests is the user's choice".into()),
        // Never its own to turn, on autopilot or off ([`super::autopilot`]).
        R::Autopilot { .. } => Some("the autopilot is the user's alone to turn, in the Помощник's window".into()),
        // The user's desktop, to its own tasks; the hub checks the consent and the autopilot ([`super::user_desk`]).
        R::UserDesk { act: nova_agent::user_desk::Act::Grant { task: id, .. } | nova_agent::user_desk::Act::Revoke { task: id } } => task(*id),
        R::UserDesk { act } => super::user_desk::dispatcher_refusal(act).map(String::from),
        // Talking by voice is the user's window's.
        R::Talk { .. } | R::QuickSaid { .. } | R::Unheard { .. } => Some("talking by voice is the user's window's".into()),
        R::Rename { .. } => Some("a chat's name is the user's to give".into()),
        R::Routines => Some("routines are the user's to set".into()),
        // Its tasks repeat when the user asks it to: «ищи баги каждый час».
        R::Repeat { id, .. } | R::RunNow { id } => own(*id),
        // An event is GitHub's word, brought by the user's runner: an agent
        // that could say one would start the tasks waiting for it.
        R::Github { .. } => Some("GitHub's events come from GitHub".into()),
        // Each read asks the provider: the window asks when the user looks.
        R::RefreshLimits { .. } => Some("a subscription's limits are read by the user's window".into()),
        R::Rewind { .. } => Some("putting a session's files back is the user's choice".into()),
        R::Mcp { .. } => Some("a session's MCP servers are the user's to manage («Настроить»)".into()),
        R::Dispatcher { .. } => Some("the dispatcher's model and its tasks' autonomy are the user's choice".into()),
        // Who does its task — subscription, CLI, model, effort — is the
        // dispatcher's choice for its next turns (`start_task`, `move_task`);
        // its autonomy and a model server of the user's (a local model) stay
        // the user's: a server goes by `Create`'s profile, which the hub checks
        // against the user's words (`hub/asked_server`).
        R::UseAccount { id, .. } | R::Effort { id, .. } => own(*id),
        R::Configure { id, autonomy: None, .. } => own(*id),
        R::UseAgent { id, profile: None, .. } => own(*id),
        R::Configure { .. } => Some("a task's autonomy is the user's choice".into()),
        R::UseProfile { .. } | R::UseAgent { .. } => Some("a model server of the user's is theirs to choose".into()),
        R::Projects | R::SaveProject { .. } | R::DeleteProject { .. } | R::JoinProject { .. } => Some("projects and their roles are the user's choice".into()),
        R::Subtask { .. } => Some("the dispatcher starts its own tasks, its tasks their subtasks".into()),
        R::CloseCheck { .. } => Some("«Проверить и закрыть» is the user's, in the chat's window".into()),
        R::Drain { .. } | R::Holding => Some("the service's restart is the user's and its installer's".into()),
        R::Attach { .. } | R::Detach { .. } | R::Watch | R::FollowSessions => Some("the dispatcher hears of its tasks by briefs and updates".into()),
        // Its tasks get worktrees by themselves; the CLIs' other sessions and
        // the worktrees closed sessions left are the user's.
        R::Isolate { .. } | R::Relocate { .. } | R::Resume { .. } | R::History | R::RemoveWorktree { .. } | R::Finished { .. } | R::ArchiveFinished { .. } => Some("worktrees and the CLIs' own sessions are the user's choice".into()),
        // What it could archive it may see in the archive and bring back
        // (a mistake undone): whose a closed session is shows once it is
        // read, so the hub cuts the list and checks the reopen (`hub/archive`).
        R::Archive | R::Reopen { .. } => None,
        R::Delete { .. } => Some("erasing for good is the user's".into()),
        R::Find { .. } => Some("searching the user's conversations is the user's".into()),
        R::Aside { .. } | R::Next { .. } | R::Summary { .. } | R::Companion { .. } => {
            Some("side questions, guesses, summaries and a chat's voice are the user's window's".into())
        }
        R::Queued { .. } | R::ResumeQueue { .. } => Some("a chat's queue is the user's".into()),
        // Putting off a decision that waits is the user's word passed on («позже»): the hub
        // lets it by only for a session that waits for them ([`super::decisions`]).
        R::Snooze { id, until: Some(_) } => read(*id),
        R::Snooze { .. } => Some("what is put away for later is the user's choice".into()),
        R::NotAQuestion { .. } => Some("that a question is none is the user's word, in their window".into()),
        // What waits for the user among what it reaches ([`Hub::list_for`]).
        R::Decisions => None,
        // Its ledger of work: the hub lists and lets it write only what is in it ([`super::ledger`]).
        R::Ledger => None,
        R::DispatcherSettings { .. } => None,
        R::Goal { id, .. } => read(*id),
        // Its own project's board: the hub finds which, and the system's dispatcher has none ([`super::board`]).
        R::Board { ask: Ask::Read | Ask::Plan(_) | Ask::Note(_) | Ask::Settle { .. }, .. } => None,
        // A work of the plan is started by its own task only.
        R::Board { ask: Ask::Start { id, .. }, .. } => own(*id),
        // Its own project's instructions only: the hub finds which ([`super::project_instructions`]).
        R::ProjectInstructions { .. } => None,
        // «Освободить место» leaves whatever holds work or is in use (`hub/reclaim`):
        // the dispatcher may look and clear what its tasks left.
        R::Reclaim { .. } => None,
        // Phone access opens this computer to a phone: switched on by the person in Настройки → Телефон only.
        R::PhoneAccess => Some("phone access is the user's own, from Настройки → Телефон".into()),
    }
}

/// Whether autonomy `a` lets an agent act more freely than `than`.
fn freer(a: Autonomy, than: Autonomy) -> bool {
    a.freedom() > than.freedom()
}

/// The sessions as dispatcher `me` sees them through its door.
struct View<'a> {
    hub: &'a Hub,
    me: &'a SessionInfo,
}

impl Seen for View<'_> {
    fn parent_of(&self, id: u64) -> Option<Option<u64>> {
        self.hub.sessions.get(&id).map(|s| s.info.parent)
    }

    fn theirs(&self, id: u64) -> Option<Theirs> {
        let slot = self.hub.sessions.get(&id)?;
        if id == self.me.id || matches!(slot.info.role, Role::Dispatcher | Role::Companion) {
            return None;
        }
        let project = match self.me.project.as_deref() {
            Some(project) if self.hub.project_of(&slot.info) != Some(project) => return None,
            Some(_) => true,
            None => false,
        };
        Some(Theirs { elsewhere: slot.info.profile != self.me.profile, busy: self.hub.not_to_archive(id), project })
    }

    fn overseen(&self, id: u64) -> bool {
        self.hub.overseer(id) == Some(self.me.id)
    }
}

impl Hub {
    /// Why `client` may not ask `req`, or `None` when it may.
    pub(super) fn door_refusal(&self, client: &Client, req: &Request) -> Option<String> {
        match client.door {
            Door::Full => None,
            Door::Task => self.task_door_refusal(client, req),
            Door::Dispatcher => {
                let me = self.asking_dispatcher(client).and_then(|id| self.sessions.get(&id)).map(|s| &s.info);
                let view = me.map(|me| View { hub: self, me });
                let me = me.map(|s| (s.id, s.autonomy));
                // On autopilot the user's own decisions about its work are its ([`super::autopilot`]).
                let lifted = |v: &View| v.me.autopilot && super::autopilot::lifts(req, v.me.id, v.me.autonomy, v);
                // Off, what a task asks the user is the user's alone to answer ([`super::autopilot`]).
                match &view {
                    Some(view) => refusal(req, me, view).filter(|_| !lifted(view)).or_else(|| self.users_answer_refusal(view.me, req)),
                    None => refusal(req, me, &Nobody),
                }
                .map(|why| format!("{REFUSED}: {why}"))
            }
        }
    }

    /// The dispatcher on autopilot that asks `req` by `client`, and whether
    /// only its autopilot lets the request by; `None`: no such dispatcher asks.
    pub(super) fn on_autopilot(&self, client: &Client, req: &Request) -> Option<(u64, bool)> {
        if client.door != Door::Dispatcher {
            return None;
        }
        let me = self.asking_dispatcher(client).and_then(|id| self.sessions.get(&id)).map(|s| &s.info).filter(|s| s.autopilot)?;
        Some((me.id, refusal(req, Some((me.id, me.autonomy)), &View { hub: self, me }).is_some()))
    }

    /// The dispatcher whose tools `client` is: the one whose agent the
    /// caller descends from, else the only one. `None` when there is none,
    /// or several and the caller descends from none of them.
    pub(super) fn asking_dispatcher(&self, client: &Client) -> Option<u64> {
        let dispatchers: Vec<&super::Slot> = self.sessions.values().filter(|s| s.info.role == Role::Dispatcher).collect();
        let by_chain = dispatchers.iter().find(|s| s.agent.as_ref().and_then(|a| a.pid()).is_some_and(|pid| client.chain.contains(&pid)));
        match (by_chain, dispatchers.as_slice()) {
            (Some(s), _) => Some(s.info.id),
            (None, [only]) => Some(only.info.id),
            _ => None,
        }
    }

    /// The sessions `client` sees: all; by the dispatcher's door the
    /// dispatcher asking and what it reaches — a project's every session of
    /// its project ([`super::scope`]) and nothing of another's, the
    /// system's every session as [`seen_by`] it.
    pub(super) fn list_for(&self, client: &Client) -> Vec<SessionInfo> {
        let list = self.list();
        match client.door {
            Door::Full => return list,
            Door::Task => return self.list_for_task(client),
            Door::Dispatcher => {}
        }
        let Some(me) = self.asking_dispatcher(client).and_then(|id| self.sessions.get(&id)).map(|s| s.info.clone()) else { return Vec::new() };
        if me.project.is_none() {
            return list.into_iter().filter_map(|i| seen_by(i, &me, false)).collect();
        }
        let view = View { hub: self, me: &me };
        list.into_iter()
            .filter(|i| i.id == me.id || view.theirs(i.id).is_some())
            .filter_map(|i| {
                let own = self.is_task_of(i.id, me.id);
                seen_by(i, &me, own)
            })
            .collect()
    }
}

/// No dispatcher asks: nothing is its.
struct Nobody;

impl Seen for Nobody {
    fn parent_of(&self, _: u64) -> Option<Option<u64>> {
        None
    }

    fn theirs(&self, _: u64) -> Option<Theirs> {
        None
    }
}

/// All chat words, including goals and acceptance history, share this boundary.
pub(super) fn words_allowed(info: &SessionInfo, me: &SessionInfo, own: bool) -> bool {
    info.id == me.id || own || info.parent == Some(me.id) || info.profile == me.profile
}

/// What dispatcher `me` sees of session `info` (`own`: its task or a
/// subtask of one): itself and its tasks whole; another dispatcher not at
/// all; another chat or task by its state, where and on what it runs and
/// when — its title only when it runs where the dispatcher does. The title
/// is the chat's own words: a chat on the user's own model server keeps
/// them there, and a dispatcher on the subscription would carry them to it.
pub fn seen_by(mut info: SessionInfo, me: &SessionInfo, own: bool) -> Option<SessionInfo> {
    if info.id == me.id || own || info.parent == Some(me.id) {
        return Some(info);
    }
    // Another dispatcher, and a chat's voice companion (part of talking in that chat).
    if matches!(info.role, Role::Dispatcher | Role::Companion) {
        return None;
    }
    if !words_allowed(&info, me, own) {
        info.title.clear();
        info.goal = None;
    }
    info.agent_session = None;
    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{Decision, Provider};

    #[test]
    fn the_dispatcher_sees_the_users_chats_without_words_from_another_server() {
        let at = |id: u64, role: Role, parent: Option<u64>, profile: Option<&str>| SessionInfo { goal: None, talk: false,
            remote: None,
            account: None,
            id,
            provider: Provider::CLAUDE,
            cwd: "/home/u/projects".into(),
            model: None,
            autonomy: Autonomy::Ask,
            effort: None,
            profile: profile.map(String::from),
            title: format!("чат {id}"),
            state: nova_agent::wire::State::Idle,
            agent_session: Some("cli".into()),
            created: 0,
            updated: 0,
            plan: None,
            role,
            parent, voice_of: None,
            project: None,
            rest: false,
            repeat: None,
            resume_at: None,
            queued: Vec::new(),
            queue_held: false, judging: 0,
            snoozed: None, person_at: None,
            legs: Vec::new(),
            handing: None, compaction: None, past_only: false, user_desk: None, asks: None, autopilot: false,
        };
        let me = at(1, Role::Dispatcher, None, None);
        let seen = |i| seen_by(i, &me, false).map(|s| (s.title, s.agent_session.is_some()));
        assert_eq!(seen(at(1, Role::Dispatcher, None, None)), Some(("чат 1".into(), true)), "itself");
        assert_eq!(seen(at(2, Role::Chat, Some(1), Some("Local agent"))), Some(("чат 2".into(), true)), "its task, wherever it runs");
        assert_eq!(seen(at(3, Role::Chat, None, None)), Some(("чат 3".into(), false)), "a chat on its subscription: by name");
        assert_eq!(seen(at(4, Role::Chat, None, Some("Local agent"))), Some((String::new(), false)), "a chat on the user's server: its words stay there");
        assert_eq!(seen(at(5, Role::Dispatcher, None, None)), None, "a project's dispatcher is not its business");
    }

    /// Sessions: 1 the dispatcher, 2 its task, 3 a chat of the user's, 4
    /// a subtask of 2, 5 a subtask of 3. For a project's dispatcher (`project`)
    /// 3 and 5 are of its project, 6 too but at work, 7 too but on another
    /// model server; 8 is another project's.
    struct Sessions {
        project: bool,
    }

    impl Seen for Sessions {
        fn parent_of(&self, id: u64) -> Option<Option<u64>> {
            match id {
                1 | 3 | 6 | 7 | 8 => Some(None),
                2 => Some(Some(1)),
                4 => Some(Some(2)),
                5 => Some(Some(3)),
                _ => None,
            }
        }

        fn theirs(&self, id: u64) -> Option<Theirs> {
            match id {
                _ if !self.project => None,
                2..=5 => Some(Theirs { project: true, ..Theirs::default() }),
                6 => Some(Theirs { busy: Some("it is at work".into()), project: true, ..Theirs::default() }),
                7 => Some(Theirs { elsewhere: true, project: true, ..Theirs::default() }),
                _ => None,
            }
        }
    }

    #[test]
    fn a_subtask_of_its_task_is_its_task_too() {
        let ask = Autonomy::Ask;
        assert_eq!(may(Request::Brief { id: 4 }, ask), Ok(()));
        assert_eq!(may(Request::Answer { id: 4, approval: "a".into(), decision: Decision::Allow }, ask), Ok(()), "after the user's word, as for its task");
        assert_eq!(may(Request::Interrupt { id: 4 }, ask), Ok(()));
        assert!(may(Request::Brief { id: 5 }, ask).is_err(), "a subtask of the user's chat is not");
        let sub = Request::Subtask { parent: 2, task: "x".into(), provider: None, profile: None, model: None, cwd: None, plan: false, key: None, closes: false };
        assert!(may(sub, ask).is_err(), "its tasks start their subtasks themselves");
    }

    #[test]
    fn a_projects_dispatcher_reads_tells_and_archives_its_projects_other_work() {
        let may = |req: Request| refusal(&req, Some((1, Autonomy::Ask)), &Sessions { project: true }).map_or(Ok(()), Err);
        for id in [3, 5] {
            assert_eq!(may(Request::Brief { id }), Ok(()), "the user's chat in the project and its subtask: {id}");
            assert_eq!(may(Request::say(id, "как дела?")), Ok(()));
            assert_eq!(may(Request::AskArchive { id: 1, tasks: vec![id] }), Ok(()), "quiet: it may ask the user to archive it");
            assert!(may(Request::Close { id }).is_err(), "never archived by its own hand (#1102)");
            for req in [Request::Answer { id, approval: "a".into(), decision: Decision::Allow }, Request::Interrupt { id }, Request::RunNow { id }] {
                assert!(may(req.clone()).unwrap_err().contains("the user's work in the project"), "{req:?}");
            }
            assert!(may(Request::UseAccount { id, account: Some(2) }).is_err());
        }
        assert!(may(Request::AskArchive { id: 1, tasks: vec![3, 6] }).unwrap_err().contains("at work"), "never from under the work");
        assert_eq!(may(Request::say(6, "x")), Ok(()));
        assert!(may(Request::Brief { id: 7 }).unwrap_err().contains("another model server"), "its words stay there");
        assert_eq!(may(Request::say(7, "x")), Ok(()), "words to the user's own server are fine");
        for req in [Request::Brief { id: 8 }, Request::say(8, "x"), Request::AskArchive { id: 1, tasks: vec![8] }] {
            assert!(may(req.clone()).is_err(), "another project's: {req:?}");
        }
        assert_eq!(may(Request::AskArchive { id: 1, tasks: vec![2] }), Ok(()), "its own task");
        assert!(may(Request::AskArchive { id: 2, tasks: vec![2] }).is_err(), "in its own chat only");
        let system = |req: Request| refusal(&req, Some((1, Autonomy::Ask)), &Sessions { project: false }).map_or(Ok(()), Err);
        for req in [Request::Brief { id: 3 }, Request::say(3, "x"), Request::AskArchive { id: 1, tasks: vec![3] }] {
            assert!(system(req.clone()).is_err(), "the system's dispatcher keeps to its tasks: {req:?}");
        }
    }

    /// The system's dispatcher (1) over [`Sessions`]: every other chat and
    /// task is in its reach — 6 at work, 7 on another model server.
    struct System;

    impl Seen for System {
        fn parent_of(&self, id: u64) -> Option<Option<u64>> {
            Sessions { project: false }.parent_of(id)
        }

        fn theirs(&self, id: u64) -> Option<Theirs> {
            match id {
                2 | 4 => None,
                3 | 5 | 8 => Some(Theirs::default()),
                6 => Some(Theirs { busy: Some("it is at work".into()), ..Theirs::default() }),
                7 => Some(Theirs { elsewhere: true, ..Theirs::default() }),
                _ => None,
            }
        }
    }

    #[test]
    fn the_systems_dispatcher_reads_every_chat_and_archives_one_only_once_checked_done() {
        let may = |req: Request| refusal(&req, Some((1, Autonomy::Auto)), &System).map_or(Ok(()), Err);
        for id in [3, 5, 6, 8] {
            assert_eq!(may(Request::Brief { id }), Ok(()), "the user's chat or another dispatcher's task, read as its own: {id}");
            assert_eq!(may(Request::CloseDone { id, check_only: false }), Ok(()), "archived once the hub finds it done: {id}");
            assert!(may(Request::Close { id }).is_err(), "never archived unchecked: {id}");
            for req in [Request::say(id, "x"), Request::Interrupt { id }, Request::Answer { id, approval: "a".into(), decision: Decision::Allow }, Request::RunNow { id }] {
                assert!(may(req.clone()).is_err(), "telling, stopping and answering stay the user's: {req:?}");
            }
        }
        assert!(may(Request::Brief { id: 7 }).unwrap_err().contains("another model server"), "its words stay there");
        assert_eq!(may(Request::CloseDone { id: 7, check_only: true }), Ok(()), "judged without its words");
        assert_eq!(may(Request::CloseDone { id: 2, check_only: false }), Ok(()), "its own task too");
        assert!(may(Request::Close { id: 2 }).is_err(), "its own task goes by the user's card (#1102)");
        assert!(may(Request::CloseDone { id: 1, check_only: false }).is_err(), "never itself");
        assert!(may(Request::CloseDone { id: 9, check_only: false }).is_err(), "no such session");
    }

    fn may(req: Request, autonomy: Autonomy) -> Result<(), String> {
        refusal(&req, Some((1, autonomy)), &Sessions { project: false }).map_or(Ok(()), Err)
    }

    fn create(autonomy: Autonomy, role: Role, parent: Option<u64>) -> Request {
        Request::Create { provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy, profile: None, role, parent }
    }

    #[test]
    fn what_the_tools_need_on_its_own_tasks() {
        let ask = Autonomy::Ask;
        assert_eq!(may(Request::List, ask), Ok(()));
        assert_eq!(may(Request::Brief { id: 2 }, ask), Ok(()));
        assert_eq!(may(create(ask, Role::Chat, Some(1)), ask), Ok(()));
        assert_eq!(may(create(Autonomy::Auto, Role::Chat, Some(1)), Autonomy::Auto), Ok(()));
        assert_eq!(may(Request::say(2, "и ещё линтер"), ask), Ok(()));
        assert_eq!(may(Request::Answer { id: 2, approval: "a".into(), decision: Decision::Allow }, ask), Ok(()));
        // A command out of the cage: only the user allows it, anyone refuses.
        for decision in [Decision::Allow, Decision::AllowSession] {
            assert!(may(Request::Answer { id: 2, approval: "host-7".into(), decision }, ask).is_err(), "{decision:?}");
        }
        assert_eq!(may(Request::Answer { id: 2, approval: "host-7".into(), decision: Decision::Deny }, ask), Ok(()));
        assert_eq!(may(Request::Interrupt { id: 2 }, ask), Ok(()));
        // #1102: it archives by a card in its own chat, which it answers itself (2026-11-20); never by a bare close.
        assert!(may(Request::Close { id: 2 }, ask).unwrap_err().contains("close_task"));
        assert_eq!(may(Request::AskArchive { id: 1, tasks: vec![2] }, ask), Ok(()));
        for decision in [Decision::Allow, Decision::AllowSession, Decision::Deny] {
            assert_eq!(may(Request::Answer { id: 1, approval: "archive-1".into(), decision }, ask), Ok(()), "its own card: {decision:?}");
            assert!(may(Request::Answer { id: 3, approval: "archive-1".into(), decision }, ask).is_err(), "another chat's: {decision:?}");
        }
        // Who does its task from its next turn is its choice: subscription, CLI, model, effort.
        assert_eq!(may(Request::UseAccount { id: 2, account: Some(2) }, ask), Ok(()));
        assert_eq!(may(Request::Effort { id: 2, effort: Some("high".into()) }, ask), Ok(()));
        assert_eq!(may(Request::Configure { id: 2, model: Some("sonnet".into()), autonomy: None }, ask), Ok(()));
        assert_eq!(may(Request::UseAgent { id: 2, provider: Provider::CODEX, profile: None, model: None, login: None }, ask), Ok(()));
        assert_eq!(may(Request::FinishedTasks { id: 1 }, ask), Ok(()), "its own finished tasks, to tidy its project");
        assert!(may(Request::FinishedTasks { id: 3 }, ask).is_err(), "not another dispatcher's");
    }

    #[test]
    fn never_on_itself_or_the_users_other_sessions() {
        let ask = Autonomy::Ask;
        for id in [1, 3, 9] {
            assert!(may(Request::Answer { id, approval: "a".into(), decision: Decision::Allow }, ask).is_err(), "answer {id}");
            for req in [Request::say(id, "x"), Request::Interrupt { id }, Request::Close { id }, Request::Brief { id }] {
                assert!(may(req.clone(), ask).is_err(), "{req:?}");
            }
        }
        assert!(may(Request::Configure { id: 2, model: None, autonomy: Some(Autonomy::Auto) }, ask).is_err(), "nor its tasks' autonomy");
        assert!(may(Request::Configure { id: 1, model: None, autonomy: None }, ask).is_err());
        for id in [1, 3] {
            assert!(may(Request::UseAccount { id, account: Some(2) }, ask).is_err(), "not its own or the user's chat's subscription");
            assert!(may(Request::Effort { id, effort: Some("max".into()) }, ask).is_err(), "nor their effort");
            assert!(may(Request::Configure { id, model: Some("opus".into()), autonomy: None }, ask).is_err(), "nor their model");
            assert!(may(Request::UseAgent { id, provider: Provider::CODEX, profile: None, model: None, login: None }, ask).is_err(), "nor their CLI");
        }
        // A model server (a local model) stays the user's to choose.
        assert!(may(Request::UseProfile { id: 2, profile: Some("Local agent".into()) }, ask).is_err());
        assert!(may(Request::UseAgent { id: 2, provider: Provider::CODEX, profile: Some("Gpt".into()), model: None, login: None }, ask).is_err());
        assert!(may(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }, ask).is_err());
        for req in [Request::Attach { id: 2, after: 0 }, Request::Detach { id: 2 }, Request::Watch] {
            assert!(may(req.clone(), ask).is_err(), "{req:?}: the tools do not need it");
        }
    }

    #[test]
    fn tasks_only_under_itself_and_no_freer_than_the_user_chose() {
        let ask = Autonomy::Ask;
        assert!(may(create(ask, Role::Chat, None), ask).is_err(), "a chat of nobody's");
        assert!(may(create(ask, Role::Chat, Some(3)), ask).is_err());
        assert!(may(create(ask, Role::Dispatcher, Some(1)), ask).is_err(), "no second dispatcher");
        assert!(may(create(Autonomy::Auto, Role::Chat, Some(1)), ask).is_err(), "Auto while the user chose Ask");
        let start = |parent, autonomy| Request::CreateTask { parent, autonomy, cwd: "/p".into(), agent: Default::default() };
        assert!(may(start(1, ask), ask).is_ok());
        assert!(may(start(3, ask), ask).is_err());
        assert!(may(start(1, Autonomy::Auto), ask).is_err());
        let files = Request::Say { id: 2, text: "x".into(), attachments: vec!["/home/u/.ssh/id_ed25519".into()], follow: Default::default(), aside: None, reaction: None, heard: false };
        assert!(may(files, ask).is_err(), "the service would copy any file the user can read");
    }

    #[test]
    fn its_projects_board_is_its_to_read_plan_and_note_and_a_work_starts_with_its_own_task() {
        let ask = Autonomy::Ask;
        let board = |ask: Ask| Request::Board { project: None, ask };
        for asked in [Ask::Read, Ask::Plan(Default::default()), Ask::Note(Default::default()), Ask::Settle { id: 1, why: "устарело".into(), kept: None }] {
            assert_eq!(may(board(asked.clone()), ask), Ok(()), "{asked:?}: which project's it is, the hub says");
        }
        assert_eq!(may(board(Ask::Start { item: "w1".into(), id: 2 }), ask), Ok(()));
        assert!(may(board(Ask::Start { item: "w1".into(), id: 3 }), ask).is_err(), "not a session it did not start");
        assert!(refusal(&board(Ask::Read), None, &Nobody).is_some());
    }

    #[test]
    fn without_a_dispatcher_nothing() {
        assert!(refusal(&Request::List, None, &Nobody).is_some());
    }
}
