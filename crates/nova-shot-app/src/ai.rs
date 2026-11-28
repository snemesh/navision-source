// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The AI arrow at work: a moment after the last arrow changed, the
//! picture (written with its marks) and the arrows' places go to Claude
//! Code or Codex — a session of its own, read-only — and the answer streams
//! in. Nothing runs while nobody draws AI arrows.

use crate::prompts::Agent;
use nova_agent::{Config, Decision, Event, Session};
use nova_shot::Pt;
use std::{
    path::PathBuf,
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

/// How long the editor waits after an arrow for another one.
const SETTLE: Duration = Duration::from_millis(1100);
/// An agent that says nothing at all for this long (no text, no tool, no
/// thinking) is taken for hung and stopped: silence, not the answer's length.
const QUIET: Duration = Duration::from_secs(120);

/// The arrows asked about: (number, from, to).
pub type Arrows = Vec<(u32, Pt, Pt)>;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    /// Nothing asked yet.
    Idle,
    /// The picture is being written or the arrows are settling.
    Waiting,
    /// The agent is looking.
    Running,
    Done,
    Failed(String),
}

pub struct Analyst {
    pub state: State,
    /// The answer so far.
    pub text: String,
    /// Who answers: «Claude», «Codex».
    pub label: String,
    /// How far the answer is scrolled, logical px.
    pub scroll: f32,
    session: Option<(Session, Receiver<Event>)>,
    /// The arrows of the last question, and of the one waiting to go.
    asked: Arrows,
    due: Option<(Instant, Arrows)>,
    started: Option<Instant>,
    last_event: Option<Instant>,
    /// Which message of the answer the text came from (a new one starts a paragraph).
    text_id: Option<String>,
}

impl Default for Analyst {
    fn default() -> Self {
        Self { state: State::Idle, text: String::new(), label: String::new(), scroll: 0.0, session: None, asked: Vec::new(), due: None, started: None, last_event: None, text_id: None }
    }
}

impl Analyst {
    /// The AI arrows are now `arrows`: ask again once they settle, unless
    /// this was asked already. No arrows: nothing to ask.
    pub fn note(&mut self, arrows: Arrows, now: Instant) {
        if arrows.is_empty() || (arrows == self.asked && self.due.is_none()) {
            if arrows.is_empty() {
                self.due = None;
            }
            return;
        }
        if self.due.as_ref().is_some_and(|(_, a)| *a == arrows) {
            return;
        }
        self.due = Some((now + SETTLE, arrows));
    }

    /// Ask again now, with the same arrows («Заново», another prompt).
    pub fn again(&mut self, arrows: Arrows, now: Instant) {
        if !arrows.is_empty() {
            self.due = Some((now, arrows));
        }
    }

    /// The arrows to ask about, once they settled: the picture is written
    /// next ([`Self::ask`] follows).
    pub fn take_due(&mut self, now: Instant) -> Option<Arrows> {
        let (at, _) = self.due.as_ref()?;
        if now < *at {
            return None;
        }
        let (_, arrows) = self.due.take()?;
        self.cancel();
        self.asked = arrows.clone();
        self.state = State::Waiting;
        Some(arrows)
    }

    /// Show `picture` to the agent with `message`; the answer wakes the window.
    pub fn ask(&mut self, agent: &Agent, picture: PathBuf, message: &str, instructions: &str, waker: nova_app::Waker) {
        self.cancel();
        self.text.clear();
        self.scroll = 0.0;
        self.text_id = None;
        self.label = agent.provider.label().into();
        let cwd = picture.parent().map(PathBuf::from).unwrap_or_else(|| "/".into());
        let config = Config { read_only: true, model: agent.model.clone(), program: agent.program.clone(), instructions: Some(instructions.into()), ..Config::new(agent.provider, cwd) };
        let started = Session::start(config, Some(waker)).and_then(|(session, events)| {
            session.say_with(message, &[picture])?;
            Ok((session, events))
        });
        match started {
            Ok(s) => {
                self.session = Some(s);
                self.state = State::Running;
                self.started = Some(Instant::now());
                self.last_event = self.started;
            }
            Err(err) => self.state = State::Failed(format!("{} не запускается: {err}", self.label)),
        }
    }

    /// The picture could not be written: nothing to ask with.
    pub fn fail(&mut self, why: String) {
        self.cancel();
        self.state = State::Failed(why);
    }

    /// Stop the agent (it is killed with its session).
    pub fn cancel(&mut self) {
        self.session = None;
        if self.state == State::Running || self.state == State::Waiting {
            self.state = State::Idle;
        }
    }

    /// Take what the agent said; `true` when the answer just finished.
    pub fn poll(&mut self, now: Instant) -> bool {
        let mut finished = false;
        let mut events = Vec::new();
        if let Some((_, rx)) = &self.session {
            events.extend(rx.try_iter());
        }
        if !events.is_empty() {
            self.last_event = Some(now);
        }
        for event in events {
            match event {
                Event::Text { id, delta } => {
                    if self.text_id.as_ref().is_some_and(|t| *t != id) && !self.text.trim().is_empty() {
                        self.text.push_str("\n\n");
                    }
                    self.text_id = Some(id);
                    self.text.push_str(&delta);
                }
                // Looking needs no permission: anything else is refused.
                Event::Approval(a) => {
                    if let Some((session, _)) = &self.session {
                        let _ = session.answer(&a.id, Decision::Deny);
                    }
                }
                Event::TurnFinished { ok: true, .. } if !self.text.trim().is_empty() => {
                    self.state = State::Done;
                    finished = true;
                    if let Some((session, _)) = &self.session {
                        session.close();
                    }
                }
                Event::TurnFinished { error, .. } => {
                    self.state = State::Failed(error.unwrap_or_else(|| format!("{} не ответил", self.label)));
                    self.session = None;
                }
                Event::Error(e) if self.state == State::Running => self.state = State::Failed(e),
                Event::Exited { .. } => {
                    if self.state == State::Running {
                        self.state = State::Failed(format!("{} завершился без ответа", self.label));
                    }
                    self.session = None;
                }
                _ => {}
            }
        }
        if self.state == State::Running && self.last_event.is_some_and(|t| now.duration_since(t) > QUIET) {
            self.fail(format!("{} молчал {} мин и остановлен; спросите ещё раз", self.label, QUIET.as_secs() / 60));
        }
        finished
    }

    /// Seconds since the question went (for «смотрит… 6 с»).
    pub fn elapsed(&self, now: Instant) -> u64 {
        self.started.map_or(0, |s| now.duration_since(s).as_secs())
    }

    /// When the window must look again: the arrows settle, a second ticks
    /// while the agent works.
    pub fn next_wake(&self, now: Instant) -> Option<Instant> {
        let tick = (self.state == State::Running).then(|| now + Duration::from_millis(1000 - (self.elapsed_ms(now) % 1000)));
        [self.due.as_ref().map(|(at, _)| *at), tick].into_iter().flatten().min()
    }

    fn elapsed_ms(&self, now: Instant) -> u64 {
        self.started.map_or(0, |s| now.duration_since(s).as_millis() as u64)
    }

    /// The card has something to show.
    pub fn shown(&self) -> bool {
        self.state != State::Idle || !self.text.is_empty()
    }

    /// Hide the card: the agent stops and the answer goes.
    pub fn dismiss(&mut self) {
        self.cancel();
        self.state = State::Idle;
        self.text.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arrows(n: u32) -> Arrows {
        (1..=n).map(|i| (i, (0.0, 0.0), (i as f32 * 10.0, 5.0))).collect()
    }

    #[test]
    fn arrows_settle_before_they_are_asked_about() {
        let mut a = Analyst::default();
        let t0 = Instant::now();
        a.note(Vec::new(), t0);
        assert!(a.take_due(t0 + SETTLE * 2).is_none(), "no arrows, no question");
        a.note(arrows(1), t0);
        assert!(a.take_due(t0 + SETTLE / 2).is_none(), "still settling");
        // A second arrow in the meantime starts the wait over.
        a.note(arrows(2), t0 + SETTLE / 2);
        assert!(a.take_due(t0 + SETTLE).is_none());
        assert_eq!(a.next_wake(t0 + SETTLE), Some(t0 + SETTLE / 2 + SETTLE));
        assert_eq!(a.take_due(t0 + SETTLE * 2), Some(arrows(2)));
        assert_eq!(a.state, State::Waiting);
        // The same arrows again are not asked again; «Заново» is.
        a.note(arrows(2), t0 + SETTLE * 3);
        assert!(a.take_due(t0 + SETTLE * 9).is_none());
        a.again(arrows(2), t0 + SETTLE * 9);
        assert_eq!(a.take_due(t0 + SETTLE * 9), Some(arrows(2)));
    }

    #[test]
    fn a_missing_agent_is_a_failure_in_words() {
        let mut a = Analyst::default();
        let agent = Agent { provider: nova_agent::Provider::CLAUDE, model: None, program: Some("/bin/false".into()) };
        // A picture that is not there: the message cannot go.
        a.ask(&agent, "/nonexistent/x.png".into(), "?", "", std::sync::Arc::new(|| {}));
        assert!(matches!(&a.state, State::Failed(why) if why.starts_with("Claude")), "{:?}", a.state);
        a.dismiss();
        assert!(!a.shown());
    }
}
