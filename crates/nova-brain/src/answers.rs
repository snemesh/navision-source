// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which approval card an answer in the journal belongs to: the latest card
//! of its id before it.
//!
//! An approval's id is unique only for a while: the JSON-RPC ids of Codex
//! and ACP begin anew with each start of the CLI, and the service's own
//! cards (`archive-N`, `host-N`) began anew with each start of the service.
//! The journal outlives both, so the same id can name several cards in one
//! chat. Reading «answered» by the id alone hid a new card behind an old
//! card's answer — the user never saw a dispatcher's ask to archive tasks
//! 341 and 365 (2026-11-14). Here a card is the pair (id, seq of its entry),
//! and only the card an answer follows is answered by it.

use nova_agent::{
    wire::{Entry, Item},
    Decision, Event,
};
use std::collections::{HashMap, HashSet};

/// The seq of the latest card of approval `id` in `journal`.
pub fn last_card(journal: &[Entry], id: &str) -> Option<u64> {
    journal.iter().rev().find_map(|e| match &e.item {
        Item::Agent { event: Event::Approval(a) } if a.id == id => Some(e.seq),
        _ => None,
    })
}

/// The answer to the card of approval `id` at `seq`: the first one after
/// it, before a later card of the same id.
pub fn answer_of(journal: &[Entry], id: &str, seq: u64) -> Option<Decision> {
    for e in journal.iter().filter(|e| e.seq > seq) {
        match &e.item {
            Item::Answered { approval, decision } if approval == id => return Some(*decision),
            Item::Agent { event: Event::Approval(a) } if a.id == id => return None,
            _ => {}
        }
    }
    None
}

/// Whether the card of approval `id` at `seq` was answered in another app
/// the session is published in ([`Event::Withdrawn`]), before a later card
/// of the same id.
pub fn elsewhere(journal: &[Entry], id: &str, seq: u64) -> bool {
    for e in journal.iter().filter(|e| e.seq > seq) {
        match &e.item {
            Item::Agent { event: Event::Withdrawn { approval } } if approval == id => return true,
            Item::Agent { event: Event::Approval(a) } if a.id == id => return false,
            _ => {}
        }
    }
    false
}

/// The words the user said aloud that answered the card of approval `id`
/// at `seq` ([`Item::Voiced`]); `None`: it was answered by a click, or not yet.
pub fn voiced<'a>(journal: &'a [Entry], id: &str, seq: u64) -> Option<&'a str> {
    for e in journal.iter().filter(|e| e.seq > seq) {
        match &e.item {
            Item::Voiced { approval, heard } if approval == id => return Some(heard),
            Item::Agent { event: Event::Approval(a) } if a.id == id => return None,
            _ => {}
        }
    }
    None
}

/// The ids whose latest card is answered: answered after that card, or
/// answered at all when no card of the id is in `journal`.
pub fn answered(journal: &[Entry]) -> HashSet<String> {
    let mut cards: HashMap<&str, u64> = HashMap::new();
    let mut answers: HashMap<&str, u64> = HashMap::new();
    for e in journal {
        match &e.item {
            Item::Agent { event: Event::Approval(a) } => {
                cards.insert(&a.id, e.seq);
            }
            Item::Answered { approval, .. } | Item::Agent { event: Event::Withdrawn { approval } } => {
                answers.insert(approval, e.seq);
            }
            _ => {}
        }
    }
    answers.into_iter().filter(|(id, at)| cards.get(id).is_none_or(|card| at > card)).map(|(id, _)| id.to_string()).collect()
}

#[cfg(test)]
mod voiced_tests {
    use super::*;

    #[test]
    fn a_card_answered_in_claude_is_answered_there_only() {
        let card = |seq, id: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::Approval(nova_agent::Approval { id: id.into(), tool: nova_agent::Tool::Command { command: "x".into(), cwd: None }, reason: None }) } };
        let gone = |seq, id: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::Withdrawn { approval: id.into() } } };
        let journal = [card(1, "r1"), gone(2, "r1"), card(3, "r1")];
        assert!(elsewhere(&journal, "r1", 1));
        assert!(!elsewhere(&journal, "r1", 3), "a later card of the same id waits");
        assert!(answered(&journal[..2]).contains("r1"));
        assert!(!answered(&journal).contains("r1"));
    }

    #[test]
    fn the_words_belong_to_the_card_they_follow() {
        let card = |seq, id: &str| Entry { seq, at: 0, item: Item::Agent { event: Event::Approval(nova_agent::Approval { id: id.into(), tool: nova_agent::Tool::Command { command: "x".into(), cwd: None }, reason: None }) } };
        let said = |seq, id: &str, heard: &str| Entry { seq, at: 0, item: Item::Voiced { approval: id.into(), heard: heard.into() } };
        let journal = [card(1, "codex-0"), said(3, "codex-0", "Да."), card(5, "codex-0"), card(7, "codex-1")];
        assert_eq!(voiced(&journal, "codex-0", 1), Some("Да."));
        assert_eq!(voiced(&journal, "codex-0", 5), None, "a later card of the same id was not answered by them");
        assert_eq!(voiced(&journal, "codex-1", 7), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{Approval, Tool};

    fn card(seq: u64, id: &str) -> Entry {
        let a = Approval { id: id.into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None };
        Entry { seq, at: 0, item: Item::Agent { event: Event::Approval(a) } }
    }

    fn answer(seq: u64, id: &str, decision: Decision) -> Entry {
        Entry { seq, at: 0, item: Item::Answered { approval: id.into(), decision } }
    }

    /// 2026-11-14: the NovaOS dispatcher's chat had `archive-1` answered
    /// at 7504 and a new `archive-1` (tasks 341, 365) at 9702.
    #[test]
    fn an_old_cards_answer_does_not_answer_a_new_card_of_the_same_id() {
        let journal = [card(7492, "archive-1"), answer(7504, "archive-1", Decision::Allow), card(9702, "archive-1")];
        assert_eq!(answer_of(&journal, "archive-1", 7492), Some(Decision::Allow));
        assert_eq!(answer_of(&journal, "archive-1", 9702), None, "the new card waits");
        assert_eq!(last_card(&journal, "archive-1"), Some(9702));
        assert!(answered(&journal).is_empty(), "its latest card is not answered");
    }

    #[test]
    fn an_answer_after_the_latest_card_answers_it() {
        let journal = [card(1, "codex-3"), card(5, "codex-3"), answer(6, "codex-3", Decision::Deny), answer(8, "lost", Decision::Allow)];
        assert_eq!(answer_of(&journal, "codex-3", 1), None, "the earlier card was never answered");
        assert_eq!(answer_of(&journal, "codex-3", 5), Some(Decision::Deny));
        assert_eq!(answered(&journal), HashSet::from(["codex-3".to_string(), "lost".to_string()]), "an answer whose card is not loaded counts");
    }
}
