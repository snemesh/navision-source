// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Messages the user says while the agent works ([`nova_agent::follow`]):
//! queued in the session until its turn is over, or steered into the
//! running turn where its CLI can take that.
//!
//! The queue is part of the session's description
//! ([`SessionInfo::queued`]): saved with it, shown by every window, kept
//! over a restart of the service. A turn that ends well sends the first
//! queued message (one per turn, as said); a turn stopped or failed, an
//! agent that crashed and a service that restarted hold the queue
//! ([`SessionInfo::queue_held`]) until the user goes on («Продолжить»)
//! or sends a message of their own. Driven by requests and the agent's
//! turns; nothing waits on a timer.
//!
//! A message leaves the queue only once it went ([`Hub::send_queued_one`]):
//! a CLI that did not take it (a steer refused, a pipe broken, a CLI that
//! reads nothing) leaves it where it was, under its number and with its
//! files, and the user sees it still queued (#1126).
//!
//! The files of a queued message are the service's copies; its pictures
//! go inside the message as they were read, while the service runs. After
//! a restart only their paths are left: the agent is told them as files.
//!
//! [`SessionInfo::queued`]: nova_agent::wire::SessionInfo::queued
//! [`SessionInfo::queue_held`]: nova_agent::wire::SessionInfo::queue_held

use super::{brought::Brought, no_session, say::Said, Hub, Slot};
use crate::files::Stored;
use nova_agent::{
    follow::{Follow, QueueAction, Queued},
    wire::{Item, State},
};
use std::{collections::{HashMap, HashSet}, time::Instant};

/// The most messages a session queues: a person types a few while a turn
/// runs; a client that sends more (a loop gone wrong) is refused, so the
/// description saved with every change stays small.
const MOST_QUEUED: usize = 50;

/// What a session keeps of its queue besides its description: the files
/// of each message as copied (pictures read), and the last number given.
#[derive(Default)]
pub(super) struct Later {
    files: HashMap<u64, Vec<Stored>>,
    /// The messages the microphone heard ([`Brought::heard`]); while the service runs, as the pictures read.
    heard: HashSet<u64>,
    /// The messages a dispatcher's secretary passed on while it worked ([`Brought::relayed`], [`Hub::pass_on_later`]);
    /// while the service runs.
    relayed: HashSet<u64>,
    /// When each was said ([`Brought::said_at`]); while the service runs.
    pub(in crate::hub) at: HashMap<u64, i64>,
    /// Said by the person themself ([`Brought::person`]): kept in memory only, never on disk.
    person: HashSet<u64>,
    last: u64,
}

impl Slot {
    /// Its agent works on a turn (or waits for an answer within one).
    fn busy(&self) -> bool {
        matches!(self.info.state, State::Working | State::Waiting)
    }

    pub(super) fn queue(&mut self, text: &str, files: Vec<Stored>, brought: Brought) -> Result<(), String> {
        if self.info.queued.len() >= MOST_QUEUED {
            return Err(crate::words::chat::queue_full(MOST_QUEUED));
        }
        let n = self.info.queued.iter().map(|q| q.n).max().unwrap_or(0).max(self.later.last) + 1;
        self.later.last = n;
        let attachments = files.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
        self.info.queued.push(Queued { delivery: brought.delivery,
            n, text: text.into(), attachments, aside: brought.aside, reaction: brought.reaction });
        self.later.files.insert(n, files);
        self.later.at.insert(n, brought.said_at.unwrap_or_else(super::now_ms));
        if brought.heard {
            self.later.heard.insert(n);
        }
        if brought.relayed {
            self.later.relayed.insert(n);
        }
        if brought.person {
            self.later.person.insert(n);
        }
        Ok(())
    }

    /// Queued message `n` as it goes, still in the queue: its text, files,
    /// side answer and reaction.
    fn queued_one(&self, n: u64) -> Option<(String, Vec<Stored>, Brought)> {
        let q = self.info.queued.iter().find(|q| q.n == n)?;
        let files = self.later.files.get(&n).cloned().unwrap_or_else(|| super::say::uncopied(q.attachments.clone()));
        let mut brought = Brought::new(q.aside.clone(), q.reaction.clone());
        brought.delivery = q.delivery.clone();
        brought.heard = self.later.heard.contains(&n);
        brought.relayed = self.later.relayed.contains(&n);
        brought.said_at = self.later.at.get(&n).copied();
        brought.person = self.later.person.contains(&n);
        Some((q.text.clone(), files, brought))
    }

    /// Queued message `n` out of the queue: it went, or the user removed it.
    /// Queued message `n` out of the queue: what it was.
    fn unqueue(&mut self, n: u64) -> Option<Queued> {
        let at = self.info.queued.iter().position(|q| q.n == n)?;
        self.later.files.remove(&n);
        self.later.at.remove(&n);
        self.later.heard.remove(&n);
        self.later.relayed.remove(&n);
        self.later.person.remove(&n);
        Some(self.info.queued.remove(at))
    }
}

/// What became of a queued message given to its CLI.
enum Sent {
    /// It went: out of the queue.
    Went,
    /// Its CLI cannot take it now (no steer): it stays as it was.
    Kept,
}

impl Hub {
    /// The user's message with `follow` ([`nova_agent::wire::Request::Say`]):
    /// at once when the agent rests (and a held queue goes on after it);
    /// else into the running turn or the queue.
    pub(super) fn say_following(&mut self, id: u64, text: &str, files: Vec<Stored>, follow: Follow, now: Instant) -> Result<(), String> {
        // Written to, queued or steered, a snoozed chat is back.
        self.unsnooze(id);
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        // The side answer brought back with this message and its reaction ([`Hub::carry`]) go with it.
        let aside = std::mem::take(&mut slot.carried);
        if follow.is_direct() || !slot.busy() {
            slot.info.queue_held = false;
            self.say_user_with(id, text, &files, aside, now)?;
            // A turn of the person's words: a talk's quick voice speaks first ([`super::quick`]).
            self.quick_ask(id);
            return Ok(());
        }
        let aside = match follow {
            Follow::Steer => match self.steer(id, text, &files, aside, now)? {
                None => return Ok(()),
                Some(aside) => aside,
            },
            _ => aside,
        };
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        slot.queue(text, files, aside)?;
        tracing::info!(id, queued = slot.info.queued.len(), "a message waits for the turn's end");
        self.store.save(&slot.info, false);
        Ok(())
    }

    /// Words passed on to session `id` in the person's name while its turn runs wait for the turn's end, as the
    /// person's own queued message does, and are then a turn of their own. `None`: it rests, nothing waits.
    /// `person`: the voice passes on words the person said in its own turn ([`Brought::person`]).
    pub(super) fn pass_on_later(&mut self, id: u64, text: &str, person: bool) -> Option<Result<(), String>> {
        let slot = self.sessions.get_mut(&id).filter(|s| s.busy())?;
        let queued = slot.queue(text, Vec::new(), Brought { relayed: true, person, ..Default::default() });
        if queued.is_ok() {
            tracing::info!(id, queued = slot.info.queued.len(), "words passed on wait for the turn's end");
            self.store.save(&slot.info, false);
        }
        Some(queued)
    }

    /// The user's message to session `id` with the side answer it brings
    /// back: the agent hears it ahead of the message.
    fn say_user_with(&mut self, id: u64, text: &str, files: &[Stored], aside: Brought, now: Instant) -> Result<(), String> {
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.carried = aside;
        }
        self.say_by_user(id, text, files, now)
    }

    /// Steer `text` (and the side answer it brings back, ahead of it) into
    /// session `id`'s running turn; `Ok(Some(aside))`: its CLI cannot now,
    /// nothing was sent.
    fn steer(&mut self, id: u64, text: &str, files: &[Stored], aside: Brought, now: Instant) -> Result<Option<Brought>, String> {
        let said_at = aside.said_at.unwrap_or_else(super::now_ms);
        let mut missed = self.missed(id, true, said_at);
        missed.extend(self.thoughts_ahead(id));
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let mut said = Said::new(text, files);
        let Some(agent) = slot.agent.as_ref() else { return Ok(Some(aside)) };
        // What it missed in a voice talk goes ahead of the words ([`super::quick`]); refused, it waits in the journal.
        let body = nova_agent::quick::ahead(&aside.spoken(missed, slot.info.role), &aside.told(&said.text));
        said.text = nova_agent::aloud::told(&body, aside.aloud.as_ref());
        if !agent.steer(&said.text, &said.pictures).map_err(|e| e.to_string())? {
            return Ok(Some(aside));
        }
        slot.quiet_since = now;
        slot.info.person_at = Some(said_at);
        if aside.person {
            slot.person_heard();
        }
        let attachments = files.iter().map(|f| f.path.to_string_lossy().into_owned()).collect();
        slot.record(Item::User { relayed: false, aloud: aside.aloud.map(Box::new), delivery: aside.delivery.map(Box::new),
            text: text.into(), attachments, source: None, aside: aside.aside, reaction: aside.reaction });
        self.store.save(&slot.info, false);
        if let Some(parent) = slot.info.parent {
            let line = super::updates::said(id, &slot.info.title, text);
            self.tell_parent_said(parent, id, line);
        }
        // Words steered into a turn are the person's input as much as words said at rest (#1722).
        self.ledger_input(id, text, !files.is_empty());
        Ok(None)
    }

    /// [`nova_agent::wire::Request::Queued`].
    pub(super) fn queued(&mut self, id: u64, n: u64, action: QueueAction, now: Instant) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let gone = || crate::words::chat::queued_gone().to_string();
        match action {
            QueueAction::Edit { text } => {
                let q = slot.info.queued.iter_mut().find(|q| q.n == n).ok_or_else(gone)?;
                q.text = text;
            }
            QueueAction::Remove => {
                let removed = slot.unqueue(n).ok_or_else(gone)?;
                self.not_said(id, removed.delivery);
            }
            QueueAction::Now => {
                let busy = slot.busy();
                slot.queued_one(n).ok_or_else(gone)?;
                // Sent by the user's hand: a snoozed chat is back.
                self.unsnooze(id);
                if !busy {
                    if let Some(slot) = self.sessions.get_mut(&id) {
                        slot.info.queue_held = false;
                    }
                    let said = self.send_queued_one(id, n, |hub, text, files, aside| hub.say_user_with(id, text, files, aside, now).map(|()| Sent::Went));
                    // Not taken: it waits, held, for the user to go on; taken, a turn of the person's words.
                    match said {
                        Ok(_) => self.quick_ask(id),
                        Err(_) => self.hold_queue(id),
                    }
                    return said.map(drop);
                }
                let sent = self.send_queued_one(id, n, |hub, text, files, aside| {
                    Ok(if hub.steer(id, text, files, aside, now)?.is_none() { Sent::Went } else { Sent::Kept })
                })?;
                // In its place: this CLI cannot take it in the turn.
                if let Sent::Kept = sent {
                    return Err(crate::words::chat::cannot_steer().into());
                }
            }
        }
        if let Some(slot) = self.sessions.get(&id) {
            self.store.save(&slot.info, false);
        }
        Ok(())
    }

    /// Words a phone delivered (`delivery`) to session `id` will not reach its agent: its talk is told
    /// ([`nova_agent::wire::Message::NotSaid`]) when a phone holds it; words of no phone, or a window holding the
    /// talk, tell nothing (an older window could not read it: `server::Client::not_said`).
    pub(super) fn not_said(&mut self, id: u64, delivery: Option<nova_agent::follow::Delivery>) {
        let (Some(delivery), Some(slot)) = (delivery, self.sessions.get_mut(&id)) else { return };
        tracing::info!(id, "a phone's words will not reach the agent: its talk is told");
        slot.talk.push_to_phone(&nova_agent::wire::Message::NotSaid { id, delivery });
    }

    /// [`nova_agent::wire::Request::ResumeQueue`]: the held queue goes on.
    pub(super) fn resume_queue(&mut self, id: u64, now: Instant) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        slot.info.queue_held = false;
        self.store.save(&slot.info, false);
        self.send_queued(id, now);
        Ok(())
    }

    /// Session `id`'s turn is over (`failed`: stopped, failed, crashed): the
    /// first queued message goes, or the queue is held.
    pub(super) fn turn_over_queue(&mut self, id: u64, failed: bool, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id).filter(|s| !s.info.queued.is_empty()) else { return };
        if failed && !slot.info.queue_held {
            slot.info.queue_held = true;
            self.store.save(&slot.info, false);
            return;
        }
        self.send_queued(id, now);
    }

    /// «Стоп»: what is queued waits for the user.
    pub(super) fn hold_queue(&mut self, id: u64) {
        if let Some(slot) = self.sessions.get_mut(&id).filter(|s| !s.info.queued.is_empty()) {
            slot.info.queue_held = true;
            self.store.save(&slot.info, false);
        }
    }

    /// The first queued message of session `id`, if its agent rests and
    /// the queue is not held.
    fn send_queued(&mut self, id: u64, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.info.queue_held || slot.busy() {
            return;
        }
        let Some(n) = slot.info.queued.first().map(|q| q.n) else { return };
        let said = |hub: &mut Hub, text: &str, files: &[Stored], aside| hub.say_user_with(id, text, files, aside, now).map(|()| Sent::Went);
        match self.send_queued_one(id, n, said) {
            // A turn of the person's words, as one that went at once: a talk's quick voice speaks first (a phone's
            // phrase heard while the agent worked waits here, [`super::quick`]).
            Ok(_) => self.quick_ask(id),
            Err(err) => {
                // It stays first in the queue, held until the user goes on.
                tracing::warn!(id, %err, "a queued message did not go");
                if let Some(slot) = self.sessions.get_mut(&id) {
                    slot.record(Item::Agent { event: nova_agent::Event::Error(crate::words::chat::follow_not_sent(&err)) });
                    slot.info.queue_held = true;
                    self.store.save(&slot.info, false);
                }
            }
        }
    }
}

impl Hub {
    /// Give queued message `n` of session `id` to its CLI with `send`; it
    /// leaves the queue only once it went. Kept or failed, it stays where
    /// it was, under its number with its files, and the side answer it
    /// would have brought is not left for the next message either.
    fn send_queued_one(&mut self, id: u64, n: u64, send: impl FnOnce(&mut Hub, &str, &[Stored], Brought) -> Result<Sent, String>)
        -> Result<Sent, String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        let (text, files, aside) = slot.queued_one(n).ok_or_else(|| crate::words::chat::queued_gone().to_string())?;
        let carried = slot.carried.clone();
        let relayed = aside.relayed;
        let sent = send(self, &text, &files, aside);
        let Some(slot) = self.sessions.get_mut(&id) else { return sent };
        match sent {
            Ok(Sent::Went) => {
                slot.unqueue(n);
                self.store.save(&slot.info, false);
                // What its secretary passed on is its turn now: that turn's answer goes back ([`super::secretary`]).
                if relayed {
                    self.passed_on(id);
                }
            }
            Ok(Sent::Kept) | Err(_) => slot.carried = carried,
        }
        sent
    }
}

/// A session read back, after a restart of the service or from the
/// archive: what it had queued waits for the user, since the end of the
/// turn it waited for will not come.
pub(super) fn held_when_back(info: &mut nova_agent::wire::SessionInfo) {
    info.queue_held = !info.queued.is_empty();
    // Nor is a phrase heard judged any more: one cut by a fall is gone, a stop queued it (`super::whom`).
    info.judging = 0;
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        follow::{Follow, QueueAction},
        wire::{Item, Message, Request, State},
        Event,
    };

    fn say(id: u64, text: &str, follow: Follow) -> Request {
        Request::Say { id, text: text.into(), attachments: Vec::new(), follow, aside: None, reaction: None, heard: false }
    }

    fn info(w: &World, id: u64) -> nova_agent::wire::SessionInfo {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap()
    }

    fn queued(w: &World, id: u64) -> Vec<String> {
        info(w, id).queued.into_iter().map(|q| q.text).collect()
    }

    /// A chat whose agent works on its first message.
    fn working() -> (World, u64) {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(w.ask(Request::say(id, "собери release")), Message::Ok);
        assert_eq!(info(&w, id).state, State::Working);
        (w, id)
    }

    #[test]
    fn a_queued_message_waits_for_the_turn_and_goes_one_per_turn() {
        let (mut w, id) = working();
        assert_eq!(w.ask(say(id, "и прогони тесты", Follow::Queue)), Message::Ok);
        assert_eq!(w.ask(say(id, "и обнови доки", Follow::Queue)), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said, ["собери release"], "the agent hears nothing yet");
        assert_eq!(queued(&w, id), ["и прогони тесты", "и обнови доки"]);
        assert!(!w.seen().iter().any(|e| e.item == Item::user("и прогони тесты")), "not in the chat before it goes");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().said, ["собери release", "и прогони тесты"]);
        assert_eq!((info(&w, id).state, queued(&w, id)), (State::Working, vec!["и обнови доки".to_string()]));
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().said.len(), 3);
        assert!(queued(&w, id).is_empty());
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(info(&w, id).state, State::Idle);
    }

    #[test]
    fn a_steer_goes_into_the_turn_and_one_the_cli_cannot_take_is_queued() {
        let (mut w, id) = working();
        assert_eq!(w.ask(say(id, "без release, только debug", Follow::Steer)), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().steered, ["без release, только debug"]);
        assert!(w.seen().iter().any(|e| e.item == Item::user("без release, только debug")), "in the chat at once");
        assert!(queued(&w, id).is_empty());
        w.fakes.lock().unwrap().no_steer = true;
        assert_eq!(w.ask(say(id, "и тесты", Follow::Steer)), Message::Ok);
        assert_eq!(queued(&w, id), ["и тесты"], "it cannot: queued");
        // At rest every message goes at once, whatever it asks.
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(say(id, "спасибо", Follow::Queue)), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("спасибо"));
    }

    #[test]
    fn a_side_answer_goes_with_a_steer_and_a_queued_message_brings_a_snoozed_chat_back() {
        let (mut w, id) = working();
        let carried = nova_agent::aside::Carried::new("что такое PTY?", "Псевдотерминал.");
        let steer = Request::Say { id, text: "опиши это".into(), attachments: Vec::new(), follow: Follow::Steer, aside: Some(carried.clone()), reaction: None, heard: false };
        assert_eq!(w.ask(steer), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().steered, [nova_agent::aside::told("опиши это", &carried)], "heard ahead of the steer");
        let user = Item::User { relayed: false, aloud: None, delivery: None,
            text: "опиши это".into(), attachments: vec![], source: None, aside: Some(carried), reaction: None };
        assert!(w.seen().iter().any(|e| e.item == user), "the journal keeps it beside the message");
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        let later = now_ms + 3 * 3_600_000;
        assert_eq!(w.ask(Request::Snooze { id, until: Some(later) }), Message::Ok);
        assert_eq!(w.ask(say(id, "и тесты", Follow::Queue)), Message::Ok);
        assert_eq!((info(&w, id).snoozed, queued(&w, id)), (None, vec!["и тесты".to_string()]), "written to, it is back");
    }

    #[test]
    fn a_queued_side_answer_waits_with_its_own_message_and_a_queued_one_going_leaves_a_snooze() {
        let (mut w, id) = working();
        assert_eq!(w.ask(say(id, "сначала это", Follow::Queue)), Message::Ok);
        let carried = nova_agent::aside::Carried::new("что такое PTY?", "Псевдотерминал.");
        let with = Request::Say { id, text: "потом это".into(), attachments: Vec::new(), follow: Follow::Queue, aside: Some(carried.clone()), reaction: None, heard: false };
        assert_eq!(w.ask(with), Message::Ok);
        assert_eq!(info(&w, id).queued[1].aside, Some(carried.clone()), "kept with its message, over a restart too");
        let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        assert_eq!(w.ask(Request::Snooze { id, until: Some(now_ms + 3 * 3_600_000) }), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("сначала это"), "the first goes as typed");
        assert!(info(&w, id).snoozed.is_some(), "a queued message going on its own does not bring it back");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().said.last(), Some(&nova_agent::aside::told("потом это", &carried)), "the side answer with its own");
    }

    #[test]
    fn a_stopped_turn_holds_the_queue_until_the_user_goes_on() {
        let (mut w, id) = working();
        w.ask(say(id, "раз", Follow::Queue));
        w.ask(say(id, "два", Follow::Queue));
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        w.agent(Event::TurnFinished { ok: false, error: Some("interrupted".into()) });
        assert!(info(&w, id).queue_held);
        assert_eq!(w.fakes.lock().unwrap().said.len(), 1, "nothing went");
        // Edited and removed while held; nothing starts.
        let ns: Vec<u64> = info(&w, id).queued.iter().map(|q| q.n).collect();
        assert_eq!(w.ask(Request::Queued { id, n: ns[0], action: QueueAction::Edit { text: "раз, но иначе".into() } }), Message::Ok);
        assert_eq!(w.ask(Request::Queued { id, n: ns[1], action: QueueAction::Remove }), Message::Ok);
        assert!(matches!(w.ask(Request::Queued { id, n: ns[1], action: QueueAction::Remove }), Message::Error { .. }));
        assert_eq!(w.fakes.lock().unwrap().said.len(), 1);
        assert_eq!(w.ask(Request::ResumeQueue { id }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("раз, но иначе"));
        assert!(!info(&w, id).queue_held && queued(&w, id).is_empty());
    }

    #[test]
    fn a_message_of_the_users_own_goes_on_with_a_held_queue() {
        let (mut w, id) = working();
        w.ask(say(id, "потом это", Follow::Queue));
        w.agent(Event::TurnFinished { ok: false, error: Some("API error".into()) });
        assert!(info(&w, id).queue_held, "a failed turn holds it");
        w.ask(say(id, "попробуй ещё раз", Follow::Steer));
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("попробуй ещё раз"), "at rest: at once");
        assert!(!info(&w, id).queue_held);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("потом это"));
    }

    #[test]
    fn now_steers_a_queued_message_or_sends_it_at_rest() {
        let (mut w, id) = working();
        w.ask(say(id, "раз", Follow::Queue));
        w.ask(say(id, "два", Follow::Queue));
        let second = info(&w, id).queued[1].n;
        assert_eq!(w.ask(Request::Queued { id, n: second, action: QueueAction::Now }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().steered, ["два"]);
        assert_eq!(queued(&w, id), ["раз"]);
        w.fakes.lock().unwrap().no_steer = true;
        let first = info(&w, id).queued[0].n;
        assert!(matches!(w.ask(Request::Queued { id, n: first, action: QueueAction::Now }), Message::Error { .. }));
        assert_eq!(info(&w, id).queued.iter().map(|q| (q.n, q.text.as_str())).collect::<Vec<_>>(), [(first, "раз")], "back in its place");
    }

    #[test]
    fn the_queue_is_kept_with_the_session_and_held_after_a_restart() {
        let (mut w, id) = working();
        w.ask(say(id, "после перезапуска", Follow::Queue));
        let mut w = w.restart();
        let i = info(&w, id);
        assert_eq!((i.queued.len(), i.queue_held, i.state), (1, true, State::Asleep));
        assert_eq!(w.ask(Request::ResumeQueue { id }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("после перезапуска"));
    }

    #[test]
    fn a_turn_cut_by_a_restart_is_told_in_the_chat_once() {
        let (w, id) = working();
        let cut = |w: &mut World| {
            w.ask(Request::Attach { id, after: 0 });
            w.seen().iter().filter(|e| matches!(&e.item, Item::Agent { event: Event::Error(text) } if text.contains("ход прерван"))).count()
        };
        let mut w = w.restart();
        assert_eq!((info(&w, id).state, cut(&mut w)), (State::Asleep, 1), "the chat says why no answer came");
        let mut w = w.restart();
        assert_eq!(cut(&mut w), 1, "not said again at the next start");
        let other = w.create();
        let mut w = w.restart();
        w.ask(Request::Attach { id: other, after: 0 });
        assert!(w.seen().is_empty(), "a chat that was not working hears nothing");
    }

    #[test]
    fn a_chat_back_from_the_archive_holds_its_queue() {
        let (mut w, id) = working();
        w.ask(say(id, "очередь перед архивом", Follow::Queue));
        assert_eq!(w.ask(Request::CloseTree { id, with_work: true }), Message::Ok);
        assert_eq!(w.ask(Request::reopen(id)), Message::Ok);
        let i = info(&w, id);
        assert_eq!((i.queued.len(), i.queue_held, i.state), (1, true, State::Asleep), "held, as after a restart");
        // The user's own message goes first and the queue after its turn, as ever.
        assert_eq!(w.ask(Request::say(id, "новое после возврата")), Message::Ok);
        w.agent(Event::TurnFinished { ok: true, error: None });
        let said = w.fakes.lock().unwrap().said.clone();
        assert_eq!(said[said.len() - 2..], ["новое после возврата".to_string(), "очередь перед архивом".to_string()]);
    }

    /// #1126: a message leaves the queue only once it went.
    #[test]
    fn a_queued_message_the_cli_did_not_take_stays_in_its_place() {
        let (mut w, id) = working();
        w.ask(say(id, "раз", Follow::Queue));
        w.ask(say(id, "два", Follow::Queue));
        let n = info(&w, id).queued[0].n;
        w.fakes.lock().unwrap().stuck = true;
        let now = Request::Queued { id, n, action: QueueAction::Now };
        assert!(matches!(w.ask(now.clone()), Message::Error { .. }), "the steer failed");
        assert_eq!(queued(&w, id), ["раз", "два"], "and nothing left the queue");
        // The turn ends while the CLI still reads nothing: the first does not go and is kept.
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!((queued(&w, id), info(&w, id).queue_held), (vec!["раз".to_string(), "два".to_string()], true), "held, not lost");
        w.fakes.lock().unwrap().stuck = false;
        assert_eq!(w.ask(Request::ResumeQueue { id }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("раз"));
        assert_eq!(queued(&w, id), ["два"]);
    }

    /// #1126: a message its CLI cannot steer stays under its number, with its files.
    #[test]
    fn a_message_the_cli_cannot_steer_keeps_its_number_and_files() {
        let (mut w, id) = working();
        let file = w.dir.join("note.txt");
        std::fs::create_dir_all(&w.dir).unwrap();
        std::fs::write(&file, "заметка").unwrap();
        let with = Request::Say { id, text: "вот файл".into(), attachments: vec![file.to_string_lossy().into_owned()], follow: Follow::Queue, aside: None, reaction: None, heard: false };
        assert_eq!(w.ask(with), Message::Ok);
        let n = info(&w, id).queued[0].n;
        w.fakes.lock().unwrap().no_steer = true;
        assert!(matches!(w.ask(Request::Queued { id, n, action: QueueAction::Now }), Message::Error { .. }));
        let q = &info(&w, id).queued;
        assert_eq!((q.len(), q[0].n), (1, n), "back in its place under its own number");
        let slot = &w.hub.sessions[&id];
        assert_eq!(slot.later.files.keys().copied().collect::<Vec<_>>(), [n], "its files under the same number");
    }

    /// #1126 at rest: «Отправить сейчас» that its CLI did not take keeps the
    /// message, and the queue waits for the user rather than for a turn.
    #[test]
    fn a_queued_message_sent_now_at_rest_and_not_taken_stays_held() {
        let (mut w, id) = working();
        w.ask(say(id, "раз", Follow::Queue));
        assert_eq!(w.ask(Request::Interrupt { id }), Message::Ok);
        w.agent(Event::TurnFinished { ok: false, error: None });
        assert_eq!(info(&w, id).state, State::Idle);
        let n = info(&w, id).queued[0].n;
        w.fakes.lock().unwrap().stuck = true;
        assert!(matches!(w.ask(Request::Queued { id, n, action: QueueAction::Now }), Message::Error { .. }));
        assert_eq!((queued(&w, id), info(&w, id).queue_held), (vec!["раз".to_string()], true));
    }
}
