// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Words a voice talk's microphone heard ([`Request::Say`]'s `heard`) wait
//! here for one short question — whom were they said to
//! ([`nova_agent::whom`]) — before they go to the agent (#1771). Said to
//! someone else, the model sure of it: the journal keeps them as
//! [`Item::Aside`], the agent is never told them. Anything else — a
//! request, a request to stop listening, a doubt, a failure, no judge —
//! goes on as the person's message did before ([`Hub::say_following`]).
//!
//! The judge runs where «Роли» put the quick voice, with its own
//! instructions, on a thread of its own ([`Judge`]): started with the
//! talk's first phrase, asleep on its channel between phrases, gone when
//! the talk ends with nothing waiting (and the CLI it kept warm with it).
//! On a model server of the user's it does not run: a server takes one
//! request at a time, and the phrase would wait behind the agent's turn.
//!
//! Phrases go on in the order said. One that waits when the service stops
//! is queued for the agent and held ([`SessionInfo::queue_held`]), as
//! a message said while the agent worked: the person's last word is kept.
//!
//! [`Request::Say`]: nova_agent::wire::Request::Say
//! [`SessionInfo::queue_held`]: nova_agent::wire::SessionInfo::queue_held
//! [`SessionInfo::judging`]: nova_agent::wire::SessionInfo::judging

use super::{brought::Brought, quick::Place, quick::Voices, Hub};
use crate::actor::Msg;
use nova_agent::{follow::{Delivery, Follow}, quick::QuickVoice, whom, wire::Item, wire::Role};
use std::{
    collections::VecDeque,
    sync::{mpsc, Arc},
    time::Instant,
};

/// A session's phrases waiting for their verdict, and the judge's thread.
#[derive(Default)]
pub(super) struct Whom {
    judge: Option<Judge>,
    waiting: VecDeque<Waiting>,
    /// The number the last phrase was given.
    last: u64,
}

struct Waiting {
    n: u64,
    text: String,
    follow: Follow,
    /// The phone's identity of the phrase ([`nova_agent::follow::Delivery`]): it goes with the words, said or aside.
    delivery: Option<Delivery>,
    /// Said by the person themself ([`Brought::person`]).
    person: bool,
}

/// A phrase to judge, with what the person last heard before it.
struct Ask {
    n: u64,
    text: String,
    heard: Vec<String>,
    place: Option<Place>,
}

/// A talk's thread of its judge.
struct Judge {
    tx: mpsc::Sender<Ask>,
}

impl Judge {
    fn start(id: u64, voices: Arc<dyn Voices>, inbox: mpsc::Sender<Msg>) -> Option<Judge> {
        let (tx, rx) = mpsc::channel();
        match nova_panic::spawn("nova-whom", move || run(id, voices.as_ref(), &rx, &inbox)) {
            Ok(_) => Some(Judge { tx }),
            Err(err) => {
                tracing::warn!(id, %err, "whom: no thread for the judge");
                None
            }
        }
    }
}

impl Whom {
    /// Nothing waits for a verdict.
    pub(super) fn idle(&self) -> bool {
        self.waiting.is_empty()
    }
}

impl Hub {
    /// Words the talk's microphone heard, for session `id`: judged first
    /// when a window talks with it and a judge can run, else on at once.
    pub(super) fn say_heard(&mut self, id: u64, text: &str, follow: Follow, delivery: Option<Delivery>, person: bool, now: Instant) -> Result<(), String> {
        let waits = self.sessions.get(&id).is_some_and(|s| !s.whom.idle());
        let place = self.judge_place(id);
        // Unjudged words still wait behind a phrase already being judged.
        if place.is_none() && !waits {
            return self.heard_on(id, text, follow, delivery, person, now);
        }
        let (voices, inbox) = (self.quick_voices.clone(), self.inbox.clone());
        let Some(slot) = self.sessions.get_mut(&id) else { return self.heard_on(id, text, follow, delivery, person, now) };
        let heard = last_heard(&slot.journal.seen(), text);
        let w = &mut slot.whom;
        if w.judge.is_none() {
            w.judge = Judge::start(id, voices, inbox);
        }
        w.last += 1;
        let n = w.last;
        let asked = w.judge.as_ref().is_some_and(|j| j.tx.send(Ask { n, text: text.to_string(), heard, place }).is_ok());
        if !asked {
            w.judge = None;
            return self.heard_on(id, text, follow, delivery, person, now);
        }
        w.waiting.push_back(Waiting { n, text: text.to_string(), follow, delivery, person });
        slot.info.judging = slot.whom.waiting.len() as u32;
        Ok(())
    }

    /// Phrase `n` of session `id` was judged `verdict`: kept as said to
    /// someone else, or on to the agent; then the phrases behind it that
    /// are judged already.
    pub(crate) fn on_whom(&mut self, id: u64, n: u64, verdict: whom::Whom, now: Instant) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(at) = slot.whom.waiting.iter().position(|w| w.n == n) else { return };
        // Verdicts come in order; one before it that never came goes on unjudged.
        let mut gone: Vec<Waiting> = slot.whom.waiting.drain(..=at).collect();
        // The window keeps showing it as accepted until here ([`SessionInfo::judging`]).
        slot.info.judging = slot.whom.waiting.len() as u32;
        let this = gone.pop().expect("the phrase judged");
        for w in gone {
            self.heard_goes_on(id, &w.text, w.follow, w.delivery, w.person, now);
        }
        match verdict {
            whom::Whom::Someone => {
                tracing::info!(id, n, "whom: said to someone else, kept from the agent");
                if let Some(slot) = self.sessions.get_mut(&id) {
                    slot.record(Item::Aside { text: this.text, delivery: this.delivery.map(Box::new) });
                    self.store.save(&slot.info, false);
                }
            }
            whom::Whom::Agent => self.heard_goes_on(id, &this.text, this.follow, this.delivery, this.person, now),
        }
        self.judge_rests(id);
    }

    fn heard_goes_on(&mut self, id: u64, text: &str, follow: Follow, delivery: Option<Delivery>, person: bool, now: Instant) {
        if let Err(err) = self.heard_on(id, text, follow, delivery.clone(), person, now) {
            tracing::warn!(id, %err, "whom: a phrase heard did not reach the agent");
            self.not_said(id, delivery);
        }
    }

    /// Heard words on to the agent, with the phone's identity of them when they came from a phone's talk.
    fn heard_on(&mut self, id: u64, text: &str, follow: Follow, delivery: Option<Delivery>, person: bool, now: Instant) -> Result<(), String> {
        let mut brought = Brought::new(None, None);
        brought.delivery = delivery;
        brought.person = person;
        // Said aloud, its answer is listened to ([`Brought::spoken`]).
        brought.heard = true;
        self.carry(id, brought);
        self.say_following(id, text, Vec::new(), follow, now)
    }

    /// [`Hub::talk`], and the judge goes when the talk ended with nothing waiting.
    pub(super) fn talk_judged(&mut self, client: &crate::server::Client, id: u64, on: bool, paused: bool, now: Instant) -> Result<(), String> {
        let talked = self.talk(client, id, on, paused, now);
        self.judge_rests(id);
        talked
    }

    /// Session `id`'s talk changed or a verdict came: with no talk and
    /// nothing waiting, the judge's thread and its CLI go.
    pub(super) fn judge_rests(&mut self, id: u64) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if !slot.talk.live() && !slot.talk.paused() && slot.whom.idle() && slot.whom.judge.take().is_some() {
            tracing::info!(id, "whom: the talk ended, its judge goes");
        }
    }

    /// Every session's judge whose talk ended ([`Hub::drop_client`]).
    pub(super) fn judges_rest(&mut self) {
        let ids: Vec<u64> = self.sessions.iter().filter(|(_, s)| s.whom.judge.is_some()).map(|(id, _)| *id).collect();
        for id in ids {
            self.judge_rests(id);
        }
    }

    /// The service stops: phrases still judged are queued for the agent and
    /// held, as one said while it worked, so none is lost.
    pub(super) fn keep_heard(&mut self) {
        for slot in self.sessions.values_mut() {
            let waiting: Vec<Waiting> = slot.whom.waiting.drain(..).collect();
            if waiting.is_empty() {
                continue;
            }
            for w in waiting {
                if let Err(err) = slot.queue(&w.text, Vec::new(), Brought::default()) {
                    tracing::warn!(%err, "whom: a phrase heard is not kept");
                }
            }
            slot.info.queue_held = true;
            slot.info.judging = 0;
            self.store.save(&slot.info, false);
        }
    }

    /// Where session `id`'s phrases are judged: where its quick voice runs,
    /// while a window talks with it unpaused; `None`: they go on unjudged.
    fn judge_place(&self, id: u64) -> Option<Place> {
        let slot = self.sessions.get(&id)?;
        if !slot.talk.live() || !matches!(slot.info.role, Role::Dispatcher | Role::Companion) {
            return None;
        }
        let place = self.quick_place(id, &(self.models)(), "recipient judge")?;
        // A model server of the user's takes one request at a time: the phrase would wait behind the agent's turn.
        (place.agent.profile.is_none()).then_some(place)
    }
}

/// What the person last heard from NovaOS before `phrase`, as the quick
/// voice is told it ([`nova_agent::quick::Context::lines`]).
fn last_heard(seen: &[nova_agent::wire::Entry], phrase: &str) -> Vec<String> {
    let mut entries = seen.to_vec();
    let seq = entries.last().map_or(0, |e| e.seq) + 1;
    entries.push(nova_agent::wire::Entry { seq, at: 0, item: Item::user(phrase) });
    nova_agent::quick::context(&entries, &[]).map(|c| c.lines).unwrap_or_default()
}

/// The judge at `place`, else at the place [`Place::instead`].
fn open(voices: &dyn Voices, place: &Place) -> Result<Box<dyn QuickVoice>, String> {
    voices.open_judge(place).or_else(|err| match &place.instead {
        Some(instead) => open(voices, instead),
        None => Err(err),
    })
}

/// Judges a phrase at a time, in order, until the talk drops its end of the
/// channel; the CLI it kept goes with it.
fn run(id: u64, voices: &dyn Voices, rx: &mpsc::Receiver<Ask>, inbox: &mpsc::Sender<Msg>) {
    let mut judge: Option<Box<dyn QuickVoice>> = None;
    let mut previous = None;
    while let Ok(ask) = rx.recv() {
        if ask.place != previous {
            previous = ask.place;
            judge = None;
        }
        let Some(place) = &previous else {
            if inbox.send(Msg::Whom(id, ask.n, whom::Whom::Agent)).is_err() {
                break;
            }
            continue;
        };
        let started = Instant::now();
        let asked = whom::ask(&ask.text, &ask.heard);
        // A judge that panics fails this phrase, not the talk: its verdict must still come, or the phrase and every
        // one behind it would wait for it for good.
        let answer = nova_panic::catch(|| match &mut judge {
            Some(j) => j.phrase(&asked),
            None => open(voices, place).and_then(|j| judge.insert(j).phrase(&asked)),
        })
        .unwrap_or_else(|| Err("the judge failed (panicked)".into()));
        let ms = started.elapsed().as_millis() as u64;
        let verdict = match &answer {
            Ok(a) => whom::verdict(a),
            Err(_) => whom::Whom::Agent,
        };
        match &answer {
            Ok(a) => tracing::info!(id, n = ask.n, ms, answer = %a.trim(), ?verdict, "whom: a phrase judged"),
            Err(err) => {
                tracing::info!(id, n = ask.n, ms, %err, "whom: no verdict, the phrase goes on");
                judge = None;
            }
        }
        if inbox.send(Msg::Whom(id, ask.n, verdict)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::{
        wire::{Message, Request},
        Autonomy,
    };
    use std::sync::Mutex;

    /// A judge that answers what the test gives, in order, and keeps what
    /// it was asked; `none`: no judge can open.
    #[derive(Default)]
    struct Scripted {
        answers: Mutex<VecDeque<Result<String, String>>>,
        asked: Mutex<Vec<String>>,
        none: bool,
    }

    /// A scripted answer that is not one: the judge panics instead.
    const PANICS: &str = "panics";

    struct Judged(Arc<Scripted>);

    impl QuickVoice for Judged {
        fn phrase(&mut self, prompt: &str) -> Result<String, String> {
            self.0.asked.lock().unwrap().push(prompt.into());
            match self.0.answers.lock().unwrap().pop_front() {
                Some(Err(e)) if e == PANICS => panic!("the judge's adapter panics"),
                answer => answer.unwrap_or_else(|| Err("no answer scripted".into())),
            }
        }
    }

    struct Opens(Arc<Scripted>);

    impl Voices for Opens {
        fn open(&self, _: &Place) -> Result<Box<dyn QuickVoice>, String> {
            Err("no quick voice in this test".into())
        }
        fn open_judge(&self, _: &Place) -> Result<Box<dyn QuickVoice>, String> {
            match self.0.none {
                true => Err("no judge".into()),
                false => Ok(Box::new(Judged(self.0.clone()))),
            }
        }
    }

    fn world(answers: &[&str]) -> (World, Arc<Scripted>, u64) {
        let mut w = World::new(scratch());
        let script = Arc::new(Scripted { answers: Mutex::new(answers.iter().map(|a| Ok(a.to_string())).collect()), ..Scripted::default() });
        w.hub.set_quick_voices(Arc::new(Opens(script.clone())));
        let d = match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        };
        (w, script, d)
    }

    fn heard(id: u64, text: &str) -> Request {
        Request::Say { id, text: text.into(), attachments: Vec::new(), follow: Follow::Direct, aside: None, reaction: None, heard: true }
    }

    fn talk(w: &mut World, id: u64, on: bool, paused: bool) {
        assert_eq!(w.ask(Request::Talk { id, on, paused }), Message::Ok);
    }

    fn said(w: &World) -> Vec<String> {
        w.fakes.lock().unwrap().said.clone()
    }

    fn asides(w: &World, id: u64) -> Vec<String> {
        w.hub.sessions[&id].journal.entries().iter().filter_map(|e| match &e.item {
            Item::Aside { text, .. } => Some(text.clone()),
            _ => None,
        }).collect()
    }

    #[test]
    fn words_to_someone_else_are_kept_from_the_agent_and_in_the_journal() {
        let (mut w, script, d) = world(&["aside"]);
        talk(&mut w, d, true, false);
        assert_eq!(w.ask(heard(d, "Саш, я сейчас занят, давай вечером обсудим.")), Message::Ok);
        assert!(said(&w).is_empty(), "nothing goes before the verdict");
        assert_eq!(w.hub.sessions[&d].info.judging, 1, "windows see it waits");
        w.next();
        assert_eq!(w.hub.sessions[&d].info.judging, 0);
        assert!(said(&w).is_empty(), "the agent never hears it");
        assert_eq!(asides(&w, d), ["Саш, я сейчас занят, давай вечером обсудим."]);
        let asked = script.asked.lock().unwrap().clone();
        assert!(asked[0].ends_with("The phrase the microphone heard now: «Саш, я сейчас занят, давай вечером обсудим.»"), "{asked:?}");
    }

    #[test]
    fn a_phones_identity_of_its_phrase_goes_with_it_judged_aside_or_to_the_agent_and_unjudged() {
        let (mut w, _script, d) = world(&["aside", "assistant"]);
        talk(&mut w, d, true, false);
        let base = w.client.clone();
        let phone = |n: &str| {
            let mut c = base.clone();
            c.delivery = Some(Delivery { device_id: "phone:1".into(), client_msg_id: format!("voice:{n}") });
            c
        };
        let (a, b) = (phone("a"), phone("b"));
        assert_eq!(w.ask_as(&a, heard(d, "Саш, подожди минутку.")), Message::Ok);
        assert_eq!(w.ask_as(&b, heard(d, "Что с задачей?")), Message::Ok);
        while w.hub.sessions[&d].info.judging > 0 {
            w.next();
        }
        let ids = |w: &World| w.hub.sessions[&d].journal.entries().iter().filter_map(|e| match &e.item {
            Item::Aside { delivery: Some(x), .. } => Some(format!("aside {}", x.client_msg_id)),
            Item::User { delivery: Some(x), .. } => Some(format!("user {}", x.client_msg_id)),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(ids(&w), ["aside voice:a", "user voice:b"], "each verdict keeps the phrase's own identity");
        // No judge (the talk ended): the identity still goes with the words, and only with them.
        talk(&mut w, d, false, false);
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        let c = phone("c");
        assert_eq!(w.ask_as(&c, heard(d, "А дальше?")), Message::Ok);
        assert_eq!(w.ask(Request::say(d, "набрано руками")), Message::Ok);
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        assert_eq!(ids(&w), ["aside voice:a", "user voice:b", "user voice:c"]);
    }

    /// A phone that holds the talk of `d`: its client (with the phrase's identity) and what is pushed to it.
    fn phone_talk(w: &mut World, d: u64) -> (crate::server::Client, std::sync::mpsc::Receiver<String>) {
        let (tx, rx) = std::sync::mpsc::sync_channel(256);
        let mut p = crate::server::Client::new(77, tx, None);
        p.delivery = Some(Delivery { device_id: "phone:1".into(), client_msg_id: "voice:a".into() });
        p.not_said = true;
        assert_eq!(w.ask_as(&p, Request::Talk { id: d, on: true, paused: false }), Message::Ok);
        (p, rx)
    }

    fn not_said(rx: &std::sync::mpsc::Receiver<String>) -> Vec<String> {
        rx.try_iter().flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>()).filter_map(|l| match serde_json::from_str(&l) {
            Ok(Message::NotSaid { delivery, .. }) => Some(delivery.client_msg_id),
            _ => None,
        }).collect()
    }

    fn typed_queued(d: u64, text: &str) -> Request {
        Request::Say { id: d, text: text.into(), attachments: Vec::new(), follow: Follow::Queue, aside: None, reaction: None, heard: false }
    }

    fn queued_heard(d: u64, text: &str) -> Request {
        Request::Say { id: d, text: text.into(), attachments: Vec::new(), follow: Follow::Queue, aside: None, reaction: None, heard: true }
    }

    #[test]
    fn a_phones_phrase_removed_from_the_queue_by_hand_is_told_to_its_talk() {
        let (mut w, _script, d) = world(&["assistant"]);
        let (p, rx) = phone_talk(&mut w, d);
        assert_eq!(w.ask(Request::say(d, "набрано")), Message::Ok);
        assert_eq!(w.ask_as(&p, queued_heard(d, "Что с задачей?")), Message::Ok);
        while w.hub.sessions[&d].info.judging > 0 {
            w.next();
        }
        let queued = &w.hub.sessions[&d].info.queued;
        assert_eq!(queued.len(), 1, "it waits for the turn's end");
        let n = queued[0].n;
        assert!(not_said(&rx).is_empty(), "nothing before it is removed");
        assert_eq!(w.ask(Request::Queued { id: d, n, action: nova_agent::follow::QueueAction::Remove }), Message::Ok);
        assert_eq!(not_said(&rx), ["voice:a"]);
        // A typed message removed tells nothing.
        assert_eq!(w.ask(typed_queued(d, "ещё набрано")), Message::Ok);
        let n = w.hub.sessions[&d].info.queued[0].n;
        assert_eq!(w.ask(Request::Queued { id: d, n, action: nova_agent::follow::QueueAction::Remove }), Message::Ok);
        assert!(not_said(&rx).is_empty());
    }

    #[test]
    fn a_window_that_holds_the_talk_is_never_sent_what_an_older_one_cannot_read() {
        let (mut w, _script, d) = world(&["assistant"]);
        // The window of an older build talks: a line it cannot read would answer its next request.
        let (tx, window_rx) = std::sync::mpsc::sync_channel(256);
        let window = crate::server::Client::new(78, tx, None);
        assert_eq!(w.ask_as(&window, Request::Talk { id: d, on: true, paused: false }), Message::Ok);
        assert_eq!(w.ask(Request::say(d, "набрано")), Message::Ok);
        // A phone's typed message waits in the queue and is removed by hand.
        let (ptx, _prx) = std::sync::mpsc::sync_channel(256);
        let mut p = crate::server::Client::new(79, ptx, None);
        p.delivery = Some(Delivery { device_id: "phone:1".into(), client_msg_id: "text:a".into() });
        assert_eq!(w.ask_as(&p, typed_queued(d, "С телефона")), Message::Ok);
        let queued = &w.hub.sessions[&d].info.queued;
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].delivery.as_ref().map(|x| x.client_msg_id.as_str()), Some("text:a"));
        let n = queued[0].n;
        assert_eq!(w.ask(Request::Queued { id: d, n, action: nova_agent::follow::QueueAction::Remove }), Message::Ok);
        let lines: Vec<String> = window_rx.try_iter().flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>()).collect();
        assert!(lines.iter().all(|l| !l.contains("\"not_said\"")), "{lines:?}");
    }

    #[test]
    fn a_phones_phrase_the_hub_cannot_give_after_the_judge_is_told_to_its_talk() {
        let (mut w, _script, d) = world(&["assistant"]);
        let (p, rx) = phone_talk(&mut w, d);
        assert_eq!(w.ask(Request::say(d, "набрано")), Message::Ok);
        // The queue is full: the judged phrase cannot wait in it.
        while w.hub.sessions[&d].info.queued.len() < 50 {
            assert_eq!(w.ask(typed_queued(d, "в очередь")), Message::Ok);
        }
        assert_eq!(w.ask_as(&p, queued_heard(d, "Что с задачей?")), Message::Ok, "taken: the judge decides later");
        while w.hub.sessions[&d].info.judging > 0 {
            w.next();
        }
        assert_eq!(not_said(&rx), ["voice:a"]);
    }

    #[test]
    fn a_request_to_stop_listening_a_doubt_and_a_failure_go_to_the_agent_in_order() {
        let (mut w, script, d) = world(&["pause", "assistant"]);
        script.answers.lock().unwrap().push_back(Err("late".into()));
        talk(&mut w, d, true, false);
        for text in ["Дай мне поговорить по телефону, не слушай пока.", "Что с задачей?", "А с той?"] {
            assert_eq!(w.ask(heard(d, text)), Message::Ok);
        }
        // Until all three verdicts are in, not three messages: the phrase sent on starts
        // the talk's quick voice, whose answer (`Msg::Quick`) may come between them (#1832).
        while w.hub.sessions[&d].info.judging > 0 {
            w.next();
        }
        // Direct, as the test sends them: each at once, in the order said.
        let said = said(&w);
        assert_eq!(said.len(), 3, "{said:?}");
        for (s, want) in said.iter().zip(["Дай мне поговорить по телефону, не слушай пока.", "Что с задачей?", "А с той?"]) {
            assert!(s.ends_with(want), "{said:?}");
        }
        assert!(asides(&w, d).is_empty());
    }

    #[test]
    fn a_judge_that_panics_lets_its_phrase_and_the_next_through_in_order() {
        let (mut w, script, d) = world(&[]);
        script.answers.lock().unwrap().push_back(Err(PANICS.into()));
        talk(&mut w, d, true, false);
        for text in ["первая фраза", "вторая фраза"] {
            assert_eq!(w.ask(heard(d, text)), Message::Ok);
        }
        while w.hub.sessions[&d].info.judging > 0 {
            w.next();
        }
        let said = said(&w);
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].ends_with("первая фраза") && said[1].ends_with("вторая фраза"), "in the order said: {said:?}");
    }

    #[test]
    fn typed_words_files_and_a_talk_not_live_are_never_judged() {
        let (mut w, script, d) = world(&["aside", "aside", "aside"]);
        // Typed while the talk is on: no judge.
        talk(&mut w, d, true, false);
        assert_eq!(w.ask(Request::say(d, "Саш, привет")), Message::Ok);
        talk(&mut w, d, false, false);
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        // Heard, but the talk has ended: as before.
        assert_eq!(w.ask(heard(d, "Лен, принеси зарядку")), Message::Ok);
        assert!(script.asked.lock().unwrap().is_empty());
        assert_eq!(said(&w).len(), 2);
        assert!(w.hub.sessions[&d].whom.judge.is_none(), "no judge when nobody talks");
    }

    #[test]
    fn no_judge_lets_the_phrase_through_at_once() {
        let mut w = World::new(scratch());
        w.hub.set_quick_voices(Arc::new(Opens(Arc::new(Scripted { none: true, ..Scripted::default() }))));
        let d = match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
            Message::Created { id } => id,
            other => panic!("{other:?}"),
        };
        talk(&mut w, d, true, false);
        assert_eq!(w.ask(heard(d, "Мам, перезвоню")), Message::Ok);
        w.next();
        assert_eq!(said(&w).len(), 1, "no judge opened: the phrase goes on as before");
    }

    #[test]
    fn the_judge_goes_with_the_talk_and_a_phrase_waiting_at_a_stop_is_queued_held() {
        let (mut w, _, d) = world(&[]);
        talk(&mut w, d, true, false);
        assert_eq!(w.ask(heard(d, "Посмотри логи")), Message::Ok);
        assert!(w.hub.sessions[&d].whom.judge.is_some());
        w.hub.shutdown();
        let s = &w.hub.sessions[&d];
        assert_eq!(s.info.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["Посмотри логи"], "the last word is kept");
        assert!(s.info.queue_held && s.whom.idle() && s.info.judging == 0);
        talk(&mut w, d, false, false);
        assert!(w.hub.sessions[&d].whom.judge.is_none(), "the talk ended with nothing waiting: the judge and its CLI go");
    }

    #[test]
    fn the_judge_is_told_what_the_person_last_heard() {
        let entries = vec![
            nova_agent::wire::Entry { seq: 1, at: 0, item: Item::user("план релиза") },
            nova_agent::wire::Entry {
                seq: 2,
                at: 0,
                item: Item::Agent { event: nova_agent::Event::Text { id: "t".into(), delta: "Обсудим сейчас или вечером?".into() } },
            },
        ];
        let lines = last_heard(&entries, "давай вечером");
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("Обсудим сейчас или вечером?"), "{lines:?}");
    }
}
