// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Making way for the service's restart ([`Request::Drain`], the client's
//! side in [`nova_agent::drain`]): the moment nothing holds the service is
//! decided here, on the hub's thread, together with the gate on new turns,
//! so no message slips in between «free» and the restart (2026-11-17: a
//! dispatcher told its task in the very second `wait-idle` said free, and
//! the restart cut that turn).
//!
//! What holds the service ([`Hub::holding`]): a session at work or waiting
//! for the person, a voice talk with it («Разговор», on a dispatcher or a
//! chat's voice, its microphone on or paused), a chat's voice awake, and
//! an idle agent whose CLI still runs something in the background — a
//! command (a shell under it, [`nova_agent::tree`]) or a job it told of and
//! not of its end ([`nova_agent::Event::Job`]). That last one matters
//! twice: the restart would kill the work, and its end starts a turn of
//! the CLI's own (2026-11-17, task 544), which the gate below cannot hold
//! back — the service does not start it. Its end wakes the hub (the CLI's
//! job event and turn); a CLI that says nothing of a command's end is
//! looked at again when its idle agent's sleep is due ([`super::agents`]).
//! Once none is left and a connection asked, it is told
//! [`Message::Drained`], and while it lasts every message to an agent
//! waits in the queue of [`super::queue`] — kept over the restart by
//! [`super::promises`], sent by the next service at its first tick. When
//! that connection ends with the service still here (the restart failed,
//! its waiter was stopped), the messages go at once. Driven by the
//! requests and the agents' events, like everything in the hub: nothing
//! ticks while it waits.
//!
//! [`Request::Drain`]: nova_agent::wire::Request::Drain
//! [`Message::Drained`]: nova_agent::wire::Message::Drained

use super::Hub;
use crate::server::Client;
use nova_agent::{
    drain::BUSY,
    wire::{Item, Message, Role, State},
    Event,
};
use std::{cell::OnceCell, time::Instant};

/// One `/proc` snapshot for a whole count, read only once an agent's
/// commands are asked ([`nova_agent::tree::snapshot`]).
#[derive(Default)]
struct Procs(OnceCell<Vec<nova_agent::tree::Proc>>);

impl Procs {
    fn get(&self) -> &[nova_agent::tree::Proc] {
        self.0.get_or_init(nova_agent::tree::snapshot)
    }
}

/// Who asked to make way for a restart.
#[derive(Default)]
pub(super) struct Drain {
    /// Asked, not told yet: something still holds the service.
    asking: Vec<Client>,
    /// Told: while any of them is connected, no new turn starts.
    drained: Vec<u64>,
}

impl Hub {
    /// `client` asks to make way for a restart; it is told at once if
    /// nothing holds the service ([`Hub::drain_check`] after the request).
    /// `now`: only if nothing does now, refused else.
    pub(super) fn ask_drain(&mut self, client: &Client, now: bool) -> Result<Message, String> {
        let holding = self.holding();
        if now && holding > 0 {
            return Err(format!("{BUSY}: {holding}"));
        }
        if !self.drain.asking.iter().any(|c| c.id == client.id) && !self.drain.drained.contains(&client.id) {
            self.drain.asking.push(client.clone());
        }
        Ok(Message::Ok)
    }

    /// What a restart of the service would cut now: sessions at work or
    /// waiting for the person, talking by voice, a chat's voice awake, an
    /// idle CLI's background work. The one count of it: the drain waits on
    /// it, and [`Request::Holding`] tells it (`nova-ctl agent busy`, #1824).
    ///
    /// [`Request::Holding`]: nova_agent::wire::Request::Holding
    pub(crate) fn holding(&self) -> usize {
        let procs = Procs::default();
        self.sessions.values().filter(|s| s.holds_by_its_state() || s.commands_in(&procs) > 0).count()
    }

    /// Whether anything holds the service ([`Hub::holding`] > 0), asked
    /// after every message the hub takes in while a restart waits: what the
    /// sessions' own state tells first, and `/proc` — once for all, and only
    /// if nothing else holds (#1854). Read per session per message, it took
    /// the hub's whole thread with thirty idle CLIs, and the windows got
    /// their journals, the agents' words and their switches late.
    fn held(&self) -> bool {
        if self.sessions.values().any(super::Slot::holds_by_its_state) {
            return true;
        }
        let procs = Procs::default();
        self.sessions.values().any(|s| s.commands_in(&procs) > 0)
    }

    /// A restart was made way for: no new turn starts.
    pub(super) fn draining(&self) -> bool {
        !self.drain.drained.is_empty()
    }

    /// Tell those who asked that the service is free, once it is; from here
    /// on new turns wait ([`Hub::must_wait`]). Called after every message
    /// the hub takes in ([`Hub::tick`]).
    pub(super) fn drain_check(&mut self) {
        if self.drain.asking.is_empty() || self.held() {
            return;
        }
        let line = serde_json::to_string(&Message::Drained).unwrap_or_default();
        for client in std::mem::take(&mut self.drain.asking) {
            if client.send(line.clone()) {
                tracing::info!(client = client.id, "nothing holds the service: new turns wait for its restart");
                self.drain.drained.push(client.id);
            }
        }
    }

    /// Client `client` is gone. One the service was drained for, gone while
    /// the service still runs: its restart did not come, the turns waiting go.
    pub(super) fn drain_gone(&mut self, client: u64, now: Instant) {
        self.drain.asking.retain(|c| c.id != client);
        let was = self.draining();
        self.drain.drained.retain(|&c| c != client);
        if was && !self.draining() {
            tracing::info!(waiting = self.held.len(), "the restart made way for did not come: the turns that wait go");
            self.release_held(now);
        }
    }
}

impl super::Slot {
    /// What holds the service of this session without `/proc`: at work or
    /// waiting for the person, talking by voice, a chat's voice awake, a
    /// job its CLI told of and not of its end, or that end not answered yet.
    fn holds_by_its_state(&self) -> bool {
        matches!(self.info.state, State::Working | State::Waiting)
            || self.talk.on()
            || (self.info.role == Role::Companion && self.info.state != State::Asleep)
            // Work its CLI runs on by itself between turns (a build sent to the background, a
            // subagent): the restart would kill it, and its end starts a turn of the CLI's own,
            // which no gate here holds back.
            || self.jobs_running() > 0
            || self.job_end_unanswered()
    }

    /// The commands (shells) under its agent, read from `procs`.
    fn commands_in(&self, procs: &Procs) -> usize {
        self.agent.as_ref().map_or(0, |a| a.commands_among(procs.get()))
    }

    /// Its idle CLI was told a background job's end and has not answered
    /// it yet: Claude Code does with a turn of its own, whose first event
    /// comes after the job's (the model's first words, seconds later). One
    /// that ends with no turn (a resumed CLI's empty answer) holds until
    /// the idle agent sleeps: later, never cut.
    pub(super) fn job_end_unanswered(&self) -> bool {
        if self.agent.is_none() || self.info.state != State::Idle {
            return false;
        }
        for entry in self.journal.entries().iter().rev() {
            match &entry.item {
                Item::Agent { event: Event::TurnFinished { .. } | Event::Started { .. } } => return false,
                Item::Agent { event: Event::Job(job) } if !job.state.running() => return true,
                _ => {}
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use crate::server::Client;
    use nova_agent::{
        wire::{Item, Message, Request, State},
        Autonomy, Event,
    };
    use std::sync::mpsc::{sync_channel, Receiver};

    /// The installer's waiter: a connection of its own, and what it hears.
    fn waiter(id: u64) -> (Client, Receiver<String>) {
        let (tx, rx) = sync_channel(64);
        (Client::new(id, tx, None), rx)
    }

    fn drained(rx: &Receiver<String>) -> bool {
        rx.try_iter().any(|l| l.lines().any(|l| serde_json::from_str::<Message>(l).ok() == Some(Message::Drained)))
    }

    fn state(w: &World, id: u64) -> State {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap().state
    }

    fn dispatcher(w: &mut World) -> u64 {
        match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        }
    }

    /// The case of 2026-11-17: the service free, the installer about to
    /// restart it, and in that very moment a message to an agent. Before,
    /// its turn started and the restart cut it; now it waits for the next
    /// service, which sends it — nothing cut, nothing lost.
    #[test]
    fn a_message_after_the_free_moment_waits_for_the_restart_and_goes_after_it() {
        let mut w = World::new(scratch());
        let id = w.create();
        let (installer, heard) = waiter(70);
        assert_eq!(w.ask_as(&installer, Request::Drain { now: false }), Message::Ok);
        assert!(drained(&heard), "free at once: told so");
        assert_eq!(w.ask(Request::say(id, "сделай это")), Message::Ok, "the message is taken");
        assert_eq!(state(&w, id), State::Asleep, "but no turn starts: the restart would cut it");
        assert_eq!(w.hub.holding(), 0);
        let mut w = w.restart();
        w.later(std::time::Duration::from_millis(1));
        assert_eq!(state(&w, id), State::Working, "the next service sends it at its first tick");
        let entries = w.hub.sessions[&id].journal.entries();
        let said = entries.iter().filter(|e| matches!(&e.item, Item::User { text, .. } if text == "сделай это")).count();
        assert_eq!(said, 1, "said once");
        assert!(!entries.iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Error(_) })), "and no turn was cut");
    }

    #[test]
    fn work_holds_the_drain_and_its_end_lets_it() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert_eq!(w.ask(Request::say(id, "работай")), Message::Ok);
        let (installer, heard) = waiter(70);
        let Message::Error { message } = w.ask_as(&installer, Request::Drain { now: true }) else { panic!("busy now") };
        assert_eq!(message, "busy now: 1", "asked for now: refused, with how many hold it");
        assert_eq!(w.ask_as(&installer, Request::Drain { now: false }), Message::Ok);
        assert!(!drained(&heard), "an agent at work holds it");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(drained(&heard), "told the moment the turn ended");
        assert!(w.hub.draining());
    }

    /// #1854 (2026-11-17): while a restart waited, every message the hub
    /// took in — each word of an agent's answer, a window asking for a
    /// journal, the «Автопилот» switch — asked every idle CLI for its
    /// commands, a read of `/proc` each: with thirty idle CLIs the hub's
    /// thread was busy all the time, and the windows got everything late.
    /// A session at work holds the service already: nobody is asked then,
    /// and the words go as they come.
    #[test]
    fn a_waiting_restart_does_not_read_proc_for_every_message() {
        let mut w = World::new(scratch());
        for _ in 0..5 {
            let idle = w.create();
            w.ask(Request::say(idle, "привет"));
            w.agent(Event::TurnFinished { ok: true, error: None });
            assert_eq!(state(&w, idle), State::Idle);
        }
        let working = w.create();
        w.ask(Request::say(working, "работай"));
        let (installer, heard) = waiter(70);
        assert_eq!(w.ask_as(&installer, Request::Drain { now: false }), Message::Ok);
        w.fakes.lock().unwrap().commands_asked = 0;
        for word in ["Разбор ", "потребует ", "воспроиз", "ведения"] {
            w.agent(Event::Text { id: "t1".into(), delta: word.into() });
        }
        assert_eq!(w.fakes.lock().unwrap().commands_asked, 0, "the words of a turn at work read no /proc");
        assert!(!drained(&heard), "the turn at work holds the restart");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(drained(&heard), "free when the turn ends: the idle CLIs are asked then");
    }

    /// Asked how many hold it, the service still counts an idle CLI's
    /// command; nothing is held by the commands of none.
    #[test]
    fn holding_counts_an_idle_command_when_nothing_else_holds() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "собери"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.holding(), 0);
        w.fakes.lock().unwrap().commands = 1;
        assert_eq!(w.hub.holding(), 1, "a shell under the idle CLI holds it");
        assert!(w.hub.held());
        w.fakes.lock().unwrap().commands = 0;
        assert!(!w.hub.held());
    }

    /// A restart that did not come (it failed, the waiter was stopped): the
    /// messages that waited go at once, with the service that kept them.
    /// Task 544 of 2026-11-17: idle between turns, its CLI still running a
    /// command in the background. The service looked free, yet the restart
    /// would have killed the command, and the command's end started a turn
    /// of the CLI's own that no gate holds back. It holds the drain now:
    /// while it runs, through the CLI's own turn on its end, until that
    /// turn is over.
    #[test]
    fn a_command_an_idle_agent_left_in_the_background_holds_until_its_end_is_answered() {
        use nova_agent::{Job, JobKind, JobState};
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "собери в фоне"));
        let job = |state| Event::Job(Job { id: "b1".into(), kind: JobKind::Command, title: "cargo build".into(), state, call: None, steps: 0, output: None });
        w.agent(job(JobState::Running));
        w.fakes.lock().unwrap().commands = 1;
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(state(&w, id), State::Idle, "its turn is over");
        let (installer, heard) = waiter(70);
        let Message::Error { message } = w.ask_as(&installer, Request::Drain { now: true }) else { panic!("busy now") };
        assert_eq!(message, "busy now: 1", "the command in the background holds it");
        w.ask_as(&installer, Request::Drain { now: false });
        assert!(!drained(&heard), "not while it runs");
        // It ends: the shell goes, the CLI tells the job's end and answers it with a turn of its own.
        w.fakes.lock().unwrap().commands = 0;
        w.agent(job(JobState::Done));
        assert!(!drained(&heard), "its end told, the CLI's own turn on it is still to come");
        w.agent(Event::TurnStarted);
        assert!(!drained(&heard), "and holds while it runs");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert!(drained(&heard), "free once the CLI's own turn on it is over");
    }

    /// #1824: `nova-ctl agent busy` said 0 while `when-idle --now` refused
    /// for an idle CLI's background job. [`Request::Holding`] answers the
    /// drain's own count at every step, and asking it gates nothing.
    #[test]
    fn holding_is_told_as_the_drain_counts_it_and_gates_nothing() {
        use nova_agent::{Job, JobKind, JobState};
        let mut w = World::new(scratch());
        let id = w.create();
        let (installer, _heard) = waiter(70);
        let agree = |w: &mut World, want: usize, step: &str| {
            assert_eq!(w.ask_as(&installer, Request::Holding), Message::Holding { holding: want }, "{step}: told");
            let refused = format!("busy now: {want}");
            match w.ask_as(&installer, Request::Drain { now: true }) {
                Message::Error { message } => assert_eq!(message, refused, "{step}: the drain's count"),
                ok => assert_eq!(want, 0, "{step}: the drain took it ({ok:?})"),
            }
        };
        w.ask(Request::say(id, "собери в фоне"));
        let job = |state| Event::Job(Job { id: "b1".into(), kind: JobKind::Command, title: "cargo build".into(), state, call: None, steps: 0, output: None });
        w.agent(job(JobState::Running));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(state(&w, id), State::Idle);
        agree(&mut w, 1, "the job runs, its CLI idle");
        w.agent(job(JobState::Done));
        agree(&mut w, 1, "its end told, not answered");
        assert!(!w.hub.draining() && w.hub.drain.asking.is_empty(), "asking gated nothing, waits for nothing");
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        agree(&mut w, 0, "the CLI's own turn on it over");
    }

    #[test]
    fn a_waiter_gone_without_a_restart_lets_the_turns_go() {
        let mut w = World::new(scratch());
        let id = w.create();
        let (installer, heard) = waiter(70);
        w.ask_as(&installer, Request::Drain { now: false });
        assert!(drained(&heard));
        w.ask(Request::say(id, "сделай это"));
        assert_eq!(state(&w, id), State::Asleep);
        w.hub.drop_client(installer.id);
        assert!(!w.hub.draining());
        assert_eq!(state(&w, id), State::Working, "it went");
    }

    /// Bug 2 of 2026-11-17: a voice talk with a dispatcher between its
    /// turns held nothing (`wait-idle` counted chats' voices only), and the
    /// restart could cut the talk. It holds now, paused too, until it ends.
    #[test]
    fn a_voice_talk_with_a_dispatcher_holds_between_its_turns() {
        let mut w = World::new(scratch());
        let id = dispatcher(&mut w);
        assert_ne!(state(&w, id), State::Working, "between its turns");
        assert_eq!(w.ask(Request::Talk { id, on: true, paused: false }), Message::Ok);
        assert_eq!(w.hub.holding(), 1, "the talk holds the service");
        assert!(w.hub.list().iter().any(|i| i.id == id && i.talk), "and every client sees it ([`SessionInfo::talk`])");
        let (installer, heard) = waiter(70);
        w.ask_as(&installer, Request::Drain { now: false });
        assert!(!drained(&heard), "no restart in the middle of a talk");
        assert_eq!(w.ask(Request::Talk { id, on: true, paused: true }), Message::Ok);
        assert!(!drained(&heard), "a pause is a talk still");
        assert_eq!(w.ask(Request::Talk { id, on: false, paused: false }), Message::Ok);
        assert!(drained(&heard), "the talk over, it is told");
        assert!(!w.hub.list().iter().any(|i| i.talk));
    }

    #[test]
    fn a_talks_window_gone_ends_its_hold() {
        let mut w = World::new(scratch());
        let id = dispatcher(&mut w);
        w.ask(Request::Talk { id, on: true, paused: false });
        let window = w.client.id;
        w.hub.drop_client(window);
        assert_eq!(w.hub.holding(), 0);
        assert!(!w.hub.list().iter().any(|i| i.talk));
    }

    #[test]
    fn a_talk_on_does_not_outlive_the_service() {
        let mut w = World::new(scratch());
        let id = dispatcher(&mut w);
        w.ask(Request::Talk { id, on: true, paused: false });
        let w = w.restart();
        assert!(w.hub.list().iter().all(|i| !i.talk), "the window talks again with the new service, if at all");
        assert_eq!(w.hub.holding(), 0);
    }
}
