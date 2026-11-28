// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The opening contract ([`super::opening`]) checked on every adapter: each
//! built-in CLI and the ACP adapter, driven through its real
//! [`CliAdapter::launch`] against a fake of its CLI that speaks its wire
//! ([`FakeCli`]). The fake is told how the CLI behaves ([`Mood`]); the
//! scenarios are the same for all: a session to resume that is gone, a
//! session or a handshake refused and the next message after it, «Стоп»
//! while the session opens.
//!
//! A new built-in adapter has no fake here and fails
//! [`every_built_in_adapter_has_a_fake_cli`]: its author writes one (a few
//! dozen lines of its wire) and the contract runs on it.

mod acp;
mod claude;
mod codex;

use super::{CliAdapter, Provider, BUILT_IN};
use crate::{event::Event, Config, Protocol};
use serde_json::Value;
use std::collections::VecDeque;

/// How the fake CLI behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mood {
    /// All goes well.
    Fine,
    /// It has no conversation of the session it is asked to resume.
    Gone,
    /// It refuses its handshake.
    RefuseHandshake,
    /// It refuses the session (a sign-in, a model it lacks).
    RefuseOpen,
    /// It does not answer the opening of the session (a sign-in in a
    /// browser, a slow start) until it is [`FakeCli::release`]d.
    Silent,
}

/// A CLI as its adapter sees it: what it writes back to each line.
trait FakeCli {
    /// What the CLI writes back to `line` (a line the adapter wrote) in `mood`.
    fn answer(&mut self, line: &Value, mood: Mood) -> Vec<Value>;
    /// The answers it held back while [`Mood::Silent`], given now.
    fn release(&mut self) -> Vec<Value>;
    /// The user messages it ran as turns, in order.
    fn ran(&self) -> Vec<String>;
}

/// One adapter and its fake CLI.
struct Fake {
    adapter: &'static dyn CliAdapter,
    /// The fake CLI, started to go on with a session or not.
    cli: fn(Option<String>) -> Box<dyn FakeCli>,
}

/// The fakes: one per built-in adapter, and one for every ACP agent.
fn fakes() -> Vec<Fake> {
    vec![
        Fake { adapter: &super::claude::Claude, cli: |resume| Box::new(claude::Cli::new(resume)) },
        Fake { adapter: &super::codex::Codex, cli: |_| Box::<codex::Cli>::default() },
        Fake { adapter: acp::adapter(), cli: |_| Box::<acp::Cli>::default() },
    ]
}

/// A session of an adapter against its fake CLI.
struct Run {
    provider: Provider,
    p: Box<dyn Protocol>,
    cli: Box<dyn FakeCli>,
    mood: Mood,
    events: Vec<Event>,
}

impl Run {
    fn new(fake: &Fake, resume: Option<&str>, mood: Mood) -> Run {
        let mut config = Config::new(fake.adapter.id(), "/tmp/contract");
        config.resume = resume.map(String::from);
        let mut p = fake.adapter.launch(&config).protocol;
        let hello = p.hello();
        let cli = (fake.cli)(config.resume.clone());
        let mut run = Run { provider: fake.adapter.id(), p, cli, mood, events: Vec::new() };
        run.send(hello);
        run
    }

    /// Lines to the CLI, and everything they lead to.
    fn send(&mut self, lines: Vec<String>) {
        let mut out: VecDeque<String> = lines.into();
        while let Some(line) = out.pop_front() {
            let line: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{}: not JSON ({e}): {line}", self.provider));
            let answers = self.cli.answer(&line, self.mood);
            out.extend(self.read(answers));
        }
    }

    /// Lines of the CLI read by the adapter: its replies to them.
    fn read(&mut self, answers: Vec<Value>) -> Vec<String> {
        let mut replies = Vec::new();
        for answer in answers {
            let step = self.p.read(&answer.to_string());
            self.events.extend(step.events);
            replies.extend(step.replies);
        }
        replies
    }

    fn say(&mut self, text: &str) {
        let lines = self.p.say(text);
        self.send(lines);
    }

    fn stop(&mut self) {
        let step = self.p.interrupt();
        self.events.extend(step.events);
        self.send(step.replies);
    }

    /// The CLI is fine now and gives what it held back.
    fn fine(&mut self) {
        self.mood = Mood::Fine;
        let held = self.cli.release();
        let replies = self.read(held);
        self.send(replies);
    }

    /// The turns that ended so far.
    fn ends(&self) -> Vec<&Event> {
        self.events.iter().filter(|e| matches!(e, Event::TurnFinished { .. })).collect()
    }

    /// The events since the `n`th.
    fn since(&self, n: usize) -> &[Event] {
        &self.events[n.min(self.events.len())..]
    }
}

fn for_every(check: impl Fn(&Fake)) {
    for fake in fakes() {
        check(&fake);
    }
}

#[test]
fn every_built_in_adapter_has_a_fake_cli() {
    let faked: Vec<Provider> = fakes().iter().map(|f| f.adapter.id()).collect();
    for adapter in BUILT_IN {
        assert!(faked.contains(&adapter.id()), "{}: no fake CLI in providers/contract, so the opening contract is not checked on it", adapter.id());
    }
}

#[test]
fn a_session_to_resume_that_is_gone_is_lost_not_a_failed_turn() {
    for_every(|fake| {
        let mut run = Run::new(fake, Some("gone"), Mood::Gone);
        run.say("hi");
        let who = run.provider;
        assert!(run.events.contains(&Event::Lost { session: "gone".into() }), "{who}: {:?}", run.events);
        let failed = run.ends().into_iter().any(|e| matches!(e, Event::TurnFinished { ok: false, .. }));
        assert!(!failed, "{who}: the lost session is no failed turn: {:?}", run.events);
    });
}

#[test]
fn a_session_refused_ends_the_turn_and_the_next_message_opens_it_again() {
    for_every(|fake| {
        let mut run = Run::new(fake, None, Mood::RefuseOpen);
        run.say("hi");
        let who = run.provider;
        assert!(
            matches!(run.ends()[..], [Event::TurnFinished { ok: false, error: Some(why) }] if !why.is_empty()),
            "{who}: the message ends as a failed turn with the reason: {:?}",
            run.events
        );
        // The user signs in in a terminal and writes again.
        run.mood = Mood::Fine;
        let before = run.events.len();
        run.say("again");
        let opened = run.since(before).contains(&Event::TurnFinished { ok: true, error: None });
        assert!(opened, "{who}: the next message opens the session: {:?}", run.since(before));
        assert_eq!(run.cli.ran().last().map(String::as_str), Some("again"), "{who}");
        // Claude Code opens with the message and fails that turn itself.
        let refused_ran = usize::from(fake.adapter.id() == Provider::CLAUDE);
        assert_eq!(run.cli.ran().iter().filter(|m| *m == "hi").count(), refused_ran, "{who}: the refused message is not run later");
    });
}

#[test]
fn a_handshake_refused_ends_the_turn_and_the_next_message_shakes_hands_again() {
    for_every(|fake| {
        let mut run = Run::new(fake, None, Mood::RefuseHandshake);
        run.say("hi");
        let who = run.provider;
        assert_eq!(run.ends().len(), 1, "{who}: the message's turn ends: {:?}", run.events);
        let told = run.events.iter().any(|e| matches!(e, Event::Error(_) | Event::TurnFinished { ok: false, error: Some(_) }));
        assert!(told, "{who}: the reason is told: {:?}", run.events);
        run.mood = Mood::Fine;
        let before = run.events.len();
        run.say("again");
        assert!(run.since(before).contains(&Event::TurnFinished { ok: true, error: None }), "{who}: {:?}", run.since(before));
        assert_eq!(run.cli.ran().last().map(String::as_str), Some("again"), "{who}");
    });
}

#[test]
fn a_stop_while_the_session_opens_ends_the_turn_and_sends_nothing_later() {
    for_every(|fake| {
        let mut run = Run::new(fake, None, Mood::Silent);
        run.say("hi");
        let who = run.provider;
        assert!(run.ends().is_empty(), "{who}: it waits for the session: {:?}", run.events);
        run.stop();
        assert!(matches!(run.ends()[..], [end] if end.is_stop()), "{who}: «Стоп» ends the turn as the user's stop: {:?}", run.events);
        // The session opens after all: the stopped message stays unsaid.
        run.fine();
        assert!(!run.cli.ran().contains(&"hi".to_string()), "{who}: {:?}", run.cli.ran());
        let before = run.events.len();
        run.say("again");
        assert!(run.since(before).contains(&Event::TurnFinished { ok: true, error: None }), "{who}: {:?}", run.since(before));
        assert_eq!(run.cli.ran(), ["again"], "{who}");
    });
}

#[test]
fn a_session_that_goes_on_runs_the_message_in_it() {
    // The fakes themselves: a resumed session that is there works.
    for_every(|fake| {
        let mut run = Run::new(fake, Some("there"), Mood::Fine);
        run.say("hi");
        let who = run.provider;
        assert!(run.events.iter().any(|e| matches!(e, Event::Started { session, .. } if session == "there")), "{who}: {:?}", run.events);
        assert_eq!(run.ends(), [&Event::TurnFinished { ok: true, error: None }], "{who}");
        assert_eq!(run.cli.ran(), ["hi"], "{who}");
    });
}
