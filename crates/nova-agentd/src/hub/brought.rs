// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a message of the user's brings besides its words: a side
//! question's answer («Вернуть в чат», [`nova_agent::aside`]) and the
//! reaction it is ([`nova_agent::reaction`]), where an answer said
//! aloud came from ([`nova_agent::aloud`]), and that the microphone heard
//! it ([`Brought::heard`]). They go with the message
//! wherever it goes — at once, into the queue, steered into a running
//! turn, held for a server — the agent hears them framed around its words,
//! and the journal keeps them beside the words.

use nova_agent::{aside::Carried, reaction::Reaction};

/// A message's side answer and reaction, kept with it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Brought {
    pub delivery: Option<nova_agent::follow::Delivery>,
    pub aside: Option<Carried>,
    pub reaction: Option<Reaction>,
    /// Said aloud, the answer to a task's question: set by the service alone ([`nova_agent::aloud`]).
    pub aloud: Option<nova_agent::aloud::Aloud>,
    /// Heard by a voice talk's microphone (`Request::Say`'s `heard`), the desktop's or a phone's: a Dispatcher
    /// hears it with [`nova_agent::quick::SPOKEN`] ahead, its answer kept short ([`Brought::spoken`]).
    pub heard: bool,
    /// Passed on by the session's voice in the person's name (`Item::User`'s `relayed`, [`super::voice_feed`]).
    pub relayed: bool,
    /// When the person said it (Unix ms), for a message that waited in the queue: how long they were away is
    /// counted to their words, not to the moment these go (`hub/quick/away.rs`). `None`: said now.
    pub said_at: Option<i64>,
    /// Said by the person themself: the user's door, no agent's process above the caller (set by the service alone,
    /// never from the wire). The turn it reaches is the person's ([`super::Slot::person_spoke`]).
    pub person: bool,
}

impl Brought {
    pub fn new(aside: Option<Carried>, reaction: Option<Reaction>) -> Brought {
        Brought { delivery: None, aside, reaction, aloud: None, heard: false, relayed: false, said_at: None, person: false }
    }

    /// What the agent hears for the message `text` (its files already
    /// listed in it): the reaction around it, the side answer ahead of all.
    pub fn told(&self, text: &str) -> String {
        let text = match &self.reaction {
            Some(r) => nova_agent::reaction::told(text, r),
            None => text.to_string(),
        };
        match &self.aside {
            Some(a) => nova_agent::aside::told(&text, a),
            None => text,
        }
    }

    /// Something more than words comes with the message.
    pub fn any(&self) -> bool {
        self.delivery.is_some() || self.aside.is_some() || self.reaction.is_some() || self.aloud.is_some() || self.heard || self.relayed || self.person
    }

    /// The service's `notes` ahead of the words, as an agent of `role` hears them: a Dispatcher's answer to words
    /// heard aloud is listened to, so [`nova_agent::quick::SPOKEN`] comes last; typed words and other agents' as they were.
    pub fn spoken(&self, notes: Vec<String>, role: nova_agent::wire::Role) -> Vec<String> {
        match self.heard && role == nova_agent::wire::Role::Dispatcher {
            true => nova_agent::quick::spoken(notes),
            false => notes,
        }
    }
}

/// The words a message is journaled with: a reaction said with no words
/// is its short line ([`nova_agent::reaction::shown`]), which titles a
/// new chat, tells a dispatcher of it and shows in an older window.
pub fn words(text: String, reaction: Option<&Reaction>) -> String {
    match reaction {
        Some(r) if text.trim().is_empty() => nova_agent::reaction::shown(r),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reaction_frames_the_words_and_the_side_answer_goes_first() {
        let r = Reaction::new("👎", "таблица", 4);
        let a = Carried::new("что такое PTY?", "Псевдотерминал.");
        let both = Brought::new(Some(a.clone()), Some(r.clone()));
        let heard = both.told("");
        assert!(heard.starts_with("While you worked") && heard.contains("[Реакция пользователя 👎]"), "{heard}");
        assert_eq!(Brought::default().told("привет"), "привет");
        assert!(both.any() && !Brought::default().any());
    }

    #[test]
    fn a_reaction_without_words_is_journaled_as_its_line() {
        let r = Reaction::new("👍", "таблица", 4);
        assert_eq!(words(String::new(), Some(&r)), "👍 «таблица»");
        assert_eq!(words("и ещё".into(), Some(&r)), "и ещё");
        assert_eq!(words(String::new(), None), "");
    }
}
