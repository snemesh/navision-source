// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's ask to archive (#1102): the only way its tasks — and a
//! project's dispatcher's other work of its project — go to the archive
//! by its hand. Its door refuses it a plain close ([`super::door`]); its
//! tools ask ([`Request::AskArchive`]), and the ask waits in its chat as an
//! approval card of the service's own ([`nova_agent::archive_ask`]), like a
//! command out of the cage ([`super::host`]). Only the user answers it: the
//! dispatcher never answers its own approvals. «Allow» archives what is
//! still idle then — the task and all under it, as a close takes them;
//! one whose subtask works is neither asked about nor archived (#1121,
//! `hub/archivable`) — and the dispatcher hears in its updates what became
//! of each task.
//!
//! One card for one turn's asks: a dispatcher that calls `close_task` once
//! per task (2026-11-12: five calls for five finished tasks) does not put
//! five cards in its chat. While the turn that made a card runs, the next
//! asks join it: the card is recorded again under the same approval, with
//! every task on it, and a window shows the latest record of it (the voice
//! says nothing more of it either: it speaks of an approval once). A later
//! turn's ask is a card of its own: the user may be about to press the
//! first one.
//!
//! The card waits on the dispatcher's own state: the dispatcher is not
//! «waiting» for it (its turn is over, it hears its updates, the user talks
//! to it), and the card stays answerable after its turn ends and its agent
//! sleeps ([`nova_agent::archive_ask::outlives_turn`]). A restart of the
//! service forgets it: the card reads unanswered, and nothing is archived.
//!
//! [`Request::AskArchive`]: nova_agent::wire::Request::AskArchive

use super::{no_session, updates, Hub};
use crate::words::{chat, tasks as say};
use nova_agent::{
    archive_ask::{self, Asked},
    wire::{Item, Message, Role},
    Approval, Decision, Event,
};
use std::time::Instant;

/// An ask that waits for the user, by its approval's id.
pub(super) struct Waiting {
    dispatcher: u64,
    tasks: Vec<u64>,
    /// The dispatcher's turn that made it ([`super::Slot::this_turn`]):
    /// while that turn runs, its next asks join this card.
    turn: Option<u64>,
}

impl Hub {
    /// Dispatcher `id` asks the user to archive `tasks`: a card in its
    /// chat; nothing is archived now. The same tasks asked again while a
    /// card of theirs waits: that card.
    pub(super) fn ask_archive(&mut self, id: u64, tasks: Vec<u64>) -> Result<Message, String> {
        let me = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        if me.info.role != Role::Dispatcher {
            return Err("only a dispatcher asks the user to archive; a chat's archive is the user's own".into());
        }
        let mut asked: Vec<Asked> = Vec::new();
        for task in tasks {
            if task == id {
                return Err("a dispatcher does not ask to archive itself".into());
            }
            if asked.iter().any(|a| a.id == task) {
                continue;
            }
            let slot = self.sessions.get(&task).ok_or_else(|| no_session(task))?;
            // A close takes the whole tree: never ask while any of it works (#1121).
            match self.at_work_in(task) {
                Some(k) if k == task => return Err(format!("task {task} is at work: ask when its turn is over")),
                Some(k) => return Err(format!("task {task} rests, but its subtask {k} is at work: archiving the task would kill it; ask when it is done")),
                None => {}
            }
            asked.push(Asked { id: task, title: slot.info.title.clone() });
        }
        if asked.is_empty() {
            return Err("name the tasks to archive".into());
        }
        let ids: Vec<u64> = asked.iter().map(|a| a.id).collect();
        if let Some(approval) = self.archive_asks.iter().find(|(_, w)| w.dispatcher == id && same(&w.tasks, &ids)).map(|(a, _)| a.clone()) {
            return Ok(Message::ArchiveAsked { approval, tasks: asked });
        }
        let turn = me.this_turn();
        let joined = turn.and_then(|t| self.archive_asks.iter().find(|(_, w)| w.dispatcher == id && w.turn == Some(t)).map(|(a, _)| a.clone()));
        if let Some(approval) = joined {
            return self.join_archive_ask(id, approval, asked);
        }
        let approval = self.ask_ids.next(archive_ask::PREFIX);
        let Some(slot) = self.sessions.get_mut(&id) else { return Err(no_session(id)) };
        slot.pending.push(approval.clone());
        slot.record(Item::Agent { event: Event::Approval(card(&approval, &asked)) });
        self.archive_asks.insert(approval.clone(), Waiting { dispatcher: id, tasks: ids, turn });
        tracing::info!(dispatcher = id, %approval, "a dispatcher asks the user to archive tasks");
        self.tell_watchers();
        Ok(Message::ArchiveAsked { approval, tasks: asked })
    }

    /// Tasks `asked` join card `approval` of dispatcher `id` that its turn
    /// made: the card is recorded again with all of them.
    fn join_archive_ask(&mut self, id: u64, approval: String, asked: Vec<Asked>) -> Result<Message, String> {
        let Some(waiting) = self.archive_asks.get_mut(&approval) else { return Err(format!("no ask {approval}")) };
        for a in &asked {
            if !waiting.tasks.contains(&a.id) {
                waiting.tasks.push(a.id);
            }
        }
        // Each by its title now; one closed meanwhile is off the card.
        let all: Vec<Asked> = waiting.tasks.iter().filter_map(|t| self.sessions.get(t).map(|s| Asked { id: *t, title: s.info.title.clone() })).collect();
        let Some(slot) = self.sessions.get_mut(&id) else { return Err(no_session(id)) };
        slot.record(Item::Agent { event: Event::Approval(card(&approval, &all)) });
        tracing::info!(dispatcher = id, %approval, tasks = all.len(), "a dispatcher's ask to archive grows in its turn");
        self.tell_watchers();
        Ok(Message::ArchiveAsked { approval, tasks: all })
    }

    /// Whether `approval` of session `id` is an ask to archive that waits.
    pub(super) fn asks_archive(&self, id: u64, approval: &str) -> bool {
        self.archive_asks.get(approval).is_some_and(|w| w.dispatcher == id)
    }

    /// The user's `decision` on ask `approval` of dispatcher `id` (checked
    /// by [`Hub::asks_archive`]): allowed, the tasks still idle are
    /// archived; the dispatcher hears of each.
    pub(super) fn answer_archive(&mut self, id: u64, approval: &str, decision: Decision, by_dispatcher: bool, now: Instant) {
        let Some(waiting) = self.archive_asks.remove(approval) else { return };
        self.unpended(id, approval, now);
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Answered { approval: approval.into(), decision });
        }
        let mut lines = Vec::new();
        for task in waiting.tasks {
            let Some(slot) = self.sessions.get(&task) else { continue };
            let head = updates::head(task, &slot.info.title);
            // Its whole tree, as the close takes it (#1121).
            let busy = self.at_work_in(task);
            let line = match (decision, busy) {
                (Decision::Deny, _) => say::archive_declined().to_string(),
                (_, Some(k)) if k == task => say::archive_skipped(say::at_work_again()),
                (_, Some(k)) => say::archive_skipped(&say::subtask_at_work(k)),
                _ => {
                    self.close_under(task);
                    // Nobody waits for the worktree's look: what holds work is kept.
                    let (tx, _) = std::sync::mpsc::channel();
                    match self.close_tidy(task, None, &tx) {
                        Ok(_) if by_dispatcher => say::archived_by_autopilot().to_string(),
                        Ok(_) => say::archived_by_user().to_string(),
                        Err(err) => say::archive_skipped(&err),
                    }
                }
            };
            lines.push((task, format!("{head}: {line}")));
        }
        tracing::info!(dispatcher = id, %approval, ?decision, tasks = lines.len(), "the user answered a dispatcher's ask to archive");
        // Told after the closes: a close forgets its task's lines.
        for (task, line) in lines {
            self.tell_dispatcher(id, task, line, None);
        }
        self.tell_watchers();
    }

    /// Dispatcher `id` is closed: its asks go with it.
    pub(super) fn drop_archive_asks(&mut self, id: u64) {
        self.archive_asks.retain(|_, w| w.dispatcher != id);
    }
}

/// The card that asks the user to archive `tasks`.
fn card(approval: &str, tasks: &[Asked]) -> Approval {
    Approval { id: approval.into(), tool: archive_ask::tool(tasks), reason: Some(chat::archive_asked().into()) }
}

/// Whether `a` and `b` name the same tasks.
fn same(a: &[u64], b: &[u64]) -> bool {
    a.len() == b.len() && a.iter().all(|t| b.contains(t))
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        archive_ask,
        wire::{Item, Message, Request, Role, State},
        Autonomy, Decision, Event, Provider,
    };

    /// The system's dispatcher and `n` tasks of its, asleep (never told anything).
    fn dispatcher_with_tasks(w: &mut World, n: usize) -> (u64, Vec<u64>) {
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let tasks = (0..n)
            .map(|_| {
                let create = Request::Create { provider: Provider::CLAUDE, cwd: cwd.clone(), model: None, autonomy: Autonomy::Auto, profile: None, role: Role::Chat, parent: Some(d) };
                let Message::Created { id } = w.ask(create) else { panic!() };
                id
            })
            .collect();
        (d, tasks)
    }

    fn asked(w: &mut World, d: u64, tasks: Vec<u64>) -> String {
        match w.ask(Request::AskArchive { id: d, tasks }) {
            Message::ArchiveAsked { approval, .. } => approval,
            other => panic!("{other:?}"),
        }
    }

    fn open(w: &World, id: u64) -> bool {
        w.hub.list().iter().any(|i| i.id == id)
    }

    /// What the dispatcher's agent was told by the service.
    fn told(w: &World) -> String {
        w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn an_ask_archives_nothing_and_waits_in_the_dispatchers_chat() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 2);
        let approval = asked(&mut w, d, tasks.clone());
        assert!(archive_ask::is(&approval));
        assert!(tasks.iter().all(|t| open(&w, *t)), "nothing archived by the ask");
        let card = w.hub.sessions[&d].journal.entries().iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::Approval(a) } => Some(a.clone()),
            _ => None,
        });
        let card = card.expect("a card in the dispatcher's chat");
        assert_eq!(archive_ask::tasks(&card.tool).iter().map(|a| a.id).collect::<Vec<_>>(), tasks);
        let Message::Attached { pending, .. } = w.ask(Request::Attach { id: d, after: 0 }) else { panic!() };
        assert_eq!(pending, std::slice::from_ref(&approval), "a window coming later can answer it");
        assert_ne!(w.hub.sessions[&d].info.state, State::Waiting, "the dispatcher itself does not wait for it");
        assert_eq!(asked(&mut w, d, tasks.iter().rev().copied().collect()), approval, "the same tasks again: the same card");
    }

    #[test]
    fn the_users_allow_archives_and_the_dispatcher_hears_of_it() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 2);
        let approval = asked(&mut w, d, tasks.clone());
        assert_eq!(w.ask(Request::Answer { id: d, approval: approval.clone(), decision: Decision::Allow }), Message::Ok);
        assert!(tasks.iter().all(|t| !open(&w, *t)), "archived at the user's word");
        assert!(w.hub.sessions[&d].pending.is_empty());
        let heard = told(&w);
        assert_eq!(heard.matches("человек разрешил").count(), 2, "{heard}");
        assert!(matches!(w.ask(Request::Answer { id: d, approval, decision: Decision::Allow }), Message::Error { .. }), "answered once");
    }

    #[test]
    fn deny_keeps_the_tasks_and_a_task_at_work_again_is_not_archived() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 2);
        let approval = asked(&mut w, d, tasks.clone());
        w.ask(Request::Answer { id: d, approval, decision: Decision::Deny });
        assert!(tasks.iter().all(|t| open(&w, *t)), "the user said no");
        assert!(told(&w).contains("не разрешил"), "{}", told(&w));
        // The dispatcher's agent took the news; its turn ends.
        let agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        let approval = asked(&mut w, d, tasks.clone());
        w.ask(Request::say(tasks[0], "ещё одно"));
        w.ask(Request::Answer { id: d, approval, decision: Decision::Allow });
        assert!(open(&w, tasks[0]) && !open(&w, tasks[1]), "only the idle one goes");
        w.later(crate::hub::updates::GAP);
        assert!(told(&w).contains("снова в работе"), "{}", told(&w));
    }

    /// 2026-11-12: «заархивируй эти пять» — the dispatcher called
    /// close_task once per task, five cards came, and the voice said
    /// «нужно ваше разрешение» five times. One turn, one card.
    #[test]
    fn asks_of_one_turn_grow_one_card_and_a_later_turn_gets_its_own() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 4);
        w.ask(Request::say(d, "заархивируй готовые"));
        let first = asked(&mut w, d, vec![tasks[0]]);
        assert_eq!(asked(&mut w, d, vec![tasks[1]]), first, "the same turn: the same card");
        let Message::ArchiveAsked { approval, tasks: all } = w.ask(Request::AskArchive { id: d, tasks: vec![tasks[2]] }) else { panic!() };
        assert_eq!(approval, first);
        assert_eq!(all.iter().map(|a| a.id).collect::<Vec<_>>(), tasks[..3], "the answer names the whole card");
        let cards: Vec<_> = w.hub.sessions[&d].journal.entries().iter().filter_map(|e| match &e.item {
            Item::Agent { event: Event::Approval(a) } => Some(a.clone()),
            _ => None,
        }).collect();
        assert!(cards.iter().all(|c| c.id == first), "{cards:?}");
        assert_eq!(archive_ask::tasks(&cards.last().unwrap().tool).len(), 3, "the latest record holds them all");
        assert_eq!(w.hub.sessions[&d].pending, std::slice::from_ref(&first), "pending once");
        // Its turn ends: a later ask is a card of its own.
        let agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        w.ask(Request::say(d, "и последнюю"));
        let later = asked(&mut w, d, vec![tasks[3]]);
        assert_ne!(later, first, "the user may be pressing the first card");
        assert_eq!(w.ask(Request::Answer { id: d, approval: first, decision: Decision::Allow }), Message::Ok);
        assert!(tasks[..3].iter().all(|t| !open(&w, *t)) && open(&w, tasks[3]), "the grown card archives what it names");
    }

    #[test]
    fn the_card_outlives_the_dispatchers_turn_and_sleep() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 1);
        w.ask(Request::say(d, "прибери задачи"));
        let agent = w.fakes.lock().unwrap().speak.clone().unwrap();
        let approval = asked(&mut w, d, tasks.clone());
        agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert_eq!(w.hub.sessions[&d].pending, std::slice::from_ref(&approval), "its turn ended, the card did not");
        assert_eq!(w.hub.sessions[&d].info.state, State::Idle);
        agent.send(Event::Exited { code: Some(0) }).unwrap();
        w.next();
        assert_eq!(w.hub.sessions[&d].pending, std::slice::from_ref(&approval), "its agent is gone, the card is not");
        assert_eq!(w.ask(Request::Answer { id: d, approval, decision: Decision::Allow }), Message::Ok);
        assert!(!open(&w, tasks[0]));
    }

    /// #1121: a task rests, its subtask works — a close of the task would
    /// kill the subtask mid-turn. Neither asked about nor archived.
    #[test]
    fn a_task_whose_subtask_works_is_neither_asked_about_nor_archived() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 1);
        let sub = w.create();
        w.hub.sessions.get_mut(&sub).unwrap().info.parent = Some(tasks[0]);
        w.ask(Request::say(sub, "проверь"));
        let Message::Error { message } = w.ask(Request::AskArchive { id: d, tasks: tasks.clone() }) else { panic!("asked") };
        assert!(message.contains(&format!("subtask {sub} is at work")), "{message}");
        // Its turn ends, and the task's turn over its news; the card is asked;
        // the subtask is at work again before the user answers.
        for _ in 0..2 {
            let agent = w.fakes.lock().unwrap().speak.clone().unwrap();
            agent.send(Event::TurnFinished { ok: true, error: None }).unwrap();
            w.next();
            w.later(crate::hub::updates::GAP);
        }
        assert_eq!(w.hub.at_work_in(tasks[0]), None, "all of it rests now");
        let approval = asked(&mut w, d, tasks.clone());
        w.ask(Request::say(sub, "и ещё"));
        assert_eq!(w.ask(Request::Answer { id: d, approval, decision: Decision::Allow }), Message::Ok);
        assert!(open(&w, tasks[0]) && open(&w, sub), "the task and its working subtask stay");
        // The dispatcher is still on its earlier news: the line waits for it.
        let line = w.hub.sessions.get_mut(&d).unwrap().updates.take(std::time::Instant::now() + crate::hub::updates::GAP * 2).unwrap_or_else(|| told(&w));
        assert!(line.contains(&format!("под ней работает подзадача {sub}")), "{line}");
    }

    #[test]
    fn only_a_dispatcher_asks_and_never_for_itself() {
        let mut w = World::new(scratch());
        let (d, tasks) = dispatcher_with_tasks(&mut w, 1);
        assert!(matches!(w.ask(Request::AskArchive { id: tasks[0], tasks: vec![d] }), Message::Error { .. }), "a chat does not ask");
        assert!(matches!(w.ask(Request::AskArchive { id: d, tasks: vec![d] }), Message::Error { .. }));
        assert!(matches!(w.ask(Request::AskArchive { id: d, tasks: vec![] }), Message::Error { .. }));
        assert!(matches!(w.ask(Request::AskArchive { id: d, tasks: vec![999] }), Message::Error { .. }));
    }
}
