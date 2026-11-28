// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the speakers say, told to the conversation's recognizer as it is
//! heard: Soniox v6's agent text input. Knowing the assistant's words, the
//! engine leaves their echo out of what the user said (the canceller never
//! takes all of it, least at the start of a speech) and hears the user's
//! answer in its context.
//!
//! [`Said`] joins the two ends. The conversation's session listens
//! ([`Said::listen`]) while its stream takes agent text; each piece the
//! speech queue plays is followed ([`Said::follow`]): its text goes out in
//! step with its sound, a little ahead ([`pace`]), one segment a piece. A
//! piece heard to its end sends the rest; a hushed one sends what had
//! played and ends its segment there, as Soniox asks for an interruption.
//! While no session listens nothing is followed and no timer runs; while
//! one does, a piece's follower wakes every [`TICK`] only as it plays (not
//! while it is paused). A session that begins to listen while a piece
//! plays follows it from where its sound is ([`Said::listens`], [`Follow::joined`]).

pub mod pace;

use pace::Pace;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot, watch, Notify},
    time::Instant,
};

/// How often a playing piece's text is looked at: Soniox suggests ~50 ms.
const TICK: Duration = Duration::from_millis(50);

/// A piece of the agent's text for the recognizer; `end`: the piece's
/// segment is over (heard to its end, or cut off).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentText {
    pub text: String,
    pub end: bool,
}

/// The listening session's end, shared by the speech queue.
#[derive(Clone, Default)]
pub struct Said(Arc<Inner>);

#[derive(Default)]
struct Inner {
    ear: Mutex<Option<mpsc::UnboundedSender<AgentText>>>,
    pace: Mutex<Pace>,
    /// Counts the sessions that began to listen: a piece playing joins them.
    listens: watch::Sender<u64>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Said {
    /// Agent text comes to the receiver until the guard is dropped.
    pub fn listen(&self) -> (Listening, mpsc::UnboundedReceiver<AgentText>) {
        let (tx, rx) = mpsc::unbounded_channel();
        *lock(&self.0.ear) = Some(tx);
        self.0.listens.send_modify(|n| *n += 1);
        (Listening(self.clone()), rx)
    }

    /// Changes each time a session begins to listen.
    pub fn listens(&self) -> watch::Receiver<u64> {
        self.0.listens.subscribe()
    }

    /// The voice's pace, characters a second (learnt while a session listens).
    pub fn rate(&self) -> f32 {
        lock(&self.0.pace).rate
    }

    /// Follows a piece about to play, when a session listens.
    pub fn follow(&self, script: Script) -> Option<Follow> {
        let ear = lock(&self.0.ear).clone()?;
        Some(Follow { said: self.clone(), script, ear, clock: Arc::default(), resumed: Arc::default(), end: None })
    }
}

/// While it lives, a session hears the agent's text.
pub struct Listening(Said);

impl Drop for Listening {
    fn drop(&mut self) {
        *lock(&self.0 .0.ear) = None;
    }
}

/// A piece's text as it is given, shared by the queue and its follower.
#[derive(Clone, Default)]
pub struct Script(Arc<Mutex<String>>);

impl Script {
    pub fn new(text: &str) -> Self {
        Script(Arc::new(Mutex::new(text.to_string())))
    }

    pub fn push(&self, text: &str) {
        lock(&self.0).push_str(text);
    }

    pub fn text(&self) -> String {
        lock(&self.0).clone()
    }

    /// How much text was given so far, bytes: it only grows.
    pub fn written(&self) -> usize {
        lock(&self.0).len()
    }
}

/// Where a piece's sound is.
#[derive(Default)]
struct Clock {
    /// Since when it sounds, and from where in its sound; `None` before
    /// its first sound and while it is paused.
    since: Option<(Instant, Duration)>,
    /// Where it is while paused.
    at: Duration,
    /// How far into the piece the player was given its audio.
    audio: Duration,
    /// How many times the follower looked at it (tests: nothing ticks while paused).
    #[cfg(test)]
    looks: usize,
}

impl Clock {
    fn place(&self) -> Duration {
        match self.since {
            Some((when, from)) => pace::place(from + when.elapsed(), self.audio),
            None => self.at,
        }
    }
}

/// A piece being followed. Dropped before [`Follow::heard`], it was cut off.
pub struct Follow {
    said: Said,
    script: Script,
    ear: mpsc::UnboundedSender<AgentText>,
    clock: Arc<Mutex<Clock>>,
    /// Wakes the follower when the piece goes on after a pause.
    resumed: Arc<Notify>,
    /// Tells the follower the piece is over: heard to its end or not.
    end: Option<oneshot::Sender<bool>>,
}

impl Follow {
    /// The first sound: the follower starts (on the runtime it is called from).
    pub fn sounds(&mut self) {
        self.start(Duration::ZERO, true, 0);
    }

    /// A session began to listen when the piece's sound was `at` into it
    /// (`sounding`, or paused there): the follower starts from there — the
    /// text already heard is not the recognizer's to place.
    pub fn joined(&mut self, at: Duration, sounding: bool) {
        let heard = (at.as_secs_f32() * self.said.rate()) as usize;
        self.start(at, sounding, heard);
    }

    fn start(&mut self, at: Duration, sounding: bool, sent: usize) {
        {
            let mut c = lock(&self.clock);
            c.since = sounding.then(|| (Instant::now(), at));
            c.at = at;
        }
        let (end, ended) = oneshot::channel();
        self.end = Some(end);
        let task = follow(self.said.clone(), self.script.clone(), self.ear.clone(), (self.clock.clone(), self.resumed.clone()), ended, sent);
        tokio::spawn(task);
    }

    /// The player was given the piece's audio up to `audio` into it.
    pub fn given(&self, audio: Duration) {
        let mut c = lock(&self.clock);
        c.audio = c.audio.max(audio);
    }

    /// The piece paused; it goes on from `from` into its sound. Its text
    /// waits: what went to the recognizer stays, nothing goes twice.
    pub fn pause(&self, from: Duration) {
        let mut c = lock(&self.clock);
        c.since = None;
        c.at = from;
    }

    /// The piece goes on from where it paused.
    pub fn resume(&self) {
        {
            let mut c = lock(&self.clock);
            c.since = Some((Instant::now(), c.at));
        }
        self.resumed.notify_one();
    }

    /// The piece was heard to its end.
    pub fn heard(mut self) {
        if let Some(end) = self.end.take() {
            let _ = end.send(true);
        }
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        if let Some(end) = self.end.take() {
            let _ = end.send(false);
        }
    }
}

/// Sends a piece's text as its sound goes, then the rest of it (heard to
/// its end) or what had played (cut off), and ends its segment. While the
/// piece is paused it sleeps until it goes on.
async fn follow(
    said: Said,
    script: Script,
    ear: mpsc::UnboundedSender<AgentText>,
    (clock, resumed): (Arc<Mutex<Clock>>, Arc<Notify>),
    mut ended: oneshot::Receiver<bool>,
    mut sent: usize,
) {
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let place = || lock(&clock).place();
    let heard = loop {
        let sounding = lock(&clock).since.is_some();
        tokio::select! {
            end = &mut ended => break end.unwrap_or(false),
            // A permit left by a resume seen already wakes it once, harmlessly.
            () = resumed.notified(), if !sounding => tick.reset_immediately(),
            _ = tick.tick(), if sounding => {
                #[cfg(test)]
                {
                    lock(&clock).looks += 1;
                }
                let upto = lock(&said.0.pace).chars_by(place());
                for text in pace::take(&script.text(), &mut sent, upto) {
                    let _ = ear.send(AgentText { text, end: false });
                }
            }
        }
    };
    let text = script.text();
    let upto = if heard {
        let mut pace = lock(&said.0.pace);
        pace.learn(text.chars().count(), place());
        usize::MAX
    } else {
        // What had played: no lead.
        let rate = lock(&said.0.pace).rate;
        (place().as_secs_f32() * rate) as usize
    };
    let mut out: Vec<AgentText> = pace::take(&text, &mut sent, upto).into_iter().map(|text| AgentText { text, end: false }).collect();
    match out.last_mut() {
        Some(last) => last.end = true,
        None => out.push(AgentText { text: String::new(), end: true }),
    }
    for text in out {
        let _ = ear.send(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(rx: &mut mpsc::UnboundedReceiver<AgentText>) -> Vec<AgentText> {
        std::iter::from_fn(|| rx.try_recv().ok()).collect()
    }

    #[test]
    fn nothing_is_followed_while_no_session_listens() {
        let said = Said::default();
        assert!(said.follow(Script::new("Привет")).is_none());
        let (listening, _rx) = said.listen();
        assert!(said.follow(Script::new("Привет")).is_some());
        drop(listening);
        assert!(said.follow(Script::new("Привет")).is_none());
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_piece_heard_to_its_end_goes_in_step_and_then_whole() {
        let said = Said::default();
        let (_listening, mut rx) = said.listen();
        let script = Script::new("Сейчас проверю место на диске. ");
        let mut follow = said.follow(script.clone()).unwrap();
        follow.given(Duration::from_secs(5));
        follow.sounds();
        tokio::time::sleep(Duration::from_millis(60)).await;
        let first = drain(&mut rx);
        assert_eq!(first.iter().map(|t| t.text.as_str()).collect::<String>(), "Сейчас про", "0.7 s ahead of the first sound, then on");
        script.push("Свободно сорок гигабайт.");
        tokio::time::sleep(Duration::from_millis(1000)).await;
        let more: String = drain(&mut rx).iter().map(|t| t.text.clone()).collect();
        assert_eq!(more, "верю место на ");
        follow.heard();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let rest = drain(&mut rx);
        assert_eq!(rest.last().map(|t| t.end), Some(true));
        assert_eq!(rest.iter().map(|t| t.text.as_str()).collect::<String>(), "диске. Свободно сорок гигабайт.");
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_paused_piece_waits_and_goes_on_without_saying_anything_twice() {
        let said = Said::default();
        let (_listening, mut rx) = said.listen();
        let text = "Раз два три четыре пять шесть семь восемь девять десять. ".repeat(4);
        let mut follow = said.follow(Script::new(&text)).unwrap();
        follow.given(Duration::from_secs(30));
        follow.sounds();
        tokio::time::sleep(Duration::from_millis(2000)).await;
        let mut told: String = drain(&mut rx).iter().map(|t| t.text.clone()).collect();
        // Paused at 2 s, it goes on from 1.6 s (the pause before the word).
        follow.pause(Duration::from_millis(1600));
        tokio::time::sleep(Duration::from_millis(3000)).await;
        assert!(drain(&mut rx).is_empty(), "nothing while paused");
        follow.resume();
        tokio::time::sleep(Duration::from_millis(1000)).await;
        told.extend(drain(&mut rx).iter().map(|t| t.text.clone()));
        follow.heard();
        tokio::time::sleep(Duration::from_millis(10)).await;
        told.extend(drain(&mut rx).iter().map(|t| t.text.clone()));
        assert_eq!(told, text, "all of it once, in order");
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn nothing_ticks_while_a_piece_is_paused() {
        let said = Said::default();
        let (_listening, mut rx) = said.listen();
        let mut follow = said.follow(Script::new(&"Раз два три. ".repeat(20))).unwrap();
        follow.given(Duration::from_secs(30));
        follow.sounds();
        tokio::time::sleep(Duration::from_millis(500)).await;
        follow.pause(Duration::from_millis(400));
        // The tick after the pause sees it; then nothing until it goes on.
        tokio::time::sleep(Duration::from_millis(100)).await;
        let looks = lock(&follow.clock).looks;
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(lock(&follow.clock).looks, looks, "no tick while paused");
        drain(&mut rx);
        follow.resume();
        tokio::time::sleep(Duration::from_millis(1000)).await;
        assert!(lock(&follow.clock).looks >= looks + 15, "it ticks again once it goes on");
        assert!(!drain(&mut rx).is_empty(), "and its text goes on");
    }

    #[tokio::test(flavor = "current_thread", start_paused = true)]
    async fn a_hushed_piece_ends_its_segment_where_its_sound_was() {
        let said = Said::default();
        let (_listening, mut rx) = said.listen();
        let mut follow = said.follow(Script::new(&"Очень длинный ответ про файл. ".repeat(10))).unwrap();
        follow.given(Duration::from_secs(30));
        follow.sounds();
        tokio::time::sleep(Duration::from_millis(1000)).await;
        drain(&mut rx);
        drop(follow);
        tokio::time::sleep(Duration::from_millis(10)).await;
        let last = drain(&mut rx);
        assert_eq!(last, [AgentText { text: String::new(), end: true }], "what played had gone already: only the end");
    }
}
