// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the composer's talk line shows of the user's own words (#1699): the
//! phrase being heard now, and the phrases said that the chat does not show
//! yet. A phrase said while the agent writes waits in the service until its
//! words end, then lands in the journal after them (`Journal::push`, held):
//! the thread stays whole, and meanwhile this capsule is what tells the user
//! they were heard. A phrase leaves it when its entry comes — once, so it is
//! never in both places for long — when it did not reach the service, or
//! when its session rests with nothing queued (its entry went to a chat not
//! followed, or the service dropped it): nothing waits for it there.

use super::Heard;
use crate::{BrainApp, Entry, Item, SessionInfo, State};
use std::time::{Duration, Instant};

/// How long a phrase taken for the speakers' echo stays in the line (#1115).
/// - Why: long enough to read it at a glance after speaking, short enough not to stand over what comes next.
/// - What it cuts: only the capsule; the user's next words or phrase end it sooner.
/// - Who wakes for it: the window, once, at this deadline ([`Caption::due`]); nothing ticks meanwhile.
pub const ECHO_SHOWN: Duration = Duration::from_secs(6);

/// The capsule's words.
#[derive(Debug, Default)]
pub struct Caption {
    /// The phrase being heard: its settled words and the tail the engine
    /// may still change; `None` while no words of the user's are heard.
    hearing: Option<(String, String)>,
    /// Phrases sent, oldest first, that the chat does not show yet.
    sent: Vec<Sent>,
    /// A phrase taken for the speakers' echo, not sent, shown until then (#1115).
    echo: Option<(String, Instant)>,
}

#[derive(Debug, Clone, PartialEq)]
struct Sent {
    session: u64,
    text: String,
    /// The last seq of the session's journal when it was sent: only an
    /// entry after it is this phrase (a «да» said before is not).
    after: u64,
}

/// What the capsule says now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shown<'a> {
    /// Words being heard: settled, and the tail still changing; `waiting`:
    /// phrases said before them that the chat does not show yet.
    Hearing { settled: &'a str, tail: &'a str, waiting: usize },
    /// The latest phrase said, not in the chat yet, and how many more are.
    Accepted { text: &'a str, more: usize },
    /// The phrase just heard was taken for the speakers' echo: not sent (#1115).
    Echo { text: &'a str },
}

impl Caption {
    /// The engine's interim: `text` whole, `tail` its end that may change.
    pub fn hear(&mut self, text: &str, tail: &str) {
        // The tail is the end of the text; if not, all of it may still change.
        let at = text.len().saturating_sub(tail.len());
        let (settled, tail) = match text.get(at..) {
            Some(end) if end == tail => (&text[..at], tail),
            _ => ("", text),
        };
        let settled = settled.trim_start();
        let tail = if settled.is_empty() { tail.trim_start() } else { tail };
        let hearing = (!settled.trim().is_empty() || !tail.trim().is_empty()).then(|| (settled.to_string(), tail.to_string()));
        if self.hearing.is_none() && hearing.is_some() {
            tracing::info!(waiting = self.sent.len(), "talk: the line shows words heard");
        }
        if hearing.is_some() {
            // New words: what was taken for echo is old news.
            self.echo = None;
        }
        self.hearing = hearing;
    }

    /// No words of the user's are heard now: the phrase ended, was echo or
    /// a cough, or the microphone went.
    pub fn quiet(&mut self) {
        self.hearing = None;
    }

    /// Phrase `text` went to session `session`, whose journal so far ends at `after`.
    pub fn sent(&mut self, session: u64, text: &str, after: u64) {
        self.echo = None;
        self.sent.push(Sent { session, text: text.trim().to_string(), after });
        tracing::info!(session, after, waiting = self.sent.len(), "talk: the line shows a phrase said until the chat has it");
    }

    /// Phrase `text` was taken for the speakers' echo at `now`: shown, not sent, for [`ECHO_SHOWN`].
    pub fn echo(&mut self, text: &str, now: Instant) {
        let text = text.trim();
        if !text.is_empty() {
            tracing::info!(chars = text.chars().count(), "talk: the line shows a phrase taken for echo");
            self.echo = Some((text.to_string(), now + ECHO_SHOWN));
        }
    }

    /// When the phrase taken for echo leaves the line.
    pub fn due(&self) -> Option<Instant> {
        self.echo.as_ref().map(|e| e.1)
    }

    /// Its time is over by `now`: it leaves.
    pub fn expire(&mut self, now: Instant) {
        if self.echo.as_ref().is_some_and(|e| e.1 <= now) {
            self.echo = None;
        }
    }

    /// Phrase `text` did not reach the service: the status line says so.
    pub fn unsent(&mut self, text: &str) {
        let text = text.trim();
        if let Some(at) = self.sent.iter().position(|s| s.text == text) {
            self.sent.remove(at);
        }
    }

    /// Session `session`'s journal: each phrase whose entry is in it leaves
    /// the capsule, one entry for one phrase, in order.
    pub fn landed(&mut self, session: Option<u64>, journal: &[Entry]) {
        let Some(session) = session else { return };
        let mut taken = 0;
        self.sent.retain(|s| {
            if s.session != session {
                return true;
            }
            let from = journal.partition_point(|e| e.seq <= s.after.max(taken));
            // Its entry: the person's words to the agent, or kept as said to someone else (#1771).
            let found = journal[from..].iter().find(|e| match &e.item {
                Item::User { text, source: None, .. } | Item::Aside { text, .. } => text.trim() == s.text,
                _ => false,
            });
            match found {
                Some(e) => {
                    taken = e.seq;
                    tracing::info!(session, seq = e.seq, after = s.after, "talk: a phrase said is in the chat now");
                    false
                }
                None => true,
            }
        });
    }

    /// Session `session`'s queue holds `queued` (the chat shows it as its queue's cards): a phrase there is shown by
    /// the chat, and leaves the capsule — one card for one phrase (#1721: it hung while the queue was held).
    pub fn queued<'a>(&mut self, session: u64, queued: impl IntoIterator<Item = &'a str>) {
        let mut queued: Vec<&str> = queued.into_iter().map(str::trim).collect();
        let before = self.sent.len();
        self.sent.retain(|s| {
            let at = (s.session == session).then(|| queued.iter().position(|q| *q == s.text || q.ends_with(&format!("\n{}", s.text))));
            match at.flatten() {
                Some(at) => {
                    queued.remove(at);
                    false
                }
                None => true,
            }
        });
        if self.sent.len() < before {
            tracing::info!(session, gone = before - self.sent.len(), "talk: a phrase said is in the chat's queue now");
        }
    }

    /// Session `session` rests with nothing queued: no phrase of it waits.
    pub fn rested(&mut self, session: u64) {
        let before = self.sent.len();
        self.sent.retain(|s| s.session != session);
        if self.sent.len() < before {
            tracing::info!(session, gone = before - self.sent.len(), "talk: its session rests: no phrase said waits there");
        }
    }

    /// The sessions phrases wait in.
    pub fn waiting_in(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.sent.iter().map(|s| s.session).collect();
        ids.dedup();
        ids
    }

    /// Talk went off: nothing is shown.
    pub fn clear(&mut self) {
        *self = Caption::default();
    }

    /// What the capsule says; `None`: nothing (the line says where talk is).
    pub fn shown(&self) -> Option<Shown<'_>> {
        if let Some((settled, tail)) = &self.hearing {
            return Some(Shown::Hearing { settled, tail, waiting: self.sent.len() });
        }
        if let Some((text, _)) = &self.echo {
            return Some(Shown::Echo { text });
        }
        self.sent.last().map(|s| Shown::Accepted { text: &s.text, more: self.sent.len() - 1 })
    }
}

impl BrainApp {
    /// What the voice heard, after talk judged it: the user's own words show,
    /// anything else (echo, a cough, the phrase's end) leaves the capsule.
    pub(super) fn caption_heard(&mut self, heard: &Heard) {
        let own = self.talk.state.hears_user();
        match heard {
            Heard::Level(_) => {}
            Heard::Hearing { text, tail } if own => self.talk.caption.hear(text, tail),
            _ if !own => self.talk.caption.quiet(),
            _ => {}
        }
    }

    /// Phrase `text` goes to session `id` now.
    pub(super) fn caption_sent(&mut self, id: u64, text: &str) {
        let follow = &self.talk.follow;
        let after = if follow.id == Some(id) { follow.transcript.last().map_or(0, |e| e.seq) } else { 0 };
        self.talk.caption.sent(id, text, after);
    }

    /// The journal talked to and the sessions as listed: phrases that landed
    /// or have nothing to wait for leave the capsule.
    pub(super) fn caption_journal(&mut self) {
        let talk = &mut self.talk;
        talk.caption.landed(talk.follow.id, &talk.follow.transcript);
        for id in talk.caption.waiting_in() {
            let info = self.sessions.iter().chain(&talk.companions).find(|s| s.id == id);
            if let Some(info) = info {
                talk.caption.queued(id, info.queued.iter().map(|q| q.text.as_str()));
            }
            // The listing and the journal come by two connections: the session followed rests
            // only once its journal here is as new as the listing ([`caught_up`]).
            let journal = (talk.follow.id == Some(id)).then_some(talk.follow.transcript.as_slice());
            // A phrase the service still judges (whom was it said to, #1771) has somewhere to land.
            if info.is_some_and(|s| matches!(s.state, State::Idle | State::Asleep) && s.queued.is_empty() && s.judging == 0 && caught_up(s, journal)) {
                talk.caption.rested(id);
            }
        }
    }
}

/// Whether `journal` (the session's as followed here; `None`: not followed)
/// has the entry the listing of `s` was told after: the service stamps
/// `updated` with the time of the last entry it journals, so a listing that
/// came first — an aside judged, kept and the judging over (#1771) — waits
/// for its entry instead of taking the phrase for one that never lands.
fn caught_up(s: &SessionInfo, journal: Option<&[Entry]>) -> bool {
    match journal {
        None => true,
        // Any entry, not the last: the past read in comes after with its own older times.
        Some([]) => s.updated <= s.created,
        Some(journal) => journal.iter().rev().any(|e| e.at >= s.updated),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(seq: u64, text: &str) -> Entry {
        Entry { seq, at: 0, item: Item::User { relayed: false, aloud: None, delivery: None,
            text: text.into(), attachments: vec![], source: None, aside: None, reaction: None } }
    }

    fn agent(seq: u64) -> Entry {
        Entry { seq, at: 0, item: Item::Agent { event: crate::Event::Text { id: "m".into(), delta: "Сборка падает".into() } } }
    }

    #[test]
    fn words_heard_show_settled_and_changing_apart_and_go_with_the_phrase() {
        let mut c = Caption::default();
        assert_eq!(c.shown(), None, "nothing heard, nothing said: the line is as before");
        c.hear("а если там тот же тест что вчера", " что вчера");
        assert_eq!(c.shown(), Some(Shown::Hearing { settled: "а если там тот же тест", tail: " что вчера", waiting: 0 }));
        c.hear("Который", "Который");
        assert_eq!(c.shown(), Some(Shown::Hearing { settled: "", tail: "Который", waiting: 0 }), "all of it may still change");
        c.hear("", "");
        assert_eq!(c.shown(), None, "the engine took its words back");
        c.hear("кашель", "");
        c.quiet();
        assert_eq!(c.shown(), None);
    }

    /// #1699: said while the agent writes, the phrase is in the service but
    /// not in the chat until the agent's words end; the capsule holds it
    /// until its entry comes, then lets go — never shown twice.
    #[test]
    fn a_phrase_said_into_the_turn_shows_until_its_entry_comes_once() {
        let mut c = Caption::default();
        let mut journal = vec![user(1, "Проверь сборку"), agent(2)];
        c.sent(7, "А если там тот же тест?", 2);
        c.hear("и посмотри заодно", " заодно");
        assert_eq!(c.shown(), Some(Shown::Hearing { settled: "и посмотри", tail: " заодно", waiting: 1 }));
        c.quiet();
        c.sent(7, "И посмотри заодно поезд.", 2);
        assert_eq!(c.shown(), Some(Shown::Accepted { text: "И посмотри заодно поезд.", more: 1 }));
        // The agent writes on: held, nothing lands.
        c.landed(Some(7), &journal);
        assert_eq!(c.waiting_in(), [7]);
        // Its words end: both come after them, in order.
        journal.push(user(3, "А если там тот же тест?"));
        c.landed(Some(7), &journal);
        assert_eq!(c.shown(), Some(Shown::Accepted { text: "И посмотри заодно поезд.", more: 0 }));
        journal.push(user(4, "И посмотри заодно поезд."));
        c.landed(Some(7), &journal);
        assert_eq!(c.shown(), None, "in the chat now, gone from the line");
    }

    #[test]
    fn the_same_words_said_twice_wait_for_two_entries_after_they_were_said() {
        let mut c = Caption::default();
        let mut journal = vec![user(1, "Да."), agent(2)];
        c.sent(7, "Да.", 2);
        c.sent(7, "Да.", 2);
        c.landed(Some(7), &journal);
        assert_eq!(c.waiting_in(), [7], "the «Да.» before is not this one");
        journal.push(user(3, "Да."));
        c.landed(Some(7), &journal);
        assert_eq!(c.shown(), Some(Shown::Accepted { text: "Да.", more: 0 }), "one entry, one phrase");
        journal.push(user(4, "Да."));
        c.landed(Some(7), &journal);
        assert_eq!(c.shown(), None);
    }

    #[test]
    fn another_sessions_entry_unsent_or_a_rest_let_a_phrase_go() {
        let mut c = Caption::default();
        c.sent(7, "раз", 0);
        c.sent(9, "два", 0);
        c.landed(Some(9), &[user(1, "раз")]);
        assert_eq!(c.waiting_in(), [7, 9], "another session's words are not these");
        c.unsent("раз");
        assert_eq!(c.waiting_in(), [9]);
        c.rested(9);
        assert_eq!(c.shown(), None);
        c.sent(7, "три", 0);
        c.hear("четыре", "");
        c.clear();
        assert_eq!(c.shown(), None, "talk off: nothing");
    }

    /// #1115: a phrase taken for echo shows, not sent, until new words, a phrase sent or its time.
    #[test]
    fn a_phrase_taken_for_echo_shows_until_new_words_or_its_time() {
        let mut c = Caption::default();
        let now = Instant::now();
        c.echo("Сборка зелёная", now);
        assert_eq!(c.shown(), Some(Shown::Echo { text: "Сборка зелёная" }));
        assert_eq!(c.due(), Some(now + ECHO_SHOWN), "the window wakes once for it");
        c.expire(now + ECHO_SHOWN - Duration::from_millis(1));
        assert!(c.shown().is_some());
        c.expire(now + ECHO_SHOWN);
        assert_eq!((c.shown(), c.due()), (None, None), "gone at its time, nothing more to wake for");
        c.echo("Сборка зелёная", now);
        c.hear("а если", "");
        assert!(matches!(c.shown(), Some(Shown::Hearing { .. })));
        c.quiet();
        assert_eq!(c.shown(), None, "new words ended it");
        c.echo("Сборка зелёная", now);
        c.sent(7, "А если там тест?", 0);
        assert_eq!(c.shown(), Some(Shown::Accepted { text: "А если там тест?", more: 0 }));
    }

    /// #1721: said while the agent works, the phrase went to the session's queue (no steer, «Ставить в очередь»): the
    /// chat shows it as the queue's card, and the capsule lets it go — also when «Стоп» holds the queue at rest.
    #[test]
    fn a_phrase_in_the_sessions_queue_leaves_the_capsule() {
        let mut c = Caption::default();
        c.sent(7, "А если там тот же тест?", 2);
        c.sent(7, "Да.", 2);
        c.sent(9, "Да.", 0);
        c.queued(7, ["Проверь поезд", "Да."]);
        assert_eq!(c.shown(), Some(Shown::Accepted { text: "Да.", more: 1 }), "only what the queue holds, of that session");
        c.queued(7, ["Да.", "А если там тот же тест?"]);
        assert_eq!(c.waiting_in(), [9]);
        c.queued(9, ["[NovaOS: said aloud]\nДа."]);
        assert_eq!(c.shown(), None, "under a mark of its origin too");
    }

    /// #1771: the listing (judging over, the session idle) can come before the
    /// aside's entry by the other connection: the followed session rests only
    /// once an entry as new as the listing is here.
    #[test]
    fn a_listing_ahead_of_the_followed_journal_is_not_yet_a_rest() {
        use crate::{Autonomy, Provider, Role};
        let s = SessionInfo { goal: None, talk: false, remote: None, account: None, id: 7, provider: Provider::CLAUDE, cwd: "/".into(), model: None,
            autonomy: Autonomy::Ask, effort: None, profile: None, title: String::new(), state: State::Idle, agent_session: None, created: 10,
            updated: 500, plan: None, role: Role::Dispatcher, parent: None, voice_of: None, project: None, rest: false, repeat: None, queued: Vec::new(),
            queue_held: false, judging: 0, snoozed: None, person_at: None, resume_at: None, legs: Vec::new(), handing: None, compaction: None, past_only: false, user_desk: None,
            asks: None, autopilot: false };
        let at = |seq, at| Entry { at, ..user(seq, "раз") };
        assert!(caught_up(&s, None), "not followed: the listing is all there is");
        assert!(!caught_up(&s, Some(&[at(1, 400)])), "the entry of 500 is still on its way");
        assert!(caught_up(&s, Some(&[at(1, 400), at(2, 500)])));
        assert!(caught_up(&s, Some(&[at(2, 500), at(3, 90)])), "the past read in after it has older times");
        assert!(!caught_up(&s, Some(&[])));
        assert!(caught_up(&SessionInfo { updated: 10, ..s.clone() }, Some(&[])), "a new session with no entries yet");
    }
}
