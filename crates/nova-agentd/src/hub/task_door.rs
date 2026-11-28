// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a task may ask by its own door ([`Door::Task`],
//! `docs/system-brain/subtasks.md`): start subtasks under itself and look
//! after them — see, tell, stop them, answer their questions — and
//! nothing else. Its agent is a CLI like any other, so whatever its tools
//! (`nova-subtasks`) may do, its own commands could do too: it never
//! answers an approval (its own or a subtask's: only the user does), frees
//! itself or a subtask (autonomy), archives work, reaches the user's other
//! sessions or the dispatcher's. A chat of the user's (no session above
//! it) may also make itself repeat when the user asks it to (issue #809):
//! itself only, never a subtask or another chat, and the window shows it
//! under «Повторять». Every request is named: a new one is decided here
//! before it builds.
//!
//! The task asking is the session whose agent the caller descends from,
//! as the kernel says ([`crate::server::Client::chain`]); there is no «the
//! only one»: tasks are many, and a wrong guess would give one task
//! another's rights. The limits on how many and how deep are the hub's
//! ([`super::subtask`]), whichever door asks.

use super::Hub;
use crate::{doors::Door, server::Client};
use nova_agent::board::view::Ask;
use nova_agent::wire::{Request, Role, SessionInfo};

/// Said before the reason a request by a task's door is refused.
pub const REFUSED: &str = "not by a task's door";

/// What the door needs to know of the sessions.
pub trait Tree {
    /// The sessions above `id`, its parent first; `None`: no such session.
    fn above(&self, id: u64) -> Option<Vec<u64>>;
    /// Whether session `id` waits on `approval` and it is a question with
    /// options (not a permission).
    fn asks(&self, id: u64, approval: &str) -> bool;
    /// The chat whose voice companion session `id` is ([`Role::Companion`]).
    fn companion_of(&self, id: u64) -> Option<u64>;
    /// The dispatcher whose secretary session `id` is ([`SessionInfo::voice_of`], `super::secretary`).
    fn secretary_of(&self, id: u64) -> Option<u64>;
    /// Whether session `id` works beside `me` in the same project: `Some(true)`,
    /// and its words may be told to `me`; `Some(false)`, but it runs on another
    /// model server; `None`: it is no neighbour (another project, none, a
    /// dispatcher, a chat's voice, `me` itself).
    fn beside(&self, id: u64, me: u64) -> Option<bool>;
}

/// Why chat `chat`'s voice companion may not ask `req`: it looks at its
/// chat, tells it what the user said, stops it and answers its questions,
/// as the user would in the chat's window; nothing else.
fn companion_refusal(req: &Request, chat: u64, tree: &impl Tree) -> Option<String> {
    use Request as R;
    let its = |id: u64| (id != chat).then(|| format!("a chat's voice talks about its chat {chat} only"));
    match req {
        R::List => None,
        R::Brief { id } | R::Interrupt { id } => its(*id),
        R::Say { id, attachments, .. } => its(*id).or_else(|| (!attachments.is_empty()).then(|| "files are given by the user".into())),
        R::Reply { id, approval, .. } => its(*id).or_else(|| (!tree.asks(*id, approval)).then(|| "permissions are the user's to answer".into())),
        _ => Some("a chat's voice looks at, tells, stops and answers its chat, nothing else".into()),
    }
}

/// Why dispatcher `dispatcher`'s secretary may not ask `req`: it looks at the dispatcher and its tasks, passes on the
/// person's words to the dispatcher and answers a question with options as the person chose; nothing else — the work
/// is the dispatcher's to run (`docs/system-brain/secretary.md`).
fn secretary_refusal(req: &Request, dispatcher: u64, tree: &impl Tree) -> Option<String> {
    use Request as R;
    let seen = |id: u64| id == dispatcher || tree.above(id).is_some_and(|a| a.contains(&dispatcher) && tree.companion_of(id).is_none());
    let its = |id: u64| (!seen(id)).then(|| format!("a secretary sees its dispatcher {dispatcher} and its tasks only"));
    match req {
        R::List | R::TurnInput { .. } => None,
        R::Brief { id } => its(*id),
        R::ProjectSummary { dispatcher: id, .. } | R::ProjectEvidence { dispatcher: id, .. } =>
            (*id != dispatcher).then(|| format!("a secretary reads only the project of its dispatcher {dispatcher}")),
        R::Say { id, .. } if *id != dispatcher => {
            Some(format!("a secretary passes the person's words on to its dispatcher {dispatcher} only: the work is its to run"))
        }
        R::Say { attachments, .. } => (!attachments.is_empty()).then(|| "files are given by the user".into()),
        R::Reply { id, approval, .. } => its(*id).or_else(|| (!tree.asks(*id, approval)).then(|| "permissions are the user's to answer".into())),
        _ => Some("a secretary looks, passes on to its dispatcher and answers a question as the person chose, nothing else".into()),
    }
}

/// Why task `me` may not ask `req`, or `None` when it may.
pub fn refusal(req: &Request, me: Option<u64>, tree: &impl Tree) -> Option<String> {
    use Request as R;
    let Some(me) = me else { return Some("no task of this service asks".into()) };
    if let Some(dispatcher) = tree.secretary_of(me) {
        return secretary_refusal(req, dispatcher, tree);
    }
    if let Some(chat) = tree.companion_of(me) {
        return companion_refusal(req, chat, tree);
    }
    // A session under the asking task, at any depth: never itself, nor a chat's voice.
    let mine = |id: u64| match tree.above(id) {
        None => Some(format!("no session {id}")),
        Some(_) if tree.companion_of(id).is_some() => Some(format!("session {id} is a chat's voice, the user's")),
        Some(above) if above.contains(&me) => None,
        Some(_) => Some(format!("session {id} is not this task's subtask")),
    };
    match req {
        R::List => None,
        // A neighbour in its project is read, never told or stopped: what it does is its dispatcher's
        // to say (`docs/system-brain/project-board.md`). Its words stay on the model server it runs on.
        R::Brief { id } => mine(*id).and_then(|why| match tree.beside(*id, me) {
            Some(true) => None,
            Some(false) => Some(format!("session {id} runs on another model server: its words stay there")),
            None => Some(why),
        }),
        // A subtask the limit stopped: going on by itself is undone as by a stop.
        R::Interrupt { id } | R::CancelResume { id } => mine(*id),
        R::Subtask { closes: true, .. } | R::CloseCheck { .. } => Some("the archive is the user's".into()),
        R::Subtask { parent, .. } => (*parent != me).then(|| "a task starts subtasks under itself only".into()),
        R::Say { id, attachments, .. } => match attachments.is_empty() {
            true => mine(*id),
            false => Some("files are given by the user".into()),
        },
        // A subtask's question is the parent's to answer, as the user
        // would; a permission is never an agent's to give or refuse.
        R::Reply { id, approval, .. } => mine(*id).or_else(|| (!tree.asks(*id, approval)).then(|| "permissions are the user's to answer".into())),
        R::Answer { .. } | R::AnswerSaid { .. } | R::Asked { .. } => Some("permissions are the user's to answer".into()),
        R::TurnInput { .. } => Some("only a secretary or dispatcher delegates its current user request".into()),
        R::Create { .. } | R::CreateTask { .. } | R::CreateOn(_) => Some("a task starts its subtasks by `Subtask`".into()),
        R::Close { .. } | R::CloseTree { .. } | R::CloseDone { .. } | R::AskArchive { .. } | R::Reopen { .. } | R::Archive | R::Delete { .. } => {
            Some("the archive is the user's".into())
        }
        R::Configure { .. } | R::Effort { .. } | R::UseProfile { .. } | R::UseAgent { .. } | R::UseAccount { .. } | R::Dispatcher { .. } => {
            Some("a session's model, effort and autonomy are the user's choice".into())
        }
        R::Rename { .. } => Some("a chat's name is the user's to give".into()),
        R::Rest { .. } | R::CheckBack { .. } => Some("the dispatcher's rounds are its own".into()),
        R::SettleItem { .. } => Some("the scribe's journal is the dispatcher's own".into()),
        R::TellUser { .. } => Some("a dispatcher tells the person through its secretary; a task tells its dispatcher".into()),
        R::Autopilot { .. } => Some("a dispatcher's autopilot is the user's alone to turn".into()),
        R::UserDesk { .. } => Some("the user's desktop is lent by the dispatcher, or by the user in its window".into()),
        R::Talk { .. } | R::QuickSaid { .. } | R::Unheard { .. } => Some("talking by voice is the user's window's".into()),
        // «Каждое утро», said in the chat: it sets its own schedule, as the
        // header's «Повторять» would. A subtask runs when its task tells it.
        R::Repeat { id, .. } => match (*id == me, tree.above(me).is_some_and(|a| a.is_empty())) {
            (true, true) => None,
            (true, false) => Some("a subtask runs when its task tells it; the user's chat repeats".into()),
            (false, _) => Some("a chat repeats itself only".into()),
        },
        // Asked in its own turn, a run of itself would be skipped as busy.
        R::RunNow { .. } => Some("a run out of its schedule is the user's («Запустить сейчас»)".into()),
        R::Routines => Some("what repeats is the user's to set".into()),
        R::Github { .. } => Some("GitHub's events come by the service's own hook".into()),
        // Each read asks the provider: the window asks when the user looks.
        R::RefreshLimits { .. } => Some("a subscription's limits are read by the user's window".into()),
        R::Rewind { .. } => Some("putting a session's files back is the user's choice".into()),
        R::Mcp { .. } => Some("a session's MCP servers are the user's to manage («Настроить»)".into()),
        R::Projects | R::SaveProject { .. } | R::DeleteProject { .. } | R::JoinProject { .. } => Some("projects and their roles are the user's choice".into()),
        R::Drain { .. } | R::Holding => Some("the service's restart is the user's and its installer's".into()),
        R::Attach { .. } | R::Detach { .. } | R::Watch | R::FollowSessions => Some("a task hears of its subtasks by briefs and updates".into()),
        R::Isolate { .. } | R::Relocate { .. } | R::Resume { .. } | R::History | R::RemoveWorktree { .. } | R::StopJob { .. } | R::Finished { .. }
        | R::FinishedTasks { .. } | R::ArchiveFinished { .. } => {
            Some("worktrees and the CLIs' own sessions are the user's choice".into())
        }
        R::Work { .. } => Some("a project's status is the dispatcher's and the user's".into()),
        R::Find { .. } => Some("searching the user's conversations is the user's".into()),
        R::Aside { .. } | R::Next { .. } | R::Summary { .. } | R::Companion { .. } => {
            Some("side questions, guesses, summaries and a chat's voice are the user's window's".into())
        }
        R::Queued { .. } | R::ResumeQueue { .. } => Some("a chat's queue is the user's".into()),
        R::Snooze { .. } => Some("what is put away for later is the user's choice".into()),
        R::NotAQuestion { .. } => Some("that a question is none is the user's word, in their window".into()),
        R::Decisions => Some("what waits for the user is told by the dispatcher and the user's window".into()),
        R::Ledger | R::Goal { .. } => Some("the ledger of work is the dispatcher's".into()),
        R::ProjectSummary { .. } | R::ProjectEvidence { .. } => Some("the project summary is the dispatcher's and its secretary's".into()),
        // Its own project's board: the hub finds which, makes a note the asker's own and lets it settle only its own ([`super::board`]).
        R::Board { ask: Ask::Read | Ask::Note(_) | Ask::Settle { .. }, .. } => None,
        R::Board { ask: Ask::Plan(_) | Ask::Start { .. }, .. } => Some("a project's plan is its dispatcher's".into()),
        R::DispatcherSettings { .. } => Some("dispatcher settings are not a task's".into()),
        R::ProjectInstructions { .. } => Some("a project's instructions are the user's and its dispatcher's".into()),
        // A task may see what can go; removing what other sessions left is not its call.
        R::Reclaim { dry_run, .. } => (!dry_run).then(|| "clearing what other sessions left is the dispatcher's or the user's".into()),
        R::PhoneAccess => Some("phone access is the user's own, from Настройки → Телефон".into()),
    }
}

impl Tree for Hub {
    fn above(&self, id: u64) -> Option<Vec<u64>> {
        let mut at = self.sessions.get(&id)?;
        let mut above = Vec::new();
        // A bound whatever the sessions say: no loop holds the actor.
        while let Some(p) = at.info.parent.filter(|_| above.len() < 8) {
            above.push(p);
            match self.sessions.get(&p) {
                Some(s) => at = s,
                None => break,
            }
        }
        Some(above)
    }

    fn asks(&self, id: u64, approval: &str) -> bool {
        use nova_agent::{wire::Item, Event};
        let question = |e: &nova_agent::wire::Entry| match &e.item {
            Item::Agent { event: Event::Approval(a) } => a.id == approval && !nova_agent::question::questions(&a.tool).is_empty(),
            _ => false,
        };
        // Waiting, its agent runs and its journal is in memory.
        self.sessions.get(&id).is_some_and(|s| s.pending.iter().any(|a| a == approval) && s.journal.entries().iter().rev().any(question))
    }

    fn companion_of(&self, id: u64) -> Option<u64> {
        self.sessions.get(&id).filter(|s| s.info.role == Role::Companion).and_then(|s| s.info.parent)
    }

    fn secretary_of(&self, id: u64) -> Option<u64> {
        self.sessions.get(&id).filter(|s| s.info.role == Role::Companion).and_then(|s| s.info.voice_of)
    }

    fn beside(&self, id: u64, me: u64) -> Option<bool> {
        let (other, mine) = (&self.sessions.get(&id)?.info, &self.sessions.get(&me)?.info);
        let project = self.project_of(mine)?;
        (id != me && other.role == Role::Chat && self.project_of(other) == Some(project)).then(|| other.profile == mine.profile)
    }
}

impl Hub {
    /// The task whose tools `client` is: the session whose agent the
    /// caller descends from, a chat that may start subtasks or a chat's
    /// voice companion.
    pub(super) fn asking_task(&self, client: &Client) -> Option<u64> {
        let theirs = |s: &&super::Slot| s.agent.as_ref().and_then(|a| a.pid()).is_some_and(|pid| client.chain.contains(&pid));
        let has_tools = |s: &&super::Slot| (s.info.role == Role::Chat && s.delegates) || s.info.role == Role::Companion;
        self.sessions.values().filter(has_tools).find(theirs).map(|s| s.info.id)
    }

    /// Why `client`, by a task's door, may not ask `req`.
    pub(super) fn task_door_refusal(&self, client: &Client, req: &Request) -> Option<String> {
        refusal(req, self.asking_task(client), self).map(|why| format!("{REFUSED}: {why}"))
    }

    /// What a task sees by its door: itself and the sessions under it.
    pub(super) fn list_for_task(&self, client: &Client) -> Vec<SessionInfo> {
        debug_assert_eq!(client.door, Door::Task);
        let Some(me) = self.asking_task(client) else { return Vec::new() };
        // A secretary sees itself, its dispatcher and the dispatcher's tasks.
        if let Some(d) = Tree::secretary_of(self, me) {
            let theirs = |i: &SessionInfo| i.role != Role::Companion && self.above(i.id).is_some_and(|a| a.contains(&d));
            return self.list().into_iter().filter(|i| i.id == me || i.id == d || theirs(i)).collect();
        }
        // A chat's voice sees itself and its chat.
        if let Some(chat) = self.companion_of(me) {
            return self.list().into_iter().filter(|i| i.id == me || i.id == chat).collect();
        }
        let theirs = |i: &SessionInfo| i.role != Role::Companion && self.above(i.id).is_some_and(|a| a.contains(&me));
        self.list().into_iter().filter(|i| i.id == me || theirs(i)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{Decision, Provider};

    /// Sessions: 1 a chat, 2 its subtask, 3 under 2, 4 another chat, 5 a
    /// dispatcher and 6 its task, 7 chat 1's voice companion, 9 dispatcher 5's
    /// secretary; 3 waits on «q» (a question) and «p».
    struct Sessions;

    impl Tree for Sessions {
        fn above(&self, id: u64) -> Option<Vec<u64>> {
            match id {
                1 | 4 | 5 | 8 | 9 | 10 => Some(vec![]),
                7 => Some(vec![1]),
                2 => Some(vec![1]),
                3 => Some(vec![2, 1]),
                6 => Some(vec![5]),
                _ => None,
            }
        }
        fn asks(&self, id: u64, approval: &str) -> bool {
            id == 3 && approval == "q"
        }
        fn companion_of(&self, id: u64) -> Option<u64> {
            (id == 7).then_some(1)
        }
        fn secretary_of(&self, id: u64) -> Option<u64> {
            (id == 9).then_some(5)
        }
        // 8 works beside 1 in its project; 10 too, on another model server.
        fn beside(&self, id: u64, me: u64) -> Option<bool> {
            match (me, id) {
                (1, 8) => Some(true),
                (1, 10) => Some(false),
                _ => None,
            }
        }
    }

    fn may(req: Request, me: u64) -> Result<(), String> {
        refusal(&req, Some(me), &Sessions).map_or(Ok(()), Err)
    }

    fn subtask(parent: u64) -> Request {
        Request::Subtask { parent, task: "ревью".into(), provider: Some(Provider::CODEX), profile: None, model: None, cwd: None, plan: true, key: None, closes: false }
    }

    #[test]
    fn its_own_subtasks_at_any_depth() {
        assert_eq!(may(Request::List, 1), Ok(()));
        assert_eq!(may(subtask(1), 1), Ok(()));
        for id in [2, 3] {
            assert_eq!(may(Request::Brief { id }, 1), Ok(()), "brief {id}");
            assert_eq!(may(Request::say(id, "и тесты"), 1), Ok(()), "say {id}");
            assert_eq!(may(Request::Interrupt { id }, 1), Ok(()), "stop {id}");
        }
        assert_eq!(may(Request::Reply { id: 3, approval: "q".into(), answers: vec!["CSV".into()] }, 1), Ok(()), "a question, as the user would");
        assert_eq!(may(subtask(2), 2), Ok(()), "a subtask starts its own");
    }

    #[test]
    fn never_itself_its_parent_or_anyone_elses() {
        for id in [1, 4, 5, 6, 9] {
            for req in [Request::Brief { id }, Request::say(id, "x"), Request::Interrupt { id }] {
                assert!(may(req.clone(), 1).is_err(), "{req:?}");
            }
        }
        assert!(may(Request::say(1, "x"), 2).is_err(), "nor its parent");
        assert!(may(subtask(4), 1).is_err(), "under another chat");
        assert!(may(subtask(5), 1).is_err(), "under the dispatcher");
    }

    #[test]
    fn never_a_permission_nor_the_users_choices() {
        assert!(may(Request::Answer { id: 3, approval: "p".into(), decision: Decision::Allow }, 1).is_err());
        assert!(may(Request::Answer { id: 3, approval: "p".into(), decision: Decision::Deny }, 1).is_err(), "nor refused: a permission is the user's");
        assert!(may(Request::Reply { id: 3, approval: "p".into(), answers: vec!["да".into()] }, 1).is_err(), "a reply to a permission would refuse it");
        assert!(may(Request::Configure { id: 2, model: None, autonomy: Some(nova_agent::Autonomy::Auto) }, 1).is_err());
        assert!(may(Request::Configure { id: 1, model: None, autonomy: Some(nova_agent::Autonomy::Auto) }, 1).is_err(), "nor frees itself");
        assert!(may(Request::Close { id: 2 }, 1).is_err(), "the archive is the user's");
        let create = Request::Create { provider: Provider::CLAUDE, cwd: "/p".into(), model: None, autonomy: Default::default(), profile: None, role: Role::Chat, parent: Some(1) };
        assert!(may(create, 1).is_err(), "no session but by Subtask, whose limits the hub keeps");
        let files = Request::Say { id: 2, text: "x".into(), attachments: vec!["/home/u/.ssh/id_ed25519".into()], follow: Default::default(), aside: None, reaction: None, heard: false };
        assert!(may(files, 1).is_err(), "the service would copy any file the user can read");
        for req in [Request::Attach { id: 2, after: 0 }, Request::Watch, Request::Archive, Request::Find { text: "x".into() }] {
            assert!(may(req.clone(), 1).is_err(), "{req:?}");
        }
    }

    #[test]
    fn a_users_chat_repeats_itself_only() {
        use nova_agent::repeat::{Every, Repeat};
        let repeat = |id: u64| Request::Repeat { id, repeat: Some(Repeat::new(Every::Hour, "Найди баги.")) };
        assert_eq!(may(repeat(1), 1), Ok(()), "itself, as the header's «Повторять»");
        assert_eq!(may(Request::Repeat { id: 4, repeat: None }, 4), Ok(()), "and takes it off");
        for (id, me) in [(2, 1), (4, 1), (1, 2), (5, 1)] {
            assert!(may(repeat(id), me).is_err(), "{id} by {me}: never another session's");
        }
        assert!(may(repeat(2), 2).is_err(), "a subtask runs when its task tells it");
        assert!(may(repeat(6), 6).is_err(), "a dispatcher's task repeats by the dispatcher");
        assert!(may(Request::RunNow { id: 1 }, 1).is_err(), "asked in its own turn, the run would be skipped");
        assert!(may(Request::Routines, 1).is_err());
    }

    #[test]
    fn a_chats_voice_looks_at_tells_stops_and_answers_its_chat_only() {
        for req in [Request::List, Request::Brief { id: 1 }, Request::say(1, "и тесты"), Request::Interrupt { id: 1 }] {
            assert_eq!(may(req.clone(), 7), Ok(()), "{req:?}");
        }
        for id in [2, 3, 4, 5, 6] {
            for req in [Request::Brief { id }, Request::say(id, "x"), Request::Interrupt { id }] {
                assert!(may(req.clone(), 7).is_err(), "{req:?}: not its chat");
            }
        }
        assert!(may(subtask(1), 7).is_err() && may(subtask(7), 7).is_err(), "it starts no work");
        let files = Request::Say { id: 1, text: "x".into(), attachments: vec!["/etc/shadow".into()], follow: Default::default(), aside: None, reaction: None, heard: false };
        assert!(may(files, 7).is_err());
        assert!(may(Request::Answer { id: 1, approval: "p".into(), decision: Decision::Allow }, 7).is_err(), "permissions are the user's");
        assert!(may(Request::Configure { id: 1, model: None, autonomy: Some(nova_agent::Autonomy::Auto) }, 7).is_err());
        assert!(may(Request::Close { id: 1 }, 7).is_err());
        assert!(may(Request::Companion { of: 4 }, 7).is_err());
        assert!(may(Request::say(7, "x"), 1).is_err() && may(Request::Interrupt { id: 7 }, 1).is_err(), "the chat never drives its voice");
    }

    #[test]
    fn a_neighbour_in_its_project_is_read_and_never_told_or_stopped() {
        assert_eq!(may(Request::Brief { id: 8 }, 1), Ok(()));
        assert!(may(Request::Brief { id: 10 }, 1).unwrap_err().contains("another model server"));
        assert!(may(Request::Brief { id: 4 }, 1).unwrap_err().contains("not this task's subtask"), "a chat of another project, or of none");
        for req in [Request::say(8, "сделай иначе"), Request::Interrupt { id: 8 }] {
            assert!(may(req.clone(), 1).is_err(), "{req:?}: a neighbour is its dispatcher's to tell");
        }
        assert!(may(Request::Brief { id: 1 }, 8).is_err(), "8 has no neighbour in this table");
    }

    #[test]
    fn its_projects_board_is_read_and_noted_and_the_plan_is_the_dispatchers() {
        let board = |ask: Ask| Request::Board { project: None, ask };
        for asked in [Ask::Read, Ask::Note(Default::default()), Ask::Settle { id: 1, why: "устарело".into(), kept: None }] {
            assert_eq!(may(board(asked.clone()), 1), Ok(()), "{asked:?}: whose project's and whose note, the hub says");
            assert!(may(board(asked.clone()), 7).is_err(), "{asked:?}: a chat's voice has no board");
        }
        for asked in [Ask::Plan(Default::default()), Ask::Start { item: "w1".into(), id: 2 }] {
            assert!(may(board(asked.clone()), 1).unwrap_err().contains("dispatcher's"), "{asked:?}");
        }
        assert!(refusal(&board(Ask::Read), None, &Sessions).is_some());
    }

    /// 22.11: the secretary talks with the person instead of the dispatcher; the work stays the dispatcher's.
    #[test]
    fn a_secretary_sees_its_dispatcher_and_tasks_and_tells_the_dispatcher_only() {
        assert_eq!(may(Request::List, 9), Ok(()));
        assert_eq!(may(Request::Brief { id: 5 }, 9), Ok(()), "its dispatcher");
        assert_eq!(may(Request::Brief { id: 6 }, 9), Ok(()), "the dispatcher's task");
        assert!(may(Request::Brief { id: 1 }, 9).unwrap_err().contains("its dispatcher 5"), "another chat");
        assert_eq!(may(Request::say(5, "Запусти бэкенд"), 9), Ok(()), "the person's words, to the dispatcher");
        assert!(may(Request::say(6, "сделай иначе"), 9).unwrap_err().contains("to its dispatcher 5 only"), "never a task directly");
        for req in [Request::Interrupt { id: 6 }, Request::Interrupt { id: 5 }, subtask(9)] {
            assert!(may(req.clone(), 9).is_err(), "{req:?}: the work is the dispatcher's");
        }
    }

    #[test]
    fn without_a_task_nothing() {
        assert!(refusal(&Request::List, None, &Sessions).is_some());
    }
}
