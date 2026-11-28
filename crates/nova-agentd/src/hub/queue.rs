// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The queue of an LLM profile's server: a server that takes so many tasks
//! at once (`Runner::slots`; a local model answering one request at a time
//! takes 1) gets no more of a dispatcher's tasks. A message to a task
//! while its server is full waits here, in the order said, with the task
//! shown as queued (`Brief::queued`); when a task on that server finishes
//! its turn or stops, the first waiting message goes. Only a dispatcher's
//! tasks wait: a chat the user started goes at once, the user wants it
//! now. Driven by the agents' events; nothing polls. The queue is kept
//! over a restart of the service, like the dispatchers' updates
//! ([`super::promises`]): its tasks wait again, and the first goes once the
//! service is back (no agent runs then, the server is free).

use super::Hub;
use crate::files::Stored;
use nova_agent::{
    profiles::Profiles,
    wire::{Item, State},
    Event,
};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, sync::Arc, time::Instant};

/// How many tasks profile `name`'s server takes at once; `None`: no limit
/// (and no such profile). Read as a task is said to (tests give a stand-in).
pub type Slots = Arc<dyn Fn(&str) -> Option<u32> + Send + Sync>;

/// The user's profiles file: a small file, read like Settings' models.
pub fn from_profiles() -> Slots {
    Arc::new(|name| Profiles::user().get(name).ok().flatten().and_then(|p| p.runner.slots))
}

/// A message that waits for its server.
#[derive(Serialize, Deserialize)]
pub(super) struct Held {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delivery: Option<nova_agent::follow::Delivery>,
    id: u64,
    text: String,
    #[serde(default, with = "kept_files")]
    files: Vec<Stored>,
    #[serde(default)]
    source: Option<String>,
    /// An answer said aloud, this message ([`super::voiced_asks`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voiced: Option<super::voiced_asks::Mark>,
    /// Heard by the microphone ([`super::brought::Brought::heard`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    heard: bool,
    /// The rest of what the user's message brought ([`super::brought::Brought`]): it waits with its own message,
    /// not in the session's slot, where the next message would take it and a restart would lose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    aside: Option<nova_agent::aside::Carried>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reaction: Option<nova_agent::reaction::Reaction>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    relayed: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    person: bool,
    /// When it was said (Unix ms): how long the person was away is counted to their words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    said_at: Option<i64>,
}

/// The messages waiting, oldest first.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct Queue(VecDeque<Held>);

impl Queue {
    pub(super) fn has(&self, id: u64) -> bool {
        self.0.iter().any(|h| h.id == id)
    }

    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    /// Session `id`'s last waiting message is the answer said aloud `mark`.
    pub(super) fn mark_voiced(&mut self, id: u64, mark: super::voiced_asks::Mark) {
        if let Some(h) = self.0.iter_mut().rev().find(|h| h.id == id) {
            h.voiced = Some(mark);
        }
    }

    /// The answers said aloud that wait, with their sessions.
    pub(super) fn voiced_marks(&self) -> Vec<(u64, super::voiced_asks::Mark)> {
        self.0.iter().filter_map(|h| Some((h.id, h.voiced.clone()?))).collect()
    }

    /// The sessions whose messages wait, oldest first.
    #[cfg(test)] // the test world's check that the hub settled
    pub(super) fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.0.iter().map(|h| h.id)
    }
}

/// A waiting message's files as kept on disk: where the copy is, not a
/// picture's bytes (read again from the copy as the queue is read back).
mod kept_files {
    use crate::files::Stored;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::path::PathBuf;

    #[derive(Serialize, Deserialize)]
    struct File {
        path: PathBuf,
        #[serde(default)]
        told: Option<String>,
        #[serde(default)]
        picture: bool,
    }

    pub fn serialize<S: Serializer>(files: &[Stored], s: S) -> Result<S::Ok, S::Error> {
        let kept: Vec<File> = files.iter().map(|f| File { path: f.path.clone(), told: f.told.clone(), picture: f.picture.is_some() }).collect();
        kept.serialize(s)
    }

    /// A picture that no longer reads goes by path, like any file.
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Stored>, D::Error> {
        let kept = Vec::<File>::deserialize(d)?;
        let picture = |f: &File| f.picture.then(|| nova_agent::Picture::read(&f.path).ok()).flatten();
        Ok(kept.into_iter().map(|f| Stored { picture: picture(&f), path: f.path, told: f.told }).collect())
    }
}

impl Hub {
    /// Whether a message to session `id` must wait: it is a dispatcher's
    /// task at rest on a profile whose server is full, or whose earlier
    /// messages wait already (the order is kept).
    /// Every message waits while the service makes way for its restart ([`super::drain`]).
    pub(super) fn must_wait(&self, id: u64) -> bool {
        let Some(slot) = self.sessions.get(&id) else { return false };
        if self.draining() {
            return true;
        }
        if !self.uses_model_slots(slot) || matches!(slot.info.state, State::Working | State::Waiting) {
            return false;
        }
        let Some(profile) = slot.info.profile.as_deref() else { return false };
        self.held.has(id) || self.full(profile)
    }

    // A drain can put ordinary chats in the queue too. When it ends,
    // the model's slot limit still applies only to tasks and scheduled runs.
    fn uses_model_slots(&self, slot: &super::Slot) -> bool {
        slot.info.parent.is_some() || self.repeats.runs(slot.info.id)
    }

    /// Profile `profile`'s server has as many turns under way as it takes.
    /// A turn waiting for the user's answer counts: once answered it works
    /// on, and a server that answers one at a time must not get two.
    /// A chat being named there counts as a turn too ([`super::name`]).
    pub(super) fn full(&self, profile: &str) -> bool {
        let Some(slots) = (self.slots)(profile) else { return false };
        let busy = self.sessions.values().filter(|s| s.info.profile.as_deref() == Some(profile) && matches!(s.info.state, State::Working | State::Waiting)).count();
        busy + usize::from(self.naming.busy_on(profile)) >= slots as usize
    }

    /// Keep a message to session `id` until its server is free.
    pub(super) fn hold(&mut self, id: u64, text: &str, files: &[Stored], source: Option<&str>) {
        let mut brought = super::brought::Brought::default();
        if let Some(slot) = self.sessions.get_mut(&id) {
            // What the user's message brought waits with it, and the next message brings its own: the side
            // answer and the reaction, that it was heard aloud ([`super::brought::Brought::heard`]), whose it is.
            if source.is_none() { brought = std::mem::take(&mut slot.carried); }
            // An answer said aloud waits with its mark ([`super::voiced_asks::Mark`]), not as the next message's origin.
            slot.carried.aloud = None;
            if slot.info.title.is_empty() {
                slot.info.title = super::say::title(text, files);
            }
            slot.held = true;
            self.store.save(&slot.info, false);
        }
        match self.draining() {
            true => tracing::info!(id, "the message waits for the service's restart"),
            false => tracing::info!(id, "the task waits for its model server"),
        }
        let super::brought::Brought { delivery, aside, reaction, heard, relayed, person, said_at, .. } = brought;
        let (text, files, source) = (text.into(), files.to_vec(), source.map(String::from));
        self.held.0.push_back(Held { delivery, id, text, files, source, voiced: None, heard, aside, reaction, relayed, person, said_at });
    }

    /// Send the waiting messages whose server has room now, oldest first;
    /// one of a session gone is dropped. Called when a turn ends or an
    /// agent stops.
    pub(super) fn release_held(&mut self, now: Instant) {
        // Not while a restart is made way for: they go after it ([`super::drain`]).
        if self.draining() {
            return;
        }
        let mut waiting = std::mem::take(&mut self.held.0);
        let mut later = VecDeque::new();
        while let Some(h) = waiting.pop_front() {
            let Some(slot) = self.sessions.get(&h.id) else { continue };
            // A session's own messages go in order: one behind a waiting one waits.
            let behind = later.iter().any(|w: &Held| w.id == h.id);
            if behind || (self.uses_model_slots(slot) && slot.info.profile.as_deref().is_some_and(|p| self.full(p))) {
                later.push_back(h);
                continue;
            }
            if let Some(slot) = self.sessions.get_mut(&h.id) {
                slot.held = later.iter().any(|w| w.id == h.id) || waiting.iter().any(|w| w.id == h.id);
                // Said aloud, after a restart too: it goes with its origin ([`nova_agent::aloud`]).
                let aloud = h.voiced.as_ref().map(|m| nova_agent::aloud::Aloud { question: m.approval.clone() });
                if h.source.is_none() {
                    let (delivery, aside, reaction) = (h.delivery.clone(), h.aside.clone(), h.reaction.clone());
                    let (heard, relayed, said_at, person) = (h.heard, h.relayed, h.said_at, h.person);
                    slot.carried = super::brought::Brought { delivery, aside, reaction, aloud, heard, relayed, said_at, person };
                } else {
                    slot.carried.aloud = aloud;
                }
            }
            if let Err(err) = self.say_as(h.id, &h.text, &h.files, h.source.as_deref(), now) {
                tracing::warn!(id = h.id, %err, "a waiting task's message did not go");
                self.record_error(h.id, crate::words::chat::queued_not_sent(&err));
                self.not_said(h.id, h.delivery.filter(|_| h.source.is_none()));
            }
        }
        self.held.0 = later;
    }

    /// The queue read back after a restart ([`super::promises`]): the
    /// messages of sessions still open wait again, their tasks queued.
    pub(super) fn revive_held(&mut self, queue: Queue) {
        let open: VecDeque<Held> = queue.0.into_iter().filter(|h| self.sessions.contains_key(&h.id)).collect();
        for h in &open {
            if let Some(slot) = self.sessions.get_mut(&h.id) {
                slot.held = true;
            }
        }
        self.held.0 = open;
        self.voiced_revived();
    }

    /// Session `id` no longer waits (stopped, archived): its messages go.
    pub(super) fn drop_held(&mut self, id: u64) {
        self.held.0.retain(|h| h.id != id);
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.held = false;
        }
        self.voiced_dropped(id);
    }

    fn record_error(&mut self, id: u64, error: String) {
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Agent { event: Event::Error(error) });
            slot.flush();
            slot.cool();
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Message, Request, Role, State},
        Autonomy, Brief, Event, Provider,
    };
    use std::sync::Arc;

    const LOCAL: &str = "Шлюз";

    fn dispatcher(w: &mut World) -> u64 {
        let Message::Created { id } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        id
    }

    /// A task of dispatcher `parent` on `profile`, not told anything yet.
    fn task(w: &mut World, parent: u64, profile: Option<&str>) -> u64 {
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let Message::Created { id } = w.ask(Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Auto, profile: profile.map(String::from), role: Role::Chat, parent: Some(parent) }) else { panic!() };
        id
    }

    fn state(w: &World, id: u64) -> State {
        w.hub.list().into_iter().find(|i| i.id == id).unwrap().state
    }

    fn brief(w: &mut World, id: u64) -> Brief {
        let Message::Brief { brief } = w.ask(Request::Brief { id }) else { panic!() };
        brief
    }

    /// What the tasks' agents were told (not the dispatcher's updates).
    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.iter().filter(|s| !s.starts_with(nova_agent::words::updates())).cloned().collect()
    }

    /// Dispatcher and its tasks a, b on the profile, which takes one at once.
    fn world() -> (World, u64, u64, u64) {
        let mut w = World::new(scratch());
        w.hub.set_slots(Arc::new(|p| (p == LOCAL).then_some(1)));
        let d = dispatcher(&mut w);
        let a = task(&mut w, d, Some(LOCAL));
        let b = task(&mut w, d, Some(LOCAL));
        (w, d, a, b)
    }

    #[test]
    fn a_task_waits_while_its_server_is_busy_and_goes_when_it_is_free() {
        let (mut w, _, a, b) = world();
        assert_eq!(w.ask(Request::say(a, "найди баги в files")), Message::Ok);
        w.resolved();
        assert_eq!(state(&w, a), State::Working);
        assert_eq!(w.ask(Request::say(b, "найди баги в voice")), Message::Ok);
        assert_eq!(state(&w, b), State::Asleep, "the server works on a");
        let waiting = brief(&mut w, b);
        assert!(waiting.queued);
        assert_eq!(waiting.title, "найди баги в voice", "named at once");
        assert!(super::super::updates::line(&waiting).contains("ждёт очереди"));
        assert_eq!(said(&w), ["найди баги в files"], "b's agent is told nothing yet");
        // a's own agent: the dispatcher's may start to hear of a's question.
        let a_speaks = w.fakes.lock().unwrap().speak.clone().unwrap();
        a_speaks.send(crate::hub::world::approval("a1")).unwrap();
        w.next();
        assert_eq!(state(&w, a), State::Waiting);
        assert_eq!(state(&w, b), State::Asleep, "a waits for an answer, then works on: b still waits");
        assert_eq!(w.ask(Request::Answer { id: a, approval: "a1".into(), decision: nova_agent::Decision::Allow }), Message::Ok);
        a_speaks.send(Event::TurnFinished { ok: true, error: None }).unwrap();
        w.next();
        assert_eq!(state(&w, b), State::Working, "a is done: b goes");
        w.resolved();
        assert!(!brief(&mut w, b).queued);
        assert_eq!(said(&w), ["найди баги в files", "найди баги в voice"]);
    }

    #[test]
    fn a_chat_and_the_subscription_never_wait() {
        let (mut w, d, a, _) = world();
        w.ask(Request::say(a, "раз"));
        let other = task(&mut w, d, None);
        w.ask(Request::say(other, "на подписке"));
        assert_eq!(state(&w, other), State::Working, "the subscription has no queue");
        let chat = w.create_on(Provider::CLAUDE, Some(LOCAL));
        w.ask(Request::say(chat, "сейчас"));
        assert_eq!(state(&w, chat), State::Working, "the user's own chat goes at once");
    }

    #[test]
    fn a_users_chat_does_not_wait_for_a_tasks_model_slot_after_drain() {
        let (mut w, _, a, _) = world();
        let chat = w.create_on(Provider::CLAUDE, Some(LOCAL));
        let (tx, _rx) = std::sync::mpsc::sync_channel(64);
        let installer = crate::server::Client::new(70, tx, None);
        assert_eq!(w.ask_as(&installer, Request::Drain { now: true }), Message::Ok);
        assert!(w.hub.draining());
        // The world normally asserts there are no waiting messages if the
        // server has room; during a drain, waiting is precisely what we want.
        w.hub.say(a, "задача", &[], w.now).unwrap();
        w.hub.say(chat, "вопрос", &[], w.now).unwrap();
        assert!(w.hub.held.has(chat));

        w.hub.drain_gone(installer.id, w.now);
        assert_eq!(state(&w, a), State::Working);
        assert_eq!(state(&w, chat), State::Working, "the user's chat can start even while the task takes the slot");
        assert!(!brief(&mut w, chat).queued);
    }

    #[test]
    fn a_stopped_waiting_task_leaves_the_queue() {
        let (mut w, _, a, b) = world();
        w.ask(Request::say(a, "раз"));
        w.resolved();
        w.ask(Request::say(b, "два"));
        assert_eq!(w.ask(Request::Interrupt { id: b }), Message::Ok);
        assert!(!brief(&mut w, b).queued);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(state(&w, b), State::Asleep, "nothing of b went");
        assert_eq!(said(&w), ["раз"]);
    }
    /// The client that asks for the drain, with its connection: the drain lasts while it is there.
    fn installer() -> (crate::server::Client, std::sync::mpsc::Receiver<String>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(64);
        (crate::server::Client::new(70, tx, None), rx)
    }

    fn say_with(id: u64, text: &str, aside: &nova_agent::aside::Carried) -> Request {
        Request::Say { id, text: text.into(), attachments: vec![], follow: Default::default(), aside: Some(aside.clone()), reaction: None, heard: false }
    }

    /// A side answer brought with a message that waits for the service's restart goes with it after the restart.
    #[test]
    fn a_held_messages_side_answer_waits_with_it_over_a_restart() {
        let mut w = World::new(scratch());
        let id = w.create();
        let (inst, _connection) = installer();
        assert_eq!(w.ask_as(&inst, Request::Drain { now: true }), Message::Ok);
        let a = nova_agent::aside::Carried::new("что такое PTY?", "Псевдотерминал.");
        assert_eq!(w.ask(say_with(id, "опиши это в README", &a)), Message::Ok);
        assert!(w.hub.held.has(id), "held by the drain");
        w.hub.shutdown();
        let mut w = w.restart();
        w.later(std::time::Duration::ZERO);
        assert_eq!(w.fakes.lock().unwrap().said, [nova_agent::aside::told("опиши это в README", &a)]);
    }

    /// Two held messages, each with a side answer of its own: neither takes the other's.
    #[test]
    fn two_held_messages_keep_their_own_side_answers() {
        let mut w = World::new(scratch());
        let id = w.create();
        let (inst, _connection) = installer();
        assert_eq!(w.ask_as(&inst, Request::Drain { now: true }), Message::Ok);
        let (a, b) = (nova_agent::aside::Carried::new("вопрос А", "ответ А"), nova_agent::aside::Carried::new("вопрос Б", "ответ Б"));
        assert_eq!(w.ask(say_with(id, "первое", &a)), Message::Ok);
        assert_eq!(w.ask(say_with(id, "второе", &b)), Message::Ok);
        w.hub.drain_gone(inst.id, w.now);
        w.later(std::time::Duration::ZERO);
        let said = w.fakes.lock().unwrap().said.clone();
        assert_eq!(said.first(), Some(&nova_agent::aside::told("первое", &a)), "{said:?}");
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.later(std::time::Duration::ZERO);
        let said = w.fakes.lock().unwrap().said.clone();
        assert_eq!(said.get(1), Some(&nova_agent::aside::told("второе", &b)), "{said:?}");
    }
}
