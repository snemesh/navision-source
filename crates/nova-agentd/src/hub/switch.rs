// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Кто делает» in an open chat, another CLI: the chat goes on with it
//! from its next turn (`docs/system-brain/switch-agent.md`, §1–2, §5).
//!
//! The chat is the journal; each CLI session covers a stretch of it. The
//! current one is `SessionInfo::agent_session`, the others are its
//! `legs`, each with the last seq it knows. A switch takes effect when no
//! agent runs: an idle one is stopped at once, a working one finishes its
//! turn first. Then the sessions are swapped ([`Slot::swap_leg`]): going
//! back to a CLI the chat had goes on with its session, and the next
//! message tells the new agent only what came after it ([`super::handoff`]).

use super::{no_session, Hub, Slot};
use nova_agent::{
    handoff::{Handing, Leg},
    wire::{Item, State},
    Autonomy, Event, JobKind, Provider,
};

impl Hub {
    /// Session `id` goes on with `provider` (on `profile`; `model`: `None`
    /// its default). The same CLI is [`Hub::use_profile`].
    pub(super) fn use_agent(&mut self, id: u64, provider: Provider, profile: Option<String>, model: Option<String>,
        login: Option<nova_agent::wire::TaskLogin>,
    ) -> Result<(), String> {
        let profile = profile.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
        let explicit = login.map(|on| self.chosen_place(provider, profile.clone(), Some(on), model.clone())).transpose()?;
        let slot = self.sessions.get(&id).ok_or_else(|| no_session(id))?;
        let now = slot.info.provider;
        if provider == now {
            return match explicit { Some(place) => self.use_account(id, place.account), None => self.use_profile(id, profile) };
        }
        let adapter = provider.adapter().ok_or_else(|| crate::words::chat::unknown_cli(provider.as_str()))?;
        if let Some(name) = &profile {
            let cli = self.routines.cli(name).ok_or_else(|| crate::words::chat::no_profile(name))?;
            if cli != provider {
                return Err(crate::words::chat::profile_on_other_cli(name, cli.label(), provider.label()));
            }
        }
        // Stopping its CLI would kill them, and waiting in silence would
        // send the next message to the old agent.
        if slot.background() > 0 {
            return Err(crate::words::chat::switch_waits_for_commands().into());
        }
        let autonomy = if adapter.modes().contains(&slot.info.autonomy) { slot.info.autonomy } else { Autonomy::Ask };
        // A subscription is its CLI's: the new one runs on its main one.
        let account = explicit.map_or_else(|| if profile.is_some() { None } else { self.main_login(provider) }, |p| p.account);
        self.change(id, |info| {
            info.handing = match info.handing.take() {
                // Back before anything went to the new one: no switch at all.
                Some(Handing { from, after: None, .. }) if from == provider => None,
                // The chat's last CLI stays the one that hands it over.
                Some(Handing { from, .. }) => Some(Handing::from(from)),
                None => Some(Handing::from(now)),
            };
            info.provider = provider;
            info.profile = profile;
            info.model = model.filter(|m| !m.is_empty());
            info.autonomy = autonomy;
            info.account = account;
        })
    }
}

impl Slot {
    /// What runs on by itself under its agent, which stopping its CLI would
    /// kill: of an idle agent every command (a shell under its CLI) and the
    /// subagents its CLI told of, which run inside it with no shell (#1816);
    /// of one at work, what its CLI said it sent to the background
    /// ([`Event::Job`]) since it started, not the command its turn waits for.
    pub(super) fn background(&self) -> usize {
        if self.agent.is_none() {
            return 0;
        }
        if self.info.state == State::Idle {
            return self.commands() + self.jobs_running_of(|kind| kind != JobKind::Command);
        }
        self.jobs_running()
    }

    /// The jobs its CLI said it sent to the background since it started
    /// ([`Event::Job`]) and has not told the end of: commands and subagents,
    /// whose end its CLI answers with a turn of its own. Not the command a
    /// turn still waits for.
    pub(super) fn jobs_running(&self) -> usize {
        self.jobs_running_of(|_| true)
    }

    /// [`Slot::jobs_running`] of the kinds `of` takes.
    fn jobs_running_of(&self, of: impl Fn(JobKind) -> bool) -> usize {
        if self.agent.is_none() {
            return 0;
        }
        let entries = self.journal.entries();
        let started = entries.iter().rposition(|e| matches!(e.item, Item::Agent { event: Event::Started { .. } })).map_or(0, |at| at + 1);
        // Claude Code tells of a job for a command in the foreground too, a
        // few seconds in: one whose call the turn still waits for is not in
        // the background (yet).
        let mut open: Vec<&str> = Vec::new();
        let mut jobs: Vec<(&str, bool, Option<&str>)> = Vec::new();
        for entry in &entries[started..] {
            match &entry.item {
                Item::Agent { event: Event::ToolStarted { id, .. } } => open.push(id),
                Item::Agent { event: Event::ToolFinished { id, .. } } => open.retain(|o| o != id),
                Item::Agent { event: Event::Job(job) } => {
                    jobs.retain(|(id, ..)| *id != job.id);
                    if of(job.kind) {
                        jobs.push((&job.id, job.state.running(), job.call.as_deref()));
                    }
                }
                _ => {}
            }
        }
        jobs.iter().filter(|(_, running, call)| *running && !call.is_some_and(|c| open.contains(&c))).count()
    }

    /// With no agent running, the switch under way takes the CLI sessions
    /// over: the one the chat had goes to its legs with the last seq it
    /// knows, and the new CLI's own leg, if it had one, is current again.
    pub(super) fn swap_leg(&mut self) {
        if self.agent.is_some() {
            return;
        }
        let Some(Handing { from, after: None, .. }) = self.info.handing.clone() else { return };
        let info = &mut self.info;
        if let Some(session) = info.agent_session.take().filter(|_| from != info.provider) {
            info.legs.retain(|l| l.provider != from);
            info.legs.push(Leg { provider: from, session, seen: self.journal.last_seq() });
        }
        let back = info.legs.iter().position(|l| l.provider == info.provider).map(|at| info.legs.remove(at));
        if let Some(leg) = &back {
            info.agent_session = Some(leg.session.clone());
        }
        info.handing = Some(Handing { after: Some(back.map_or(0, |l| l.seen)), ..Handing::from(from) });
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Message, Request, State},
        Event, Provider, Tool,
    };

    fn use_agent(w: &mut World, id: u64, provider: Provider) -> Message {
        w.ask(Request::UseAgent { id, provider, profile: None, model: None, login: None })
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    /// The writer thread made the handoff: the hub takes it in.
    fn handed(w: &mut World) {
        w.next();
    }

    fn turn(w: &mut World, session: &str, answer: &str) {
        w.agent(Event::Started { session: session.into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::Text { id: format!("t-{answer}"), delta: answer.into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
    }

    #[test]
    fn a_claude_chat_goes_on_with_codex_which_hears_what_it_did_not_see() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "почини тест, но не трогай nova-comp"));
        w.agent(Event::Started { session: "claude-1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::ToolStarted { id: "c1".into(), tool: Tool::Command { command: "cargo test".into(), cwd: None } });
        w.agent(Event::ToolFinished { id: "c1".into(), ok: false, output: "test a ... FAILED".into() });
        w.agent(Event::Text { id: "t1".into(), delta: "Тест падает из-за a.".into() });
        w.agent(Event::TurnFinished { ok: false, error: Some("limit reached".into()) });

        assert_eq!(use_agent(&mut w, id, Provider::CODEX), Message::Ok);
        let info = w.hub.list()[0].clone();
        assert_eq!((info.provider, info.state), (Provider::CODEX, State::Asleep), "the idle Claude stopped at once");
        w.ask(Request::say(id, "доделай"));
        assert!(said(&w).len() == 1, "nothing went to Codex before its handoff is made");
        handed(&mut w);
        let fakes = w.fakes.lock().unwrap();
        let config = fakes.configs.last().unwrap();
        assert_eq!((config.provider, config.resume.as_deref()), (Provider::CODEX, None), "a new Codex session");
        let heard = fakes.said.last().unwrap().clone();
        drop(fakes);
        assert!(heard.starts_with("This chat was carried on by Claude until now; you (Codex)"), "{heard}");
        assert!(heard.contains("не трогай nova-comp") && heard.contains("test a ... FAILED") && heard.contains("Тест падает из-за a."), "{heard}");
        assert!(heard.ends_with("The user's message:\nдоделай"), "{heard}");
        let mark = w.seen().into_iter().map(|e| e.item).find_map(|i| match i {
            Item::Handoff { handed } => Some(handed),
            _ => None,
        });
        let mark = mark.expect("the chat shows the handoff");
        assert_eq!((mark.from, mark.to, mark.kept, mark.total), (Provider::CLAUDE, Provider::CODEX, 4, 4));
        let file = std::fs::read_to_string(mark.file.expect("the whole conversation as a file")).unwrap();
        assert!(file.contains("cargo test") && file.contains("не трогай nova-comp"));
        let info = &w.hub.list()[0];
        assert_eq!((info.legs.len(), info.legs[0].session.as_str()), (1, "claude-1"), "Claude's session is kept");
    }

    #[test]
    fn back_on_claude_its_session_goes_on_and_hears_only_what_came_without_it() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "первое"));
        turn(&mut w, "claude-1", "ответ Claude");
        use_agent(&mut w, id, Provider::CODEX);
        w.ask(Request::say(id, "второе"));
        handed(&mut w);
        turn(&mut w, "codex-1", "ответ Codex");
        assert_eq!(w.hub.list()[0].handing, None, "the new agent started: the switch is over");

        assert_eq!(use_agent(&mut w, id, Provider::CLAUDE), Message::Ok);
        w.ask(Request::say(id, "третье"));
        handed(&mut w);
        let fakes = w.fakes.lock().unwrap();
        assert_eq!(fakes.configs.last().unwrap().resume.as_deref(), Some("claude-1"), "Claude's own session again");
        let heard = fakes.said.last().unwrap().clone();
        drop(fakes);
        assert!(heard.contains("второе") && heard.contains("ответ Codex"), "{heard}");
        assert!(!heard.contains("первое") && !heard.contains("ответ Claude"), "what it knows is not told again: {heard}");
        let legs = &w.hub.list()[0].legs;
        assert_eq!((legs.len(), legs[0].provider, legs[0].session.as_str()), (1, Provider::CODEX, "codex-1"));
    }

    #[test]
    fn a_switch_while_commands_run_is_refused_and_one_taken_back_is_none() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "собери в фоне"));
        turn(&mut w, "claude-1", "собираю");
        w.fakes.lock().unwrap().commands = 1;
        let Message::Error { message } = use_agent(&mut w, id, Provider::CODEX) else { panic!("refused") };
        assert!(message.contains("фоновые задачи"), "{message}");
        assert_eq!(w.hub.list()[0].provider, Provider::CLAUDE);
        w.fakes.lock().unwrap().commands = 0;

        use_agent(&mut w, id, Provider::CODEX);
        assert_eq!(use_agent(&mut w, id, Provider::CLAUDE), Message::Ok);
        assert_eq!(w.hub.list()[0].handing, None, "back before anything was said: no switch");
        w.ask(Request::say(id, "дальше"));
        let fakes = w.fakes.lock().unwrap();
        assert_eq!((fakes.configs.last().unwrap().resume.as_deref(), fakes.said.last().unwrap().as_str()), (Some("claude-1"), "дальше"));
    }

    #[test]
    fn a_command_the_turn_waits_for_does_not_hold_the_switch_and_one_in_the_background_does() {
        use nova_agent::{Job, JobKind, JobState};
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "подожди минуту"));
        w.agent(Event::Started { session: "claude-1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::ToolStarted { id: "c1".into(), tool: Tool::Command { command: "sleep 60".into(), cwd: None } });
        // As QA saw it: `sleep` in the foreground is a child of the CLI too.
        w.fakes.lock().unwrap().commands = 1;
        assert_eq!(use_agent(&mut w, id, Provider::CODEX), Message::Ok, "the turn's own command");
        assert_eq!(use_agent(&mut w, id, Provider::CLAUDE), Message::Ok);
        let job = |state| Job { id: "b1".into(), kind: JobKind::Command, title: "cargo build".into(), state, call: None, steps: 0, output: None };
        w.agent(Event::Job(job(JobState::Running)));
        let Message::Error { message } = use_agent(&mut w, id, Provider::CODEX) else { panic!("a job in the background") };
        assert!(message.contains("фоновые задачи"), "{message}");
        w.agent(Event::Job(job(JobState::Done)));
        assert_eq!(use_agent(&mut w, id, Provider::CODEX), Message::Ok, "it is done");
    }

    #[test]
    fn a_job_of_the_command_the_turn_waits_for_holds_the_switch_only_once_it_went_to_the_background() {
        use nova_agent::{Job, JobKind, JobState};
        // As Claude Code 2.1.318 tells a loop in the foreground (QA, 2026-11-07):
        // its job comes some seconds after the call starts, before it ends.
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "посчитай до пяти"));
        w.agent(Event::Started { session: "claude-1".into(), model: "m".into(), cwd: "/".into() });
        w.agent(Event::ToolStarted { id: "toolu_1".into(), tool: Tool::Command { command: "for i in 1 2 3; do sleep 5; done".into(), cwd: None } });
        let job = Job { id: "b9".into(), kind: JobKind::Command, title: String::new(), state: JobState::Running, call: Some("toolu_1".into()), steps: 0, output: None };
        w.agent(Event::Job(job));
        assert_eq!(use_agent(&mut w, id, Provider::CODEX), Message::Ok, "the turn waits for it: not in the background");
        assert_eq!(use_agent(&mut w, id, Provider::CLAUDE), Message::Ok);
        // The call ended and the job runs on: it went to the background.
        w.agent(Event::ToolFinished { id: "toolu_1".into(), ok: true, output: "sent to the background".into() });
        assert!(matches!(use_agent(&mut w, id, Provider::CODEX), Message::Error { .. }));
    }

    #[test]
    fn a_journal_not_in_memory_still_gets_the_mark_before_the_message() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "первое"));
        turn(&mut w, "claude-1", "ответ Claude");
        use_agent(&mut w, id, Provider::CODEX);
        // After a restart of the service the journal is on disk only.
        let mut w = w.restart();
        w.ask(Request::say(id, "второе"));
        handed(&mut w);
        assert!(said(&w).last().unwrap().contains("ответ Claude"), "read from the disk");
        w.hub.store.sync();
        let items: Vec<Item> = crate::journal::read(&w.hub.store.journal_path(id)).into_iter().map(|e| e.item).collect();
        let mark = items.iter().position(|i| matches!(i, Item::Handoff { .. })).expect("the mark");
        let message = items.iter().position(|i| matches!(i, Item::User { text, .. } if text == "второе")).expect("the message");
        assert!(mark < message, "{items:?}");
    }

    #[test]
    fn a_working_agent_finishes_its_turn_before_the_switch() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "долгая работа"));
        w.agent(Event::Started { session: "claude-1".into(), model: "m".into(), cwd: "/".into() });
        assert_eq!(use_agent(&mut w, id, Provider::CODEX), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Working, "the turn goes on");
        w.agent(Event::Text { id: "t".into(), delta: "готово".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.list()[0].state, State::Asleep, "the old agent stops once its turn is over");
        w.ask(Request::say(id, "теперь ты"));
        handed(&mut w);
        let heard = said(&w).last().unwrap().clone();
        assert!(heard.contains("готово"), "its last answer is handed over: {heard}");
        assert_eq!(w.hub.list()[0].legs[0].session, "claude-1");
    }

    #[test]
    fn stop_while_the_handoff_is_made_ends_the_turn_and_the_late_answer_starts_nothing() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "a"));
        turn(&mut w, "claude-1", "b");
        use_agent(&mut w, id, Provider::CODEX);
        w.ask(Request::say(id, "c"));
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        assert_eq!(w.hub.list()[0].state, State::Asleep);
        handed(&mut w);
        assert_eq!(w.fakes.lock().unwrap().configs.len(), 1, "no Codex started");
        // The next message makes the handoff anew.
        w.ask(Request::say(id, "d"));
        handed(&mut w);
        let heard = said(&w).last().unwrap().clone();
        assert!(heard.contains("**User:**\nc") && heard.ends_with("d"), "{heard}");
    }
}
