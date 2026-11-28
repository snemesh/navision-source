// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Agents' lives: starting a CLI, taking its events in, stopping it when
//! idle, and the deadlines the hub's thread sleeps until.
//!
//! An agent CLI runs only while it is needed: the first message starts it,
//! and after [`IDLE_SLEEP`] without work it is stopped — unless work
//! it sent to the background (a command, a subagent) still runs. The next message
//! starts it again with the agent's own session id, so the conversation
//! goes on where it stopped, also after the service itself restarts or the
//! CLI crashes. A working agent that says nothing for [`WATCHDOG`], with no
//! command under it, is journaled as stalled ([`Event::Stalled`]), once per
//! turn; it is not stopped (a model can think long). One that does not end
//! its turn within [`STOP_ACK`] of «Стоп» is stopped ([`super::interrupt`]).

mod event;
mod follow;
mod preparing;

pub use preparing::{Prepared, StartingInput};
pub(super) use preparing::{SettingsStore, settings_store};

pub use follow::Credit;
use super::{Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    wire::{Item, NoticeKind, Role, State},
    Config, Decision, Event, Limits, Picture, Session,
};
use std::{
    io,
    sync::mpsc::{Receiver, Sender},
    time::{Duration, Instant},
};

/// An idle agent is stopped after this long without work.
pub const IDLE_SLEEP: Duration = Duration::from_secs(15 * 60);
/// A working agent this long silent gets a notice in the chat.
pub const WATCHDOG: Duration = Duration::from_secs(5 * 60);
/// How long «Стоп» waits for the agent to end its turn before the service
/// stops its process ([`super::interrupt`]). An ack, not work: every CLI
/// ends a turn it is told to stop within a second or two (Claude Code's
/// `interrupt`, Codex's `turn/interrupt`, ACP's `session/cancel`); thirty
/// seconds leave room for a loaded machine. When it fires, the agent read
/// the stop and did nothing (task 541, 18.11: «Стоп» left a stalled turn
/// running): the turn ends with words saying so, and the next message
/// starts the agent again on its own session.
pub const STOP_ACK: Duration = Duration::from_secs(30);


/// A running agent CLI ([`Session`]; a stand-in in tests).
pub trait Agent: Send {
    /// A placeholder while filesystem discovery prepares this start.
    fn preparing(&self) -> bool { false }
    /// The synchronous test facade preserves request start order; detached
    /// tests still apply arbitrary completion order, as the actor does.
    #[cfg(test)]
    fn preparation_order(&self) -> u64 { 0 }
    /// Messages and rewinds accepted by the placeholder, in request order.
    fn prepared_input(&self) -> Vec<StartingInput> { Vec::new() }
    /// A user message, with the pictures that go inside it.
    fn say(&self, text: &str, pictures: &[Picture]) -> io::Result<()>;
    /// A user message into the running turn ([`nova_agent::follow`]);
    /// `Ok(false)`: it cannot now, nothing was sent.
    fn steer(&self, text: &str, pictures: &[Picture]) -> io::Result<bool> {
        let _ = (text, pictures);
        Ok(false)
    }
    /// A note of the service's into the running turn
    /// ([`nova_agent::Protocol::note`]); `Ok(false)`: it cannot now.
    fn note(&self, text: &str) -> io::Result<bool> {
        let _ = text;
        Ok(false)
    }
    fn answer(&self, approval: &str, decision: Decision) -> io::Result<()>;
    /// Answers to a question with options ([`nova_agent::question`]).
    fn reply(&self, approval: &str, answers: &[String]) -> io::Result<()>;
    fn interrupt(&self) -> io::Result<()>;
    /// Its process (in a cage: bubblewrap's), which the commands it runs
    /// descend from ([`super::host`]).
    fn pid(&self) -> Option<u32> {
        None
    }
    /// How many commands run under it now ([`nova_agent::tree`]): one it
    /// sent to the background outlives its turn.
    fn commands(&self) -> usize {
        0
    }
    /// [`Agent::commands`] read from `procs`, one `/proc` snapshot taken
    /// for many agents at once ([`super::drain`], #1854).
    fn commands_among(&self, procs: &[nova_agent::tree::Proc]) -> usize {
        let _ = procs;
        self.commands()
    }
    /// Ask it for `control` ([`Session::control`]); `Ok(false)`: it cannot
    /// while it runs.
    fn control(&self, control: &nova_agent::Control) -> io::Result<bool> {
        let _ = control;
        Ok(false)
    }
}

impl Agent for Session {
    fn say(&self, text: &str, pictures: &[Picture]) -> io::Result<()> {
        if pictures.is_empty() {
            Session::say(self, text)
        } else {
            Session::say_pictures(self, text, pictures)
        }
    }
    fn note(&self, text: &str) -> io::Result<bool> {
        Session::note(self, text)
    }
    fn steer(&self, text: &str, pictures: &[Picture]) -> io::Result<bool> {
        Session::steer(self, text, pictures)
    }
    fn answer(&self, approval: &str, decision: Decision) -> io::Result<()> {
        Session::answer(self, approval, decision)
    }
    fn reply(&self, approval: &str, answers: &[String]) -> io::Result<()> {
        Session::reply(self, approval, answers)
    }
    fn interrupt(&self) -> io::Result<()> {
        Session::interrupt(self)
    }
    fn pid(&self) -> Option<u32> {
        Some(Session::pid(self))
    }
    fn commands(&self) -> usize {
        nova_agent::tree::running_below(Session::pid(self))
    }
    fn commands_among(&self, procs: &[nova_agent::tree::Proc]) -> usize {
        nova_agent::tree::commands_below(Session::pid(self), procs)
    }
    fn control(&self, control: &nova_agent::Control) -> io::Result<bool> {
        Session::control(self, control)
    }
}

/// Starts an agent for a session of a role: the agent and its events.
/// Called on the actor for a chat's agent, on its own thread for a side
/// one ([`Hub::on_the_side_then`]).
pub type Starter = std::sync::Arc<dyn Fn(Config, Role) -> io::Result<(Box<dyn Agent>, Receiver<Event>)> + Send + Sync>;

/// The last word on an agent's config before [`Starter`] starts it, off the
/// actor (the startup executor, a side agent's thread): NovaOS's tools, its
/// cage and account, and the CLI's own files on that very environment
/// ([`nova_agent::Session::prepare`]). An error refuses the start, and the
/// user reads it.
pub type Ready = std::sync::Arc<dyn Fn(&mut Config, Role) -> Result<(), String> + Send + Sync>;

impl Hub {
    /// An event of session `id`'s agent of `generation`: the session's
    /// state takes it ([`Slot::take`]), the journal keeps it
    /// ([`Slot::journal`]), and who should hear of it hears ([`Hub::tell_event`]).
    pub fn on_event(&mut self, id: u64, generation: u32, mut event: Event, now: Instant) {
        // Where it is published, and what was said or answered there ([`super::published`]).
        if self.published(id, generation, &event, now) {
            return;
        }
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if generation != slot.generation || slot.agent.is_none() {
            return;
        }
        slot.quiet_since = now;
        // An answer said aloud to it is taken once it goes on ([`super::voiced_asks`]).
        self.voiced_heard(id, &event);
        // What its thread has of its instructions ([`super::renew`]).
        if self.instructed(id, &event) {
            return;
        }
        // A voice that cannot answer says so, and the person's words go on ([`super::voice_down`]).
        self.voice_hears(id, &event, now);
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        // How full its context is, of the window in effect ([`super::context`]),
        // for compacting it ahead of the end ([`super::compact`]).
        if let Event::Context(c) = &mut event {
            if let Some((key, model)) = slot.compact.window.heard(c) {
                super::context::keep(&self.store, super::context::file(&slot.journal.path()), key, model);
            }
        }
        slot.compact.heard(&event);
        // A conversation its CLI no longer has goes on in a new one ([`super::lost`]).
        let mut nothing_to_lose = false;
        if let Event::Lost { session } = &event {
            let session = session.clone();
            if slot.is_lost(&event) {
                self.on_lost(id, &session, now);
                return;
            }
            nothing_to_lose = true;
            event = super::lost::nothing_to_lose(&session);
        }
        slot.is_lost(&event);
        // «Охрана» looks at the step before it is journaled, and tells after it.
        let seen = self.guard.look(&slot.info, slot.project.as_ref(), &event, &self.models);
        let news = slot.news(&event);
        let limited = match event {
            Event::Limited { resets_at } => Some(resets_at),
            _ => None,
        };
        // Its first tool may be told by the talk's quick voice ([`super::quick`]).
        let started = match &event {
            Event::ToolStarted { tool, .. } => Some(tool.clone()),
            _ => None,
        };
        // A secretary's marks of the thoughts it tells are the service's, never shown or spoken ([`super::thoughts`]).
        if slot.info.voice_of.is_some() {
            match &mut event {
                Event::TurnStarted => slot.thoughts.turn_started(),
                Event::Text { id, delta } => *delta = slot.thoughts.text(id, delta),
                _ => {}
            }
        }
        let Some(took) = slot.take(&event) else { return };
        // A turn that did not end well holds what is queued ([`super::follow_up`]).
        let failed = matches!(event, Event::TurnFinished { ok: false, .. }) || took.crashed.is_some();
        if took.save_now {
            self.store.save(&slot.info, false);
        }
        let mut told = slot.journal(event, took.crashed, news);
        let doubt = told.doubt.take();
        // A secretary's new CLI may need the original words after cooldown unloads an unwatched journal.
        let retry = if failed && slot.left_its_limit() { slot.retry_secretary_request() } else { None };
        // Its agent goes with it: the next message starts the CLI afresh.
        if nothing_to_lose {
            slot.stop();
        }
        if told.turn_over {
            slot.keep_observations(&self.store);
            slot.cool();
            // What of it nobody heard is journaled before anything that waited goes ([`super::quick`]).
            self.unheard_rest(id);
            self.thoughts_turn_over(id);
        }
        if let Some(resets_at) = limited {
            self.limited(id, resets_at, now);
        }
        let turn_over = told.turn_over;
        // A chat with no parent to tell began to wait: its dispatcher hears ([`super::decisions`]).
        let waits = told.notice.as_ref().is_some_and(|n| matches!(n.kind, NoticeKind::Asks | NoticeKind::Approval));
        // On autopilot its own question to the person is its to decide, once; asked again, the person
        // sees the persisted wait: a dispatcher has nobody above to tell ([`super::autopilot::own_question`]).
        if turn_over && !failed {
            use super::autopilot::own_question::End;
            match self.own_question(id, now) {
                End::Recover => told.notice = None,
                End::Ask => told.notice = Some(self.sessions[&id].notice(NoticeKind::Asks)),
                End::Ordinary => {}
            }
        }
        if turn_over {
            if let Some(slot) = self.sessions.get_mut(&id) {
                slot.round.handling_updates = false;
                self.store.save(&slot.info, false);
            }
        }
        self.tell_event(id, told, seen, took.heard);
        // A project dispatcher's task's turn is looked at by its observers ([`super::observe`]),
        // a project dispatcher's own turn recorded by its scribe ([`super::scribe`]) and weighed by the
        // observers of its report, the person's goal and its roles ([`super::honesty`]).
        if turn_over {
            self.observe_turn(id, now);
            self.scribe_turn(id, now);
            self.observe_report(id, now);
        }
        if waits {
            self.waits_unseen(id, now);
        }
        if let Some(tool) = started {
            self.quick_act(id, &tool);
        }
        if let Some(doubt) = doubt {
            self.judge_asks(id, doubt);
        }
        if turn_over {
            // Taken before the rest: what the rest sends (a queued
            // message) is a turn of its own, never the user's check.
            let checked = self.close_checked(id);
            self.rested(id, failed, now);
            if let Some(parent) = checked {
                self.close_when_checked(parent, id);
            }
            // Stopped by the limit of a login the chat has left: it goes on, on its own ([`super::login`]).
            self.left_limit_behind(id, retry, now);
        }
    }

    /// Who hears of an event once it is journaled: the dispatcher of a
    /// task, «Охрана»'s findings, the account's limits, the watchers. What
    /// a turn over or an agent gone frees follows in [`Hub::rested`].
    fn tell_event(&mut self, id: u64, told: event::Told, seen: super::guard::Seen, heard: Option<(super::limits::Login, Limits)>) {
        if let Some((parent, line, event)) = told.news {
            self.queue_parent(parent, id, line, Some(event));
        }
        // At rest it is told with the rest of what follows ([`Hub::rested`]).
        if !told.turn_over && self.sessions.get(&id).is_some_and(|s| s.info.state == nova_agent::wire::State::Waiting) {
            self.tell_companion(id);
        }
        self.guarded(id, seen);
        if let Some((login, limits)) = heard {
            self.heard_limits(login, limits);
        }
        if let Some(notice) = told.notice.filter(|n| self.heard_while_snoozed(id, n.kind)) {
            self.tell_notice(notice);
        }
        self.tell_watchers();
    }

    /// When the hub has something to do next without being asked: stop an
    /// idle agent, warn about a silent one, tell a dispatcher the updates
    /// its pace held back, go round a dispatcher's tasks, run a repeat, go
    /// on after the limit. `None`: nothing.
    pub fn next_deadline(&self) -> Option<Instant> {
        let hub = [self.updates_deadline(), self.rounds_deadline(), self.repeats_deadline(), self.promises.wake()];
        let hub = hub.into_iter().chain([self.resumes_deadline(), self.snoozes_deadline(), self.compaction_deadline()]);
        let hub = hub.chain([self.keep_deadline(), self.user_desk_deadline()]);
        self.sessions.values().filter_map(|s| s.deadline(self.remote.on)).chain(hub.flatten()).min()
    }

    /// Do what is due at `now`: stop idle agents, warn about silent ones,
    /// give up on profiles the keyring does not give, tell dispatchers
    /// that may hear their tasks' updates (and the rounds due among them). Runs after every message the
    /// hub takes in, so updates go as soon as a dispatcher is free.
    pub fn tick(&mut self, now: Instant) {
        // What a voice heard and answered meanwhile, in the chat it is about ([`super::voice_feed`]).
        self.voice_feed();
        self.take_up_promises(now);
        self.expire_leases(now);
        let (mut slept, mut stuck) = (Vec::new(), Vec::new());
        let remote_on = self.remote.on;
        for slot in self.sessions.values_mut() {
            if slot.deadline(remote_on).is_none_or(|at| at > now) {
                continue;
            }
            if slot.resolving.is_some() {
                slot.resolve_too_late();
                self.store.save(&slot.info, false);
                slot.cool();
            } else if slot.info.state == State::Idle {
                // What it left running is work: stopping the agent would kill
                // it. A command (a build in the background) is a shell under
                // its CLI; a subagent runs inside the CLI, with none, and is
                // known only by the CLI's word of it ([`Slot::jobs_running`],
                // #1813). Asked again later; the job's end is an event of the
                // CLI, which moves this deadline on ([`Hub::on_event`]).
                // A command the CLI told of and never of its end, with no
                // shell left under it, is over: counted by `/proc` alone
                // ([`Slot::background`]), or it would keep the agent awake
                // and the service's restart waiting for good ([`super::drain`]).
                let running = slot.background();
                if running > 0 {
                    tracing::info!(id = slot.info.id, running, "an idle agent still has work running in the background: it stays");
                    slot.quiet_since = now;
                    continue;
                }
                slot.flush();
                slot.stop();
                self.store.save(&slot.info, false);
                slot.cool();
                slept.push(slot.info.id);
            } else if slot.stop_asked.is_some_and(|at| at + STOP_ACK <= now) {
                // «Стоп» was not answered with the turn's end ([`super::interrupt`]).
                stuck.push(slot.info.id);
            } else if slot.commands() > 0 {
                // A long command (a build, a wait for CI) is work, not
                // silence: the watchdog looks again later.
                slot.quiet_since = now;
            } else {
                // No progress, said as a fact of its own, not an error: why is not known.
                slot.warned = true;
                slot.record(Item::Agent { event: Event::Stalled });
            }
        }
        if !slept.is_empty() {
            tracing::info!(n = slept.len(), "idle agents stopped");
        }
        for id in stuck {
            self.stop_unanswered(id, now);
        }
        // Asleep, a dispatcher's conversation is compacted at no cost to the talk ([`super::compact`]).
        for id in slept {
            self.compact_asleep(id);
        }
        self.compactions_due(now);
        // Before a round: it counts only the waits still held ([`super::decisions::repeat`]).
        self.forget_ended_waits();
        self.go_round(now);
        self.run_repeats(now);
        self.deliver_returned(now);
        self.run_resumes(now);
        self.wake_snoozed(now);
        // Kept chats whose CLI is gone ([`super::remote_keep`]).
        self.keep_up(now);
        self.settle_endings();
        self.deliver(now);
        // Free now, a restart asked for is made way for ([`super::drain`]).
        self.drain_check();
        self.tell_watchers();
        self.keep_promises();
    }
}

impl Slot {
    /// When this session needs the hub next: an idle agent's sleep, a
    /// working agent's watchdog (once per turn), giving up on a profile
    /// that is not read.
    fn deadline(&self, remote_on: bool) -> Option<Instant> {
        if let Some(at) = self.resolve_deadline() {
            return Some(at);
        }
        if self.agent.as_ref()?.preparing() {
            return None;
        }
        match self.info.state {
            // Kept for Claude's apps, which reach it only while it runs ([`super::remote_keep`]).
            State::Idle if remote_on && self.kept() => None,
            State::Idle => Some(self.quiet_since + IDLE_SLEEP),
            State::Working => {
                let watch = (!self.warned).then(|| self.quiet_since + WATCHDOG);
                let stop = self.stop_asked.map(|at| at + STOP_ACK);
                watch.into_iter().chain(stop).min()
            }
            // Stopped at a card and not ended: the stop is bounded here too.
            State::Waiting => self.stop_asked.map(|at| at + STOP_ACK),
            _ => None,
        }
    }

    /// How many commands run under its agent now ([`Agent::commands`]).
    pub(super) fn commands(&self) -> usize {
        self.agent.as_ref().map_or(0, |a| a.commands())
    }

    /// How its agent starts: its model, mode and conversation, its server,
    /// its role's settings and its worktree.
    pub(super) fn config(&self, models: &super::Models) -> Config {
        self.config_with_knowledge(models, &[])
    }

    fn config_with_knowledge(&self, models: &super::Models, knowledge: &[String]) -> Config {
        preparing::Snapshot::of(self).config(models, knowledge)
    }

    /// Start the agent unless it runs.
    pub(super) fn wake(
        &mut self, models: &super::Models, inbox: &Sender<Msg>, settings: preparing::SettingsStore, ready: &Ready,
    ) -> Result<(), String> {
        if self.agent.is_some() {
            return Ok(());
        }
        if self.info.past_only {
            return Err(crate::words::chat::past_only().into());
        }
        self.swap_leg();
        self.prepare(models, inbox, settings, ready)
    }

    /// Stop the agent; the last words of the stopped one are ignored.
    pub(super) fn stop(&mut self) {
        self.cancel_preparing_controls();
        self.agent = None;
        self.endpoint = None;
        self.resolving = None;
        self.handing_wait = None;
        // What was said stays in the chat, without the mark of a handoff not made.
        self.record_waiting();
        self.queued.clear();
        self.generation += 1;
        self.gone();
    }
}

/// Why an agent's CLI did not start: a folder that is gone is named, not
/// passed off as the CLI missing (both are «No such file or directory»).
pub(super) fn start_failed(agent: &str, cwd: &str, err: &dyn std::fmt::Display) -> String {
    if std::path::Path::new(cwd).is_dir() {
        format!("cannot start {agent}: {err}")
    } else {
        crate::words::tree::no_folder(agent, cwd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::{Message, Request};

    /// How many times the watch told the session stalled, since last looked.
    fn stalls(w: &World) -> usize {
        w.seen().into_iter().filter(|e| matches!(e.item, Item::Agent { event: Event::Stalled })).count()
    }

    fn errors(w: &World) -> Vec<String> {
        w.seen().into_iter().filter_map(|e| match e.item {
            Item::Agent { event: Event::Error(text) } => Some(text),
            _ => None,
        }).collect()
    }

    #[test]
    fn an_idle_agent_sleeps_and_wakes_up_where_it_stopped() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert_eq!(w.hub.next_deadline(), None, "nothing runs: the hub sleeps without a timer");
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.next_deadline(), Some(w.now + IDLE_SLEEP));
        w.hub.tick(w.now + IDLE_SLEEP - Duration::from_secs(1));
        assert_eq!(w.hub.list()[0].state, State::Idle, "not yet");
        w.later(IDLE_SLEEP);
        assert_eq!((w.hub.list()[0].state, w.hub.next_deadline()), (State::Asleep, None));
        // The stopped agent's last words are not taken for the new one's.
        w.agent(Event::Exited { code: None });
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        w.ask(Request::say(id, "again"));
        let configs = &w.fakes.lock().unwrap().configs;
        assert_eq!((configs.len(), configs[1].resume.as_deref()), (2, Some("s1")));
    }

    #[test]
    fn an_idle_agent_with_a_command_still_running_is_not_stopped() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "build it in the background"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.fakes.lock().unwrap().commands = 1;
        w.later(IDLE_SLEEP);
        assert_eq!(w.hub.list()[0].state, State::Idle, "the build goes on");
        assert_eq!(w.hub.next_deadline(), Some(w.now + IDLE_SLEEP), "asked again later");
        w.fakes.lock().unwrap().commands = 0;
        w.later(IDLE_SLEEP);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "done: it sleeps");
    }

    /// #1813: a subagent Claude Code runs in the background lives inside
    /// its CLI, with no shell under it. The idle agent's sleep stopped the
    /// CLI and the subagent with it; now it stays while the job runs, and
    /// sleeps once the CLI told its end and answered it with its own turn.
    #[test]
    fn an_idle_agent_with_a_subagent_in_the_background_sleeps_only_after_its_end() {
        use nova_agent::{Job, JobKind, JobState};
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "исследуй в фоне"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        let job = |state| Event::Job(Job { id: "a1".into(), kind: JobKind::Agent, title: "explore".into(), state, call: Some("toolu_1".into()), steps: 0, output: None });
        w.agent(Event::ToolStarted { id: "toolu_1".into(), tool: nova_agent::Tool::Other { name: "Agent".into(), input: "explore".into() } });
        w.agent(job(JobState::Running));
        w.agent(Event::ToolFinished { id: "toolu_1".into(), ok: true, output: "started in the background".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().commands, 0, "no shell under the CLI");
        w.later(IDLE_SLEEP);
        assert_eq!(w.hub.list()[0].state, State::Idle, "the subagent goes on: its CLI is not stopped");
        assert_eq!(w.hub.next_deadline(), Some(w.now + IDLE_SLEEP), "asked again later, by the deadline it had");
        // It ends: the CLI tells so and answers it with a turn of its own.
        w.agent(job(JobState::Done));
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(IDLE_SLEEP);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "its work over, it sleeps");
    }

    #[test]
    fn the_list_tells_how_far_the_latest_plan_has_got() {
        use nova_agent::{PlanItem, PlanStatus};
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "build it"));
        assert_eq!(w.hub.list()[0].plan, None);
        let step = |text: &str, status| PlanItem { text: text.into(), status };
        w.agent(Event::Plan { items: vec![step("a", PlanStatus::InProgress), step("b", PlanStatus::Pending)] });
        w.agent(Event::Plan { items: vec![step("a", PlanStatus::Done), step("b", PlanStatus::InProgress), step("c", PlanStatus::Pending)] });
        assert_eq!(w.hub.list()[0].plan, Some(nova_agent::Progress { done: 1, total: 3 }), "the latest plan");
    }

    #[test]
    fn a_silent_working_agent_gets_one_notice_per_turn() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "build it"));
        w.agent(Event::TurnStarted);
        assert_eq!(w.hub.next_deadline(), Some(w.now + WATCHDOG));
        w.later(WATCHDOG);
        let seen = w.seen();
        assert!(seen.iter().any(|e| matches!(e.item, Item::Agent { event: Event::Stalled })), "told as no progress");
        assert!(!seen.iter().any(|e| matches!(e.item, Item::Agent { event: Event::Error(_) })), "not as an error: why is not known");
        assert_eq!(w.hub.list()[0].state, State::Working, "the agent is not stopped");
        assert_eq!(w.hub.next_deadline(), None);
        w.agent(Event::Text { id: "t".into(), delta: "still here".into() });
        w.later(WATCHDOG * 3);
        assert_eq!(stalls(&w), 0, "once per turn");
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.ask(Request::say(id, "more"));
        w.later(WATCHDOG);
        assert_eq!(stalls(&w), 1, "a new turn, a new notice");
    }

    #[test]
    fn a_working_agent_with_a_command_running_is_not_called_silent() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "build it"));
        w.agent(Event::TurnStarted);
        w.fakes.lock().unwrap().commands = 1;
        w.later(WATCHDOG);
        assert_eq!(stalls(&w), 0, "a long build is no silence");
        assert_eq!(w.hub.next_deadline(), Some(w.now + WATCHDOG), "looked at again later");
        w.fakes.lock().unwrap().commands = 0;
        w.later(WATCHDOG);
        assert_eq!(stalls(&w), 1, "nothing runs and nothing is said: silence");
    }

    /// Task 541, 2026-11-18: a turn stalled after its answer, and «Стоп»
    /// (written to the CLI, answered «ok») left it working: the CLI never
    /// ended the turn. Past [`STOP_ACK`] the service stops the agent, and
    /// the next message starts it again on its own session.
    #[test]
    fn a_stop_the_agent_does_not_answer_ends_the_turn_by_itself() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "сверь требования"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::TurnStarted);
        w.agent(Event::Text { id: "m".into(), delta: "Требования переданы.".into() });
        w.later(WATCHDOG);
        assert_eq!(stalls(&w), 1);
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        assert_eq!(w.hub.next_deadline(), Some(w.now + STOP_ACK), "the stop waits for its answer, no longer");
        w.later(STOP_ACK - Duration::from_secs(1));
        assert_eq!(w.hub.list()[0].state, State::Working, "the CLI has its time to end the turn");
        w.later(Duration::from_secs(1));
        assert_eq!(w.hub.list()[0].state, State::Asleep, "stopped by the service");
        assert_eq!(errors(&w), Vec::<String>::new(), "no error line besides the turn's end");
        let ended = w.hub.sessions[&id].journal.entries().iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::TurnFinished { ok: false, error } } => error.clone(),
            _ => None,
        });
        assert_eq!(ended.as_deref(), Some(crate::words::chat::stop_unanswered()));
        assert_eq!(w.hub.next_deadline(), None, "nothing left to wait for");
        assert_eq!(w.ask(Request::say(id, "дальше")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().configs[1].resume.as_deref(), Some("s1"), "the same conversation goes on");
    }

    /// A stop while a card waits is bounded too; a card the person answers
    /// after a stop goes on, not killed by the old stop.
    #[test]
    fn a_stop_at_a_card_is_bounded_and_an_answer_after_it_goes_on() {
        use crate::hub::world::approval;
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "собери"));
        w.agent(Event::TurnStarted);
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        // The CLI asks instead of ending the turn; the person answers a minute later.
        w.agent(approval("a1"));
        w.later(Duration::from_secs(20));
        assert_eq!(w.ask(Request::Answer { id, approval: "a1".into(), decision: nova_agent::Decision::Allow }), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Working);
        w.later(STOP_ACK);
        assert_eq!(w.hub.list()[0].state, State::Working, "the person's answer goes on, not the stop before it");
        // Stopped at a card, nothing ends: the service ends it.
        w.agent(approval("a2"));
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        w.later(STOP_ACK);
        assert_eq!(w.hub.list()[0].state, State::Asleep, "the stop at a card is bounded");
    }

    /// The usual stop: the CLI ends its turn at once, and nothing of the stop's watch is left.
    #[test]
    fn a_stop_the_agent_answers_leaves_no_watch() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "собери"));
        w.agent(Event::TurnStarted);
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        w.agent(Event::TurnFinished { ok: false, error: None });
        assert_eq!(w.hub.list()[0].state, State::Idle);
        // A turn the CLI starts by itself later is not cut by the old stop.
        w.agent(Event::TurnStarted);
        w.later(STOP_ACK);
        assert_eq!(w.hub.list()[0].state, State::Working, "a new turn is not the stopped one");
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 1, "its agent runs on");
    }

    #[test]
    fn a_cli_that_dies_at_work_leaves_the_session_asleep_with_a_word_why() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "hi"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::Exited { code: Some(137) });
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        let said = errors(&w);
        assert!(said.len() == 1 && said[0].contains("код 137") && said[0].contains("следующее сообщение продолжит"), "{said:?}");
        assert_eq!(w.ask(Request::say(id, "go on")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().configs[1].resume.as_deref(), Some("s1"));
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.agent(Event::Exited { code: Some(0) });
        assert!(errors(&w).is_empty(), "an idle CLI that exits is no crash");
    }
    /// A command the CLI said it sent to the background, whose shell is gone and whose end the CLI never
    /// told: the idle agent sleeps when its time comes, and no longer holds the service's restart.
    #[test]
    fn an_idle_agent_whose_cli_never_told_a_commands_end_sleeps() {
        use nova_agent::{Job, JobKind, JobState};
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "собери в фоне"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        let job = |kind| Job { id: "b1".into(), kind, title: "cargo build".into(), state: JobState::Running, call: None, steps: 0, output: None };
        w.agent(Event::Job(job(JobKind::Command)));
        w.agent(Event::TurnFinished { ok: true, error: None });
        // Its shell runs: the agent stays, however long.
        w.fakes.lock().unwrap().commands = 1;
        w.later(IDLE_SLEEP);
        w.later(IDLE_SLEEP);
        assert_eq!(w.hub.list()[0].state, State::Idle);
        // The shell is gone, the CLI says nothing of it.
        w.fakes.lock().unwrap().commands = 0;
        w.later(IDLE_SLEEP);
        assert_eq!((w.hub.list()[0].state, w.hub.holding()), (State::Asleep, 0));
    }

    /// A subagent runs inside its CLI with no shell: only the CLI's word ends it (#1813).
    #[test]
    fn an_idle_agent_with_a_subagent_running_stays_without_a_shell() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "исследуй"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(crate::hub::at_rest::tests::subagent(nova_agent::JobState::Running));
        w.agent(Event::TurnFinished { ok: true, error: None });
        for _ in 0..3 {
            w.later(IDLE_SLEEP);
        }
        assert_eq!(w.hub.list()[0].state, State::Idle);
    }
}
