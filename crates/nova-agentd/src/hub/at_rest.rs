// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether an agent at rest may have its CLI stopped now — for new
//! settings, a key the server refused, a digest, the Remote Control switch:
//! not while work it left in the background runs on (a command, a
//! subagent, [`Slot::background`]), nor while the CLI is about to answer
//! the end of one with a turn of its own. One place for every path that
//! stops an idle CLI (#1816): a subagent runs inside its CLI with no
//! shell under it, so counting shells alone killed it.

use super::Slot;

impl Slot {
    /// Stopping its CLI now cuts nothing it runs on by itself: no work in
    /// the background, no job's end it has yet to answer. Waiting for it is
    /// event-driven: the job's end is an event of the CLI, and the turn it
    /// answers it with ends in [`Slot::journal`], which stops it then.
    pub(super) fn may_stop(&self) -> bool {
        self.background() == 0 && !self.job_end_unanswered()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request, State},
        Event, Job, JobKind, JobState, Provider,
    };

    /// A subagent Claude Code runs in the background: its CLI tells of it, no shell under it.
    pub(in crate::hub) fn subagent(state: JobState) -> Event {
        Event::Job(Job { id: "a1".into(), kind: JobKind::Agent, title: "explore".into(), state, call: None, steps: 0, output: None })
    }

    /// The subagent ends: its CLI tells so and answers it with a turn of its own.
    pub(in crate::hub) fn subagent_ends(w: &mut World) {
        w.agent(subagent(JobState::Done));
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
    }

    fn configure(w: &mut World, id: u64) {
        assert_eq!(w.ask(Request::Configure { id, model: Some("opus".into()), autonomy: None }), Message::Ok);
    }

    /// An idle chat whose turn left a subagent in the background.
    fn idle_with_a_subagent(w: &mut World) -> u64 {
        let id = w.create();
        w.ask(Request::say(id, "исследуй в фоне"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(subagent(JobState::Running));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().commands, 0, "no shell under the CLI");
        id
    }

    #[test]
    fn new_settings_of_an_idle_agent_wait_for_its_subagent_and_its_answer() {
        let mut w = World::new(scratch());
        let id = idle_with_a_subagent(&mut w);
        configure(&mut w, id);
        assert_eq!(w.hub.list()[0].state, State::Idle, "the subagent goes on: its CLI is not stopped");
        // Its end told, the CLI's own turn not begun: asked again, it still waits.
        w.agent(subagent(JobState::Done));
        configure(&mut w, id);
        assert_eq!(w.hub.list()[0].state, State::Idle, "the CLI is about to answer its subagent");
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.list()[0].state, State::Asleep, "its answer given, it takes the new settings");
        w.ask(Request::say(id, "дальше"));
        let fakes = w.fakes.lock().unwrap();
        assert_eq!((fakes.configs.len(), fakes.configs[1].model.as_deref()), (2, Some("opus")));
    }

    #[test]
    fn settings_asked_during_a_turn_do_not_stop_its_end_while_a_subagent_runs() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "исследуй в фоне"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        configure(&mut w, id);
        w.agent(subagent(JobState::Running));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.list()[0].state, State::Idle, "the turn's end leaves the subagent running");
        subagent_ends(&mut w);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "then it takes them");
    }

    #[test]
    fn a_refused_key_waits_for_the_subagent_before_the_restart() {
        let mut w = World::new(scratch());
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        w.ask(Request::say(id, "исследуй в фоне"));
        w.resolved();
        w.agent(subagent(JobState::Running));
        w.agent(Event::TurnFinished { ok: false, error: Some("Failed to authenticate. API Error: 401".into()) });
        assert_eq!(w.hub.list()[0].state, State::Idle, "the subagent goes on");
        subagent_ends(&mut w);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "then the CLI with the old key goes");
    }
}
