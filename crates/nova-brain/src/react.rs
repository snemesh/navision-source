// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Reactions in the chat ([`nova_agent::reaction`]): the user selects a
//! fragment of an answer and puts an emoji on it. It goes to the agent as
//! a message of its own — queued while the agent works, as any message
//! is — and comes back in the journal as the user's turn with its
//! reaction, from which the transcript knows which answers were reacted to
//! ([`reactions`]).

use crate::{io::Req, BrainApp, Entry, Item};
use nova_agent::follow::Follow;
pub use nova_agent::reaction::{mood_of, Mood, Reaction, SET};
use nova_agent::wire::Request;
use std::collections::HashMap;

impl BrainApp {
    /// Put `emoji` on `quote`, a fragment of journal entry `entry` of the
    /// chat shown; false when there is no chat or nothing selected.
    pub fn react(&mut self, emoji: &str, quote: &str, entry: u64) -> bool {
        let Some(id) = self.current.filter(|_| !quote.trim().is_empty()) else { return false };
        let reaction = Reaction::new(emoji, quote, entry);
        // While the agent works it waits its turn: a reaction does not cut into the work.
        let say = Request::Say { id, text: String::new(), attachments: Vec::new(), follow: Follow::Queue, aside: None, reaction: Some(reaction), heard: false };
        self.status = None;
        self.scroll.stick = true;
        self.ask(Req::Plain(say));
        true
    }
}

/// The emoji put on each entry of `transcript`, by its `seq`, in the order
/// they were put (the same one twice: twice).
pub fn reactions(transcript: &[Entry]) -> HashMap<u64, Vec<String>> {
    let mut out: HashMap<u64, Vec<String>> = HashMap::new();
    for e in transcript {
        if let Item::User { reaction: Some(r), .. } = &e.item {
            out.entry(r.entry).or_default().push(r.emoji.clone());
        }
    }
    out
}

/// Whether the user can react to a fragment of `e`: an answer of the
/// agent's (its words, a thought, a note), not their own message.
pub fn reactable(e: &Entry) -> bool {
    matches!(e.item, Item::Agent { .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Event;

    fn said(seq: u64, emoji: &str, on: u64) -> Entry {
        let r = Reaction::new(emoji, "таблица", on);
        Entry { seq, at: 0, item: Item::User { relayed: false, aloud: None, delivery: None,
            text: nova_agent::reaction::shown(&r), attachments: vec![], source: None, aside: None, reaction: Some(r) } }
    }

    #[test]
    fn reactions_are_found_by_the_entry_they_are_on() {
        let answer = Entry { seq: 2, at: 0, item: Item::Agent { event: Event::Text { id: "m".into(), delta: "| a |".into() } } };
        let t = vec![Entry { seq: 1, at: 0, item: Item::user("сравни") }, answer.clone(), said(3, "👍", 2), said(4, "🔥", 2), said(5, "👎", 9)];
        let r = reactions(&t);
        assert_eq!(r[&2], ["👍", "🔥"]);
        assert_eq!(r[&9], ["👎"]);
        assert!(!r.contains_key(&1));
        assert!(reactable(&answer) && !reactable(&t[0]));
    }

    #[test]
    fn nothing_selected_or_no_chat_sends_nothing() {
        let mut a = crate::tests::app();
        assert!(!a.react("👍", "  ", 2));
        a.current = None;
        assert!(!a.react("👍", "таблица", 2));
        a.current = Some(7);
        assert!(a.react("👍", "таблица", 2));
        assert!(a.scroll.stick, "the answer to it shows");
    }
}
