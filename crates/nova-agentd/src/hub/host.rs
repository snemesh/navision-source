// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Commands agents send out of their cage ([`crate::host`]): which session
//! asks, and the user's word on those that change something.
//!
//! The session is the one whose CLI the caller descends from (its process
//! and its ancestors, found by the host door). A command that only looks
//! runs at once, and so does any command of an autonomous session: the
//! user chose an agent that asks nothing. Any other is an approval of that
//! session, shown and answered like the CLI's own ([`Request::Answer`]).
//! «Allow for the session» lets the same command line through until the
//! agent stops, and the user's «Allow» to the CLI's own question about
//! exactly this command lets it through once ([`super::asked`]). The
//! client leaving withdraws the question.
//!
//! [`Request::Answer`]: nova_agent::wire::Request::Answer

use crate::words::chat::{agents_only, denied, outside_sandbox};
use super::{Hub, Slot};
use nova_agent::{wire::Item, Approval, Autonomy, Decision, Event, Tool};
use std::time::Instant;

/// What the host door is told to do with a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Run,
    /// The user is asked; the command line as shown.
    Asking(String),
    Refused(String),
}

/// Where a verdict goes: the host door's connection.
pub type Reply = Box<dyn Fn(Verdict) + Send>;

/// A command an agent sends out of its cage.
pub struct Ask {
    /// The connection asking: it withdraws the question when it closes.
    pub token: u64,
    /// The caller's process and its ancestors, nearest first.
    pub chain: Vec<u32>,
    /// The command as the user sees it.
    pub line: String,
    pub cwd: String,
    /// It changes something (else it only looks).
    pub change: bool,
    pub reply: Reply,
}

/// A question to the user about a command, by its approval's id.
pub(super) struct Waiting {
    session: u64,
    token: u64,
    line: String,
    reply: Reply,
}

/// The ids of these approvals start so; the CLIs' own never do.
pub const PREFIX: &str = nova_agent::archive_ask::HOST_PREFIX;

impl Hub {
    /// An agent's command out of its cage.
    pub fn on_host(&mut self, ask: Ask, now: Instant) {
        let Some(id) = self.session_of(&ask.chain) else {
            (ask.reply)(Verdict::Refused(agents_only().into()));
            return;
        };
        let Some(slot) = self.sessions.get_mut(&id) else {
            (ask.reply)(Verdict::Refused(agents_only().into()));
            return;
        };
        // The same words the user allowed when the CLI asked are not asked again ([`super::asked`]).
        if !ask.change || slot.info.autonomy == Autonomy::Auto || slot.host_allowed.contains(&ask.line) || slot.asked.take(&ask.line) {
            tracing::info!(id, line = %ask.line, "a command out of the cage runs");
            (ask.reply)(Verdict::Run);
            return;
        }
        let approval = self.ask_ids.next(PREFIX);
        let generation = slot.generation;
        let event = Event::Approval(Approval { id: approval.clone(), tool: Tool::Command { command: ask.line.clone(), cwd: Some(ask.cwd) }, reason: Some(outside_sandbox().into()) });
        (ask.reply)(Verdict::Asking(ask.line.clone()));
        self.host.insert(approval, Waiting { session: id, token: ask.token, line: ask.line, reply: ask.reply });
        // As if its CLI asked: the card, the state, the dispatcher's news.
        self.on_event(id, generation, event, now);
    }

    /// The connection `token` closed: its question, if one waits, is withdrawn.
    pub fn host_gone(&mut self, token: u64, now: Instant) {
        let Some(approval) = self.host.iter().find(|(_, w)| w.token == token).map(|(a, _)| a.clone()) else { return };
        let Some(waiting) = self.host.remove(&approval) else { return };
        let id = waiting.session;
        if let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.pending.contains(&approval)) {
            slot.record(Item::Answered { approval: approval.clone(), decision: Decision::Deny });
            self.unpended(id, &approval, now);
        }
        self.tell_watchers();
    }

    /// Session `id` is closed: its questions are refused.
    pub(super) fn drop_host(&mut self, id: u64) {
        let gone: Vec<String> = self.host.iter().filter(|(_, w)| w.session == id).map(|(a, _)| a.clone()).collect();
        for approval in gone {
            if let Some(waiting) = self.host.remove(&approval) {
                (waiting.reply)(Verdict::Refused(denied().into()));
            }
        }
    }

    /// The session whose agent `chain` descends from.
    fn session_of(&self, chain: &[u32]) -> Option<u64> {
        chain.iter().find_map(|pid| self.sessions.values().find(|s| s.agent.as_ref().and_then(|a| a.pid()) == Some(*pid)).map(|s| s.info.id))
    }
}

/// The user's `decision` on `waiting`, a question of `slot`'s.
pub(super) fn answer(slot: &mut Slot, waiting: Waiting, decision: Decision) {
    let verdict = match decision {
        Decision::Deny => Verdict::Refused(denied().into()),
        Decision::Allow => Verdict::Run,
        Decision::AllowSession => {
            slot.host_allowed.push(waiting.line.clone());
            Verdict::Run
        }
    };
    (waiting.reply)(verdict);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::{Message, Request, State};
    use std::sync::{Arc, Mutex};

    /// An ask from process `pid`, whose verdicts land in the returned list.
    fn ask(pid: u32, line: &str, change: bool, token: u64) -> (Ask, Arc<Mutex<Vec<Verdict>>>) {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        let reply: Reply = Box::new(move |v| h.lock().unwrap().push(v));
        (Ask { token, chain: vec![pid, pid - 1, 1], line: line.into(), cwd: "/home/u".into(), change, reply }, heard)
    }

    /// A session whose agent runs as process 500.
    fn running(w: &mut World) -> u64 {
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.fakes.lock().unwrap().pid = Some(500);
        w.ask(Request::say(id, "перезапусти службу"));
        id
    }

    #[test]
    fn looking_runs_at_once_and_strangers_are_refused() {
        let mut w = World::new(scratch());
        running(&mut w);
        let (a, heard) = ask(501, "systemctl --user status x", false, 1);
        w.hub.on_host(a, w.now);
        assert_eq!(*heard.lock().unwrap(), [Verdict::Run]);
        assert!(w.seen().iter().all(|e| !matches!(e.item, Item::Agent { event: Event::Approval(_) })), "no card");
        let (a, heard) = ask(900, "systemctl --user status x", false, 2);
        w.hub.on_host(a, w.now);
        assert_eq!(*heard.lock().unwrap(), [Verdict::Refused(agents_only().into())], "not under any session's CLI");
    }

    #[test]
    fn an_autonomous_session_changes_without_asking() {
        let mut w = World::new(scratch());
        let id = running(&mut w);
        w.ask(Request::Configure { id, model: None, autonomy: Some(Autonomy::Auto) });
        w.fakes.lock().unwrap().pid = Some(500);
        w.ask(Request::say(id, "ещё раз"));
        w.seen();
        let (a, heard) = ask(501, "systemctl --user daemon-reload", true, 1);
        w.hub.on_host(a, w.now);
        assert_eq!(*heard.lock().unwrap(), [Verdict::Run]);
        assert!(w.hub.sessions[&id].pending.is_empty(), "no card");
    }

    #[test]
    fn a_change_asks_the_user_and_runs_on_allow() {
        let mut w = World::new(scratch());
        let id = running(&mut w);
        w.seen();
        let (a, heard) = ask(501, "systemctl --user restart nonexistent-xyz.service", true, 1);
        w.hub.on_host(a, w.now);
        assert_eq!(*heard.lock().unwrap(), [Verdict::Asking("systemctl --user restart nonexistent-xyz.service".into())]);
        let seen = w.seen();
        let Some(Item::Agent { event: Event::Approval(card) }) = seen.last().map(|e| e.item.clone()) else { panic!("{seen:?}") };
        assert!(card.id.starts_with(PREFIX));
        assert_eq!(card.tool, Tool::Command { command: "systemctl --user restart nonexistent-xyz.service".into(), cwd: Some("/home/u".into()) });
        assert_eq!(w.hub.list()[0].state, State::Waiting);
        let Message::Attached { pending, .. } = w.ask(Request::Attach { id, after: 99 }) else { panic!() };
        assert_eq!(pending, std::slice::from_ref(&card.id), "a window coming later sees it waiting");
        assert_eq!(w.ask(Request::Answer { id, approval: card.id.clone(), decision: Decision::Allow }), Message::Ok);
        assert_eq!(heard.lock().unwrap().last(), Some(&Verdict::Run));
        assert!(w.fakes.lock().unwrap().answers.is_empty(), "the CLI is not told: it did not ask");
        assert!(w.seen().iter().any(|e| e.item == Item::Answered { approval: card.id.clone(), decision: Decision::Allow }));
    }

    #[test]
    fn a_denied_command_is_refused_and_allow_session_lets_the_same_line_through() {
        let mut w = World::new(scratch());
        let id = running(&mut w);
        let (a, heard) = ask(501, "systemctl --user stop x", true, 1);
        w.hub.on_host(a, w.now);
        let approval = w.hub.sessions[&id].pending[0].clone();
        w.ask(Request::Answer { id, approval, decision: Decision::Deny });
        assert_eq!(heard.lock().unwrap().last(), Some(&Verdict::Refused(denied().into())));

        let (a, _) = ask(501, "systemctl --user restart x", true, 2);
        w.hub.on_host(a, w.now);
        let approval = w.hub.sessions[&id].pending[0].clone();
        w.ask(Request::Answer { id, approval, decision: Decision::AllowSession });
        let (a, heard) = ask(501, "systemctl --user restart x", true, 3);
        w.hub.on_host(a, w.now);
        assert_eq!(*heard.lock().unwrap(), [Verdict::Run], "the same line, allowed for the session");
        let (a, heard) = ask(501, "systemctl --user restart y", true, 4);
        w.hub.on_host(a, w.now);
        assert!(matches!(heard.lock().unwrap()[0], Verdict::Asking(_)), "another line asks");
    }

    #[test]
    fn a_command_the_user_allowed_when_the_cli_asked_is_not_asked_again() {
        let mut w = World::new(scratch());
        let id = running(&mut w);
        let bash = |id: &str, command: &str| Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: command.into(), cwd: None }, reason: None });
        w.agent(bash("r1", "systemctl --user restart x"));
        w.ask(Request::Answer { id, approval: "r1".into(), decision: Decision::Allow });
        let (a, heard) = ask(501, "systemctl --user restart x", true, 1);
        w.hub.on_host(a, w.now);
        assert_eq!(*heard.lock().unwrap(), [Verdict::Run], "one question, the CLI's");
        assert!(w.hub.sessions[&id].pending.is_empty(), "no second card");
        let (a, heard) = ask(501, "systemctl --user restart x", true, 2);
        w.hub.on_host(a, w.now);
        assert!(matches!(heard.lock().unwrap()[0], Verdict::Asking(_)), "allowed once");

        let (a, _) = ask(501, "systemctl --user stop y", true, 3);
        w.hub.host_gone(2, w.now);
        w.agent(bash("r2", "systemctl --user stop y"));
        w.ask(Request::Answer { id, approval: "r2".into(), decision: Decision::Deny });
        w.hub.on_host(a, w.now);
        assert!(w.hub.sessions[&id].pending.iter().any(|p| p.starts_with(PREFIX)), "denied in the CLI: the door asks");
    }

    #[test]
    fn a_client_that_leaves_withdraws_its_question() {
        let mut w = World::new(scratch());
        let id = running(&mut w);
        let (a, _) = ask(501, "systemctl --user restart x", true, 7);
        w.hub.on_host(a, w.now);
        let approval = w.hub.sessions[&id].pending[0].clone();
        w.seen();
        w.hub.host_gone(7, w.now);
        assert!(w.hub.sessions[&id].pending.is_empty());
        assert_eq!(w.hub.list()[0].state, State::Working, "back to work");
        assert_eq!(w.seen().last().map(|e| e.item.clone()), Some(Item::Answered { approval: approval.clone(), decision: Decision::Deny }), "the card goes away");
        assert!(matches!(w.ask(Request::Answer { id, approval, decision: Decision::Allow }), Message::Error { .. }));
    }

    #[test]
    fn a_question_about_a_command_outlives_the_turn_and_is_still_answered() {
        let mut w = World::new(scratch());
        let id = running(&mut w);
        w.agent(crate::hub::world::approval("r1"));
        let (a, heard) = ask(501, "systemctl --user restart x", true, 1);
        w.hub.on_host(a, w.now);
        let approval = w.hub.sessions[&id].pending[1].clone();
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.sessions[&id].pending, std::slice::from_ref(&approval), "the CLI's own question ends with its turn, the door's does not");
        assert_eq!(w.hub.list()[0].state, State::Waiting);
        assert_eq!(w.ask(Request::Answer { id, approval, decision: Decision::Allow }), Message::Ok);
        assert_eq!(heard.lock().unwrap().last(), Some(&Verdict::Run), "the caller does not hang");
        assert_eq!(w.hub.list()[0].state, State::Idle, "the turn is over: back to rest, not to work");
        assert_eq!(w.hub.next_deadline(), Some(w.now + crate::hub::agents::IDLE_SLEEP), "no watchdog for a turn that ended");

        // A command sent to the background asks after its turn: answered, the agent rests again.
        let (a, heard) = ask(501, "systemctl --user stop x", true, 2);
        w.hub.on_host(a, w.now);
        assert_eq!(w.hub.list()[0].state, State::Waiting);
        let approval = w.hub.sessions[&id].pending[0].clone();
        assert_eq!(w.ask(Request::Answer { id, approval, decision: Decision::Deny }), Message::Ok);
        assert_eq!(heard.lock().unwrap().last(), Some(&Verdict::Refused(denied().into())));
        assert_eq!(w.hub.list()[0].state, State::Idle);
    }

    #[test]
    fn a_dispatcher_hears_its_task_wait_for_a_command() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id: t } = w.ask(Request::Create { provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Default::default(), parent: Some(d) }) else { panic!() };
        w.fakes.lock().unwrap().pid = Some(500);
        w.ask(Request::say(t, "перезапусти x"));
        let (a, _) = ask(501, "systemctl --user restart x", true, 1);
        w.hub.on_host(a, w.now);
        let brief = w.hub.sessions[&t].update_line();
        assert!(brief.contains("systemctl --user restart x"), "{brief}");
    }
}
