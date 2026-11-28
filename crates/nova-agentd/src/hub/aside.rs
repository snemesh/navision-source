// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «/btw», a question on the side of a chat, as Claude Code's: an agent of
//! its own starts on a copy of the chat's conversation ([`Config::aside`]:
//! `--fork-session`, nothing saved, no tools), hears the question, and its
//! answer goes back whole to who asked ([`Message::Said`]). The chat, its
//! agent and its journal never hear of it: the work goes on meanwhile.
//!
//! The side agent lives only for the answer: it is stopped once the answer
//! is whole, when it fails, or after [`WAIT`]. A CLI that cannot copy a
//! conversation is asked with none ([`nova_agent::providers::CliAdapter::forks`]):
//! the question would be added to the chat itself otherwise. What it is
//! told may be made off the actor ([`Told::Later`]: a conversation read
//! from the journal for «Итог», [`super::summary`]). A chat on the
//! user's own model server is refused: that server answers one request at a
//! time, and the chat or a waiting task would wait for the side question.

use super::Hub;
use crate::words::chat as w;
use nova_agent::{wire::Message, Autonomy, Config, Event};
use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

/// How long a side answer may take before its agent is stopped. Why: it is
/// one answer with no tools, so a model that thinks long still answers in a
/// minute or two; past this its CLI is stuck (a lost connection it keeps
/// retrying), and the window that waits says so rather than wait forever.
const WAIT: Duration = Duration::from_secs(5 * 60);

/// What the side agent is told: the user's question, and that it is one on
/// the side — answered from what is known, with nothing done.
fn question(text: &str) -> String {
    format!(
        "A side question from the user, not part of the work above: answer it briefly from what this conversation already knows, \
         in the language of the question. Do nothing and call no tools; the work above goes on without this answer. \
         A command of it that shows no end here is not interrupted: it is still running or waits for the user's \
         permission, and you cannot tell which.\n\n{text}"
    )
}

impl Hub {
    /// Ask `text` on the side of session `id`; the answer goes to `reply`
    /// from a thread of its own.
    pub(super) fn aside(&mut self, id: u64, text: &str, reply: Sender<Message>) -> Result<Option<Message>, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err(w::empty_aside().into());
        }
        self.on_the_side(id, Told::Now(question(text)), |_| (), reply)
    }

    /// Start a side agent on a copy of session `id`'s conversation, as
    /// `tune` sets it (a model of its own, another CLI), and tell it `said`;
    /// its answer goes to `reply` from a thread of its own.
    pub(super) fn on_the_side(&mut self, id: u64, said: Told, tune: impl FnOnce(&mut Config), reply: Sender<Message>) -> Result<Option<Message>, String> {
        let done = Box::new(move |said: Result<String, String>| {
            let _ = reply.send(match said {
                Ok(text) => Message::Said { text },
                Err(message) => Message::Error { message },
            });
        });
        self.on_the_side_then(id, said, tune, Wait::Total(WAIT), done).map(|()| None)
    }

    /// [`Hub::on_the_side`], its answer (or why there is none) given to
    /// `done` on the side agent's thread once it waited as `wait` says.
    pub(super) fn on_the_side_then(&mut self, id: u64, said: Told, tune: impl FnOnce(&mut Config), wait: Wait, done: Answered) -> Result<(), String> {
        let slot = self.sessions.get(&id).ok_or_else(|| super::no_session(id))?;
        if slot.info.profile.is_some() {
            return Err(w::aside_on_server().into());
        }
        let mut config = slot.config(&self.models);
        config.aside = true;
        config.read_only = true;
        config.autonomy = Autonomy::Ask;
        config.mcp.clear();
        config.allowed.clear();
        config.instructions = None;
        if !nova_agent::providers::get(config.provider).is_some_and(|a| a.forks()) {
            config.resume = None;
        }
        tune(&mut config);
        if !self.side_available(id, "side agent", (config.provider, config.account), config.model.as_deref()) {
            return Err(w::side_limit().into());
        }
        let (role, cwd) = (slot.info.role, slot.info.cwd.clone());
        let (ready, start) = (self.ready.clone(), self.start.clone());
        // Readied and started on its own thread: the CLI's files are not the actor's to wait for.
        let spawned = std::thread::Builder::new().name("nova-agentd-aside".into()).spawn(move || {
            let label = config.provider.label();
            let started = ready(&mut config, role)
                .map_err(std::io::Error::other)
                .and_then(|()| start(config, role))
                .map_err(|e| super::agents::start_failed(label, &cwd, &e));
            let said = started.and_then(|(agent, events)| {
                let text = match said {
                    Told::Now(text) => text,
                    Told::Later(make) => make(),
                };
                let said = agent.say(&text, &[]).map_err(|e| e.to_string()).and_then(|()| listen(&events, wait));
                // Stopped before the answer goes: nothing of it outlives the answer.
                drop(agent);
                said
            });
            done(said);
        });
        spawned.map(drop).map_err(|e| e.to_string())
    }
}

/// What is done with a side answer, on its agent's thread.
pub(super) type Answered = Box<dyn FnOnce(Result<String, String>) + Send>;

/// How long a side answer is waited for.
#[derive(Debug, Clone, Copy)]
pub(super) enum Wait {
    /// At most this long in all (a question: [`WAIT`]).
    Total(Duration),
    /// As long as its agent says something at least this often: long work
    /// that streams goes on ([`super::compact`]).
    Silence(Duration),
}

/// What the side agent is told: now, or made on its thread first (a
/// conversation read from the disk).
pub(super) enum Told {
    Now(String),
    Later(Box<dyn FnOnce() -> String + Send>),
}

/// The side agent's answer: its words until its turn is over; an error
/// when it fails, ends first or says nothing for `wait`.
fn listen(events: &Receiver<Event>, wait: Wait) -> Result<String, String> {
    let (quiet, wait) = match wait {
        Wait::Total(d) => (false, d),
        Wait::Silence(d) => (true, d),
    };
    let mut until = Instant::now() + wait;
    let mut text = String::new();
    let mut block: Option<String> = None;
    loop {
        let heard = events.recv_timeout(until.saturating_duration_since(Instant::now()));
        if quiet && heard.is_ok() {
            until = Instant::now() + wait;
        }
        match heard {
            Ok(Event::Text { id, delta }) => {
                // Blocks of words apart from each other, as the chat shows them.
                if block.as_ref().is_some_and(|b| *b != id) && !text.is_empty() {
                    text.push_str("\n\n");
                }
                block = Some(id);
                text.push_str(&delta);
            }
            Ok(Event::TurnFinished { ok: true, .. }) => return Ok(text.trim().to_string()),
            Ok(Event::TurnFinished { ok: false, error }) => return Err(error.unwrap_or_else(|| w::aside_ended().into())),
            Ok(Event::Error(error)) => return Err(error),
            Ok(Event::Exited { .. }) | Err(RecvTimeoutError::Disconnected) => return Err(w::aside_ended().into()),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {
                tracing::info!(secs = wait.as_secs(), "no side answer in time: its agent is stopped");
                return Err(w::aside_too_long(wait.as_secs() / 60));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::Request;
    use std::sync::mpsc::channel;

    #[test]
    fn a_side_question_goes_to_a_copy_of_the_chat_and_its_answer_back_whole() {
        let mut w = World::new(scratch());
        let id = w.create();
        assert_eq!(w.ask(Request::say(id, "почини тест")), Message::Ok);
        w.agent(Event::Started { session: "s1".into(), model: "opus".into(), cwd: "/p".into() });
        let (reply, answer) = channel();
        w.hub.handle(&w.client.clone(), Request::Aside { id, text: " а что такое PTY? ".into() }, reply, w.now);
        w.until(|f| f.said.len() == 2);
        let side = {
            let fakes = w.fakes.lock().unwrap();
            let c = fakes.configs.last().unwrap();
            assert_eq!((c.aside, c.read_only, c.resume.as_deref()), (true, true, Some("s1")), "a copy of the chat's conversation, eyes only");
            assert!(c.mcp.is_empty() && c.instructions.is_none(), "no tools of NovaOS");
            assert!(fakes.said.last().unwrap().ends_with("\n\nа что такое PTY?"), "{:?}", fakes.said);
            assert_eq!(fakes.said.len(), 2, "the chat's agent heard only its own message");
            fakes.voices.last().unwrap().clone()
        };
        for e in [Event::Text { id: "a".into(), delta: "Псевдо".into() }, Event::Text { id: "a".into(), delta: "терминал.".into() }, Event::Text { id: "b".into(), delta: "Всё.".into() }] {
            side.send(e).unwrap();
        }
        side.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        assert_eq!(answer.recv_timeout(Duration::from_secs(5)).unwrap(), Message::Said { text: "Псевдотерминал.\n\nВсё.".into() });
        assert!(!w.seen().iter().any(|e| format!("{:?}", e.item).contains("PTY")), "the chat's journal never heard of it");
        assert!(matches!(w.ask(Request::Aside { id, text: "  ".into() }), Message::Error { .. }), "an empty question is refused");
    }

    #[test]
    fn a_side_answer_that_never_comes_is_given_up_saying_so() {
        let (tx, rx) = channel();
        tx.send(Event::Text { id: "a".into(), delta: "Сейчас".into() }).unwrap();
        let err = listen(&rx, Wait::Total(Duration::from_millis(30))).unwrap_err();
        assert!(err.contains('0') || err.contains("min") || err.contains("мин"), "{err}");
        drop(tx);
        let (tx, rx) = channel::<Event>();
        drop(tx);
        assert_eq!(listen(&rx, Wait::Total(WAIT)).unwrap_err(), w::aside_ended(), "an agent that went away");
    }

    #[test]
    fn a_long_answer_that_streams_is_waited_for_and_only_silence_gives_up() {
        let (tx, rx) = channel();
        let writer = std::thread::spawn(move || {
            // Longer in all than the silence allowed, never that long quiet.
            for i in 0..6 {
                std::thread::sleep(Duration::from_millis(20)); // not a wait: the pace of a model that streams
                tx.send(Event::Text { id: "d".into(), delta: i.to_string() }).unwrap();
            }
            tx.send(Event::TurnFinished { ok: true, error: None }).unwrap();
            tx
        });
        assert_eq!(listen(&rx, Wait::Silence(Duration::from_millis(80))).unwrap(), "012345");
        let _tx = writer.join().unwrap();
        assert!(listen(&rx, Wait::Silence(Duration::from_millis(30))).is_err(), "quiet past the bound");
    }
}
