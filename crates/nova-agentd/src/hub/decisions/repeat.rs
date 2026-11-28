// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How often a wait for the person is told again in a dispatcher's rounds
//! ([`super::super::rounds`]): a few times, further and further apart,
//! then no more. Told once and never again, a question in words waited a
//! day unseen (2026-11-14); told at every round for ever, a decision the
//! person knows of and leaves for later would wake the dispatcher and
//! them every few hours for days. After [`REPEATS`] rounds it wakes
//! nobody: it stays in the list of decisions, in the window's «Ждут вас»
//! and under its banner until answered.

use super::super::{rounds::Round, Hub, Slot};
use crate::words::decisions as say;
use serde::{Deserialize, Serialize};
use std::time::Instant;

/// How many rounds tell one wait: with the news of it, the person hears of
/// it up to four times over the first hours (rounds come 30 min, 1 h, 2 h
/// apart while nothing else happens), which tells an unheard word from a
/// decision left for later.
pub const REPEATS: u32 = 3;

/// A wait told in rounds: the session, what it waits with, and how many
/// rounds told it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Told {
    task: u64,
    /// The card's id, or the start of the question in words: the same wait
    /// keeps its count through whatever else the session journals (a turn
    /// of its own that says nothing, a restart), and a new question is new.
    what: String,
    times: u32,
    /// The latest round that told it is not known unheard yet: one round
    /// is given back once ([`Round::unheard`]).
    #[serde(default)]
    fresh: bool,
    /// How many rounds were given back so ([`GIVEN_BACK`]).
    #[serde(default)]
    given_back: u32,
}

/// How many rounds of one wait are given back because the person did not
/// hear them ([`Round::unheard`]).
///
/// - Why: a round nobody heard must not spend a repeat, but with no limit
///   a person who never hears (away from a talk left on, speakers off)
///   would have the dispatcher woken for that wait every few hours for
///   ever — what [`REPEATS`] exists to prevent. Three more rounds double
///   the chances and cover a day of them at the rounds' longest pace.
/// - What it cuts: the waking only. The wait stays in the list of
///   decisions, the window's «Ждут вас» and its banner, and what was not
///   heard stays owed until answered ([`super::super::owed`]).
/// - A microphone paused is not counted here at all: nothing is told
///   meanwhile ([`Hub::waits_to_repeat`]).
pub const GIVEN_BACK: u32 = 3;

/// The most of a question in words a wait is known by.
const WHAT_CHARS: usize = 80;

impl Slot {
    /// What it waits for the person with, as the rounds know that wait;
    /// `None`: it does not wait.
    pub(in super::super) fn wait_key(&self) -> Option<String> {
        self.info.waits_for_user().then(|| self.wait_held()).flatten()
    }

    /// What it holds for the person, whether or not it waits right now: a
    /// question in words kept through a turn of its agent's own is the
    /// same wait, and keeps its count ([`Hub::forget_ended_waits`]).
    fn wait_held(&self) -> Option<String> {
        let card = self.pending.iter().find(|a| !nova_agent::archive_ask::is(a));
        card.cloned().or_else(|| self.info.asks.as_deref().map(|q| q.chars().take(WHAT_CHARS).collect()))
    }
}

impl Round {
    /// How many rounds told task `task`'s wait `what`.
    pub fn told(&self, task: u64, what: &str) -> u32 {
        self.waits.iter().find(|w| w.task == task && w.what == what).map_or(0, |w| w.times)
    }

    /// Whether a round may still tell that wait.
    pub fn may_repeat(&self, task: u64, what: &str) -> bool {
        self.told(task, what) < REPEATS
    }

    /// A round tells the waits `now` (task, what): each is counted. How
    /// many rounds told each before.
    pub fn tell_waits(&mut self, now: &[(u64, String)]) -> Vec<(u64, u32)> {
        now.iter()
            .map(|(task, what)| match self.waits.iter_mut().find(|w| w.task == *task && w.what == *what) {
                Some(w) => {
                    (w.times, w.fresh) = (w.times + 1, true);
                    (*task, w.times - 1)
                }
                None => {
                    self.waits.push(Told { task: *task, what: what.clone(), times: 1, fresh: true, given_back: 0 });
                    (*task, 0)
                }
            })
            .collect()
    }

    /// The person did not hear the dispatcher put task `task`'s question to
    /// them in the turn its latest round started ([`super::super::owed`]):
    /// that round is not counted. A round told to the dispatcher is not yet
    /// a word the person heard — they spoke over it — and counted so, three
    /// such rounds ended the repeats of a wait nobody had heard of, each
    /// line saying «человеку об этом уже сказано». One round is given back
    /// once, and [`GIVEN_BACK`] rounds of a wait at most.
    pub fn unheard(&mut self, task: u64) {
        for w in self.waits.iter_mut().filter(|w| w.task == task && w.fresh) {
            w.fresh = false;
            if w.given_back < GIVEN_BACK {
                (w.times, w.given_back) = (w.times.saturating_sub(1), w.given_back + 1);
            }
        }
    }

    /// The turn the latest round started is over, or another began: what
    /// is unheard from now on is not that round's.
    pub fn settled(&mut self) {
        self.waits.iter_mut().for_each(|w| w.fresh = false);
    }

    /// Forget the counts of waits that are over: `waits` says whether the
    /// task still waits with that.
    pub fn keep_waits(&mut self, waits: impl Fn(u64, &str) -> bool) {
        self.waits.retain(|w| waits(w.task, &w.what));
    }

    /// A wait began that the dispatcher was not told of: a round comes for
    /// it after [`FALLBACK`] unless one is due sooner. Its pace over its
    /// other tasks stays as it is: no news of theirs, and what it declined
    /// for them stays declined.
    ///
    /// [`FALLBACK`]: super::super::rounds::FALLBACK
    pub fn for_wait(&mut self, now: Instant) {
        self.due_within(super::super::rounds::FALLBACK, now);
    }
}

impl Hub {
    /// Forget what the rounds counted of waits that are over: answered,
    /// allowed, withdrawn, gone with the session. Run at every step of the
    /// hub ([`Hub::tick`]), so the count of a wait ends with it: pruned only
    /// at a round, an answer and the same words asked again (the next pull
    /// request's «Влить его?») or a card's id used again by a new CLI
    /// (`codex-1`) took over the count of the wait before — told
    /// [`REPEATS`] times, it was never told in a round (#1591). Costs a look
    /// at the counted waits only, and nothing when no step comes.
    ///
    /// [`Hub::tick`]: super::super::Hub::tick
    pub(in super::super) fn forget_ended_waits(&mut self) {
        let counting: Vec<u64> = self.sessions.values().filter(|s| !s.round.waits.is_empty()).map(|s| s.info.id).collect();
        for d in counting {
            let held = |w: &Told| self.sessions.get(&w.task).and_then(|s| s.wait_held()).is_some_and(|what| what == w.what);
            let ended: Vec<(u64, String)> = self.sessions[&d].round.waits.iter().filter(|w| !held(w)).map(|w| (w.task, w.what.clone())).collect();
            if ended.is_empty() {
                continue;
            }
            if let Some(slot) = self.sessions.get_mut(&d) {
                slot.round.keep_waits(|task, what| !ended.iter().any(|(t, w)| *t == task && w == what));
            }
        }
    }

    /// The waits under dispatcher `d` a round may still tell, each with
    /// what it waits with. None while the person's microphone is paused in
    /// a talk with it: nothing it said would be heard, so no round is
    /// spent or set for a wait until they are back ([`Self::talk_back`]).
    pub(in super::super) fn waits_to_repeat(&self, d: u64) -> Vec<(u64, String)> {
        let Some(round) = self.sessions.get(&d).filter(|s| !s.talk.paused()).map(|s| &s.round) else { return Vec::new() };
        let key = |id: u64| self.sessions.get(&id).and_then(|s| s.wait_key()).map(|what| (id, what));
        self.waiting_under(d).into_iter().filter_map(key).filter(|(id, what)| round.may_repeat(*id, what)).collect()
    }

    /// A wait began under dispatcher `d` that it was not told of (a card,
    /// or the user has that chat open): a round comes for it.
    pub(in super::super) fn round_for_waits(&mut self, d: u64, now: Instant) {
        if let Some(slot) = self.sessions.get_mut(&d) {
            slot.round.for_wait(now);
        }
    }

    /// The person is back in the talk with dispatcher `d` (the microphone
    /// was paused): the waits held back meanwhile get their round, and what
    /// was not heard is told at the hub's next step ([`Hub::deliver`]).
    ///
    /// [`Hub::deliver`]: super::super::Hub
    pub(in super::super) fn talk_back(&mut self, d: u64, now: Instant) {
        if !self.waits_to_repeat(d).is_empty() {
            self.round_for_waits(d, now);
        }
    }

    /// Dispatcher `d`'s answer went unheard: unless the turn it was said in
    /// was started by a round's message, that is no round's to give back
    /// ([`Round::unheard`]) — a round the person did hear keeps its count
    /// when a later answer about the same task is lost.
    pub(in super::super) fn unheard_turn(&mut self, d: u64) {
        use nova_agent::wire::{Item, UPDATES};
        let Some(slot) = self.sessions.get_mut(&d) else { return };
        let start = slot.journal.entries().iter().rev().find_map(|e| match &e.item {
            Item::User { text, source, .. } => Some(source.as_deref() == Some(UPDATES) && text.contains(nova_agent::words::round())),
            _ => None,
        });
        if start != Some(true) {
            slot.round.settled();
        }
    }
}

/// A round's line of a wait told `before` times already.
pub(in super::super) fn again(line: String, before: u32) -> String {
    match before {
        0 => line,
        n => format!("{line} ({})", say::told_before(n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn waits(list: &[(u64, &str)]) -> Vec<(u64, String)> {
        list.iter().map(|(t, w)| (*t, w.to_string())).collect()
    }

    #[test]
    fn a_wait_is_told_a_few_rounds_and_then_no_more() {
        let mut r = Round::default();
        for before in 0..REPEATS {
            assert!(r.may_repeat(7, "Влить?"), "round {before}");
            assert_eq!(r.tell_waits(&waits(&[(7, "Влить?")])), [(7, before)]);
        }
        assert!(!r.may_repeat(7, "Влить?"), "told {REPEATS} rounds: it wakes nobody any more");
        // The rounds go on for other work: its count stays, so it is not told anew.
        r.tell_waits(&waits(&[(8, "a1")]));
        assert_eq!((r.told(7, "Влить?"), r.told(8, "a1")), (REPEATS, 1));
        assert!(r.may_repeat(7, "Открыть PR?"), "a new question of the same task is a new wait");
        r.keep_waits(|task, _| task == 8);
        assert_eq!(r.told(7, "Влить?"), 0, "answered: forgotten");
    }

    #[test]
    fn a_round_the_person_did_not_hear_is_not_counted() {
        let mut r = Round::default();
        let wait = waits(&[(7, "Влить?")]);
        // Rounds spoken over spend no repeat, and no line says the person was told…
        for _ in 0..GIVEN_BACK {
            assert_eq!(r.tell_waits(&wait), [(7, 0)], "nothing heard so far");
            r.unheard(7);
            r.unheard(7);
        }
        assert!(r.may_repeat(7, "Влить?"));
        // …but only so many: after that every round counts, heard or not, and the repeats end.
        for before in 0..REPEATS {
            assert!(r.may_repeat(7, "Влить?"));
            assert_eq!(r.tell_waits(&wait), [(7, before)]);
            r.unheard(7);
        }
        assert!(!r.may_repeat(7, "Влить?"), "{} rounds in all, never for ever", REPEATS + GIVEN_BACK);
        // A round whose turn is over is not given back for what is unheard later.
        let mut r = Round::default();
        r.tell_waits(&wait);
        r.settled();
        r.unheard(7);
        assert_eq!(r.told(7, "Влить?"), 1, "that round was heard");
        r.tell_waits(&wait);
        r.unheard(8);
        assert_eq!(r.told(7, "Влить?"), 2, "another task's question");
        // A file of an older service has no mark: nothing is given back for its rounds.
        let mut older: Round = serde_json::from_str(r#"{"waits":[{"task":7,"what":"Влить?","times":2}]}"#).unwrap();
        older.unheard(7);
        assert_eq!(older.told(7, "Влить?"), 2);
    }

    #[test]
    fn the_counts_outlive_a_restart_and_a_line_says_it_was_told() {
        let mut r = Round::default();
        r.tell_waits(&waits(&[(7, "Влить?")]));
        let back: Round = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back.told(7, "Влить?"), 1);
        let older: Round = serde_json::from_str("{}").unwrap();
        assert_eq!(older.told(7, "Влить?"), 0, "a file of an older service");
        assert_eq!(again("ждёт".into(), 0), "ждёт");
        assert!(again("ждёт".into(), 2).starts_with("ждёт (человеку об этом уже сказано в обходах: 2"));
    }

    #[test]
    fn a_round_for_a_wait_leaves_the_dispatchers_pace_alone() {
        let t0 = Instant::now();
        let mut r = Round::default();
        r.ask(0, String::new(), t0);
        r.for_wait(t0);
        assert_eq!(r.due(), Some(t0 + super::super::super::rounds::FALLBACK), "a wait is looked at though rounds were declined");
        r.ask(5, "сборка".into(), t0);
        r.for_wait(t0);
        assert_eq!(r.due(), Some(t0 + std::time::Duration::from_secs(300)), "a sooner round stays");
    }
}
