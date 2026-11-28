// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which approval cards a voice talk announces: «Нужно ваше разрешение» once
//! for cards that come together, not once per card. One rule for both
//! talks: the window's «Разговор» (`nova-brain` `talk/asks.rs`) and the
//! phone's streamed talk (`nova-agentd` `phone/owner/run/talk/waiting.rs`).
//!
//! 2026-11-12: the user asked the dispatcher to archive five finished
//! tasks; it called `close_task` once per task, five cards came, and the
//! voice said the phrase five times. A card is announced only when no
//! other announced card still waits: the cards that come while one waits
//! are the same «look at the window». A dispatcher's ask to archive is not
//! announced at all: its tool tells the dispatcher to say in its own words
//! what it offers and that the card is in the chat
//! ([`crate::archive_ask`]), so the phrase would only say it again.
//!
//! Whether the phrase was heard is kept apart from whether a card came
//! (#1396): a card that comes while nothing can be said, or whose phrase
//! was cut off or dropped unsaid, is still owed it ([`Cards::owed`]) for as
//! long as it waits. Which cards wait is read from the journal, so a card
//! answered by the click or gone with its turn owes nothing, and one that
//! outlives its turn (a command out of the cage) is owed past it (the
//! window's `talk/asks.rs`).

use crate::{archive_ask, wire::{Entry, Item}, Event};
use std::collections::HashSet;

/// The cards seen in the talked-to session's transcript.
#[derive(Debug, Default)]
pub struct Cards {
    /// Every card seen, by its approval: each is weighed once, even when
    /// recorded again (an ask to archive that grew).
    seen: HashSet<String>,
    /// Announced cards not answered yet.
    waiting: HashSet<String>,
    /// The last entry weighed: the transcript is observed again and again.
    upto: Option<u64>,
    /// The waiting cards the user has heard of: the phrase said while they
    /// waited was heard to its end, or they came while every card that
    /// waited was told (the same «look at the window»), or their own
    /// question was read whole (the window's `talk/consent.rs`).
    told: HashSet<String>,
}

impl Cards {
    /// Entry `e` of the transcript: whether to say the phrase now.
    pub fn announce(&mut self, e: &Entry) -> bool {
        if self.upto.is_some_and(|u| e.seq <= u) {
            return false;
        }
        self.upto = Some(e.seq);
        match &e.item {
            Item::Agent { event: Event::Approval(a) } => {
                if !self.seen.insert(a.id.clone()) || archive_ask::is(&a.id) {
                    return false;
                }
                let (first, owed) = (self.waiting.is_empty(), self.owed());
                self.waiting.insert(a.id.clone());
                if !first && !owed {
                    self.told.insert(a.id.clone());
                }
                first
            }
            // Answered, the id may name another card later (a CLI's counter starts anew): that one is news.
            Item::Answered { approval, .. } | Item::Agent { event: Event::Withdrawn { approval } } => {
                self.waiting.remove(approval);
                if !archive_ask::is(approval) {
                    self.seen.remove(approval);
                }
                self.told.remove(approval);
                false
            }
            // The CLI's own questions end with the turn ([`archive_ask::outlives_turn`]).
            Item::Agent { event: Event::TurnFinished { .. } | Event::Exited { .. } } => {
                self.waiting.retain(|a| archive_ask::outlives_turn(a));
                self.seen.retain(|a| archive_ask::outlives_turn(a));
                self.told.retain(|a| archive_ask::outlives_turn(a));
                false
            }
            _ => false,
        }
    }

    /// Entry `seq` was weighed already.
    pub fn weighed(&self, seq: u64) -> bool {
        self.upto.is_some_and(|u| seq <= u)
    }

    /// Cards wait that the user has not heard of.
    pub fn owed(&self) -> bool {
        self.owed_besides(None)
    }

    /// The same, not counting card `own`: a server's question that is read
    /// aloud tells of its own card, and of no other.
    pub fn owed_besides(&self, own: Option<&str>) -> bool {
        self.waiting.iter().any(|a| !self.told.contains(a) && Some(a.as_str()) != own)
    }

    /// The phrase was heard to its end: the cards that wait are told —
    /// but for `own`, whose question is still to be read.
    pub fn told_besides(&mut self, own: Option<&str>) {
        self.told.extend(self.waiting.iter().filter(|a| Some(a.as_str()) != own).cloned());
    }

    /// The question of card `approval` was heard whole: that card is told.
    pub fn told_one(&mut self, approval: &str) {
        if self.waiting.contains(approval) {
            self.told.insert(approval.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Approval, Decision, Tool};

    /// The transcript so far: each entry gets the next seq.
    #[derive(Default)]
    struct Log(Vec<Entry>);

    impl Log {
        fn push(&mut self, item: Item) -> &Entry {
            let seq = self.0.len() as u64 + 1;
            self.0.push(Entry { seq, at: 0, item });
            self.0.last().unwrap()
        }

        fn card(&mut self, id: &str) -> &Entry {
            self.push(Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None }) })
        }
    }

    #[test]
    fn cards_that_come_together_are_announced_once() {
        let (mut c, mut log) = (Cards::default(), Log::default());
        let said: Vec<bool> = ["a1", "a2", "a3"].iter().map(|id| c.announce(log.card(id))).collect();
        assert_eq!(said, [true, false, false], "three cards, one phrase");
        assert!(!c.announce(log.card("a1")), "a card recorded again is not new");
        for id in ["a1", "a2", "a3"] {
            c.announce(log.push(Item::Answered { approval: id.into(), decision: Decision::Allow }));
        }
        assert!(c.announce(log.card("a4")), "all answered: the next one is news");
        c.announce(log.push(Item::Agent { event: Event::TurnFinished { ok: true, error: None } }));
        assert!(c.announce(log.card("a5")), "the CLI's question ended with its turn");
        // The whole transcript observed again: nothing is news twice.
        assert!(log.0.iter().all(|e| !c.announce(e)));
        assert!(!c.announce(log.card("a6")), "a5 still waits");
    }

    #[test]
    fn the_phrase_is_owed_until_heard_while_a_card_waits() {
        let (mut c, mut log) = (Cards::default(), Log::default());
        let answer = |c: &mut Cards, log: &mut Log, id: &str| c.announce(log.push(Item::Answered { approval: id.into(), decision: Decision::Allow }));
        assert!(!c.owed(), "no card");
        c.announce(log.card("a1"));
        c.announce(log.card("host-1"));
        assert!(c.owed(), "came, not heard yet");
        c.told_besides(None);
        assert!(!c.owed());
        answer(&mut c, &mut log, "a1");
        assert!(!c.owed(), "the other card was told with it");
        answer(&mut c, &mut log, "host-1");
        // Two cards come unheard; the first is answered by the click: the second is still owed.
        c.announce(log.card("a2"));
        c.announce(log.card("a3"));
        answer(&mut c, &mut log, "a2");
        assert!(c.owed(), "a3 waits and nobody heard of it");
        // The turn's end takes the CLI's card, not the service's own.
        c.announce(log.card("host-2"));
        c.announce(log.push(Item::Agent { event: Event::TurnFinished { ok: true, error: None } }));
        assert!(c.owed(), "a command out of the cage outlives the turn");
        answer(&mut c, &mut log, "host-2");
        assert!(!c.owed());
        // Told with nothing waiting tells no later card.
        c.told_besides(None);
        c.announce(log.card("a4"));
        assert!(c.owed());
    }

    #[test]
    fn an_ask_to_archive_is_the_dispatchers_to_say() {
        let (mut c, mut log) = (Cards::default(), Log::default());
        assert!(!c.announce(log.card("archive-1")) && !c.announce(log.card("archive-2")));
        assert!(c.announce(log.card("a1")), "an archive card waiting does not hush a real question");
        assert!(!c.announce(log.card("host-1")), "a1 still waits: the same look at the window");
    }
}
