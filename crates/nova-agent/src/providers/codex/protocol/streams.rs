// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's messages Codex streams, and the ones it gives up.
//!
//! A message comes as `item/agentMessage/delta` pieces and ends with its
//! `item/completed`. A message put into the running turn (`turn/steer`:
//! the user's words, a quick phrase's note) makes Codex stop the answer it
//! is sampling and start it over with that message in view: the message it
//! was streaming never completes, is not in its history and sends nothing
//! to say so (codex-cli 0.164, seen 15.11.2026: «Проверю, почему в рев»
//! shown and spoken, #1684). What tells it is the next item starting in the
//! same thread while the message is open, or the turn completing with it
//! open. Then the message is [`Event::Dropped`](crate::Event::Dropped).
//!
//! A turn stopped (interrupted) or failed keeps what was streamed: that
//! cut is real, and the turn's end says so.

use std::collections::HashMap;

/// Messages streamed and not completed yet, by thread (`""`: the agent's
/// own, else a subagent's): a subagent's items never close the agent's.
#[derive(Debug, Default)]
pub(super) struct Streams {
    open: HashMap<String, Vec<String>>,
}

impl Streams {
    /// A piece of message `id` came.
    pub fn delta(&mut self, thread: &str, id: &str) {
        let open = self.open.entry(thread.to_string()).or_default();
        if !open.iter().any(|o| o == id) {
            open.push(id.to_string());
        }
    }

    /// Message `id` completed: true when it was streamed (its text was
    /// sent in pieces already).
    pub fn completed(&mut self, thread: &str, id: &str) -> bool {
        let Some(open) = self.open.get_mut(thread) else { return false };
        let Some(at) = open.iter().position(|o| o == id) else { return false };
        open.remove(at);
        true
    }

    /// Item `id` started in `thread`: the messages still open there were
    /// given up.
    pub fn started(&mut self, thread: &str, id: &str) -> Vec<String> {
        let Some(open) = self.open.get_mut(thread) else { return Vec::new() };
        let (given_up, still): (Vec<String>, Vec<String>) = std::mem::take(open).into_iter().partition(|o| o != id);
        *open = still;
        given_up
    }

    /// `thread`'s turn ended; `completed`: as it should (not stopped, not
    /// failed). The messages still open are given up then, else kept.
    pub fn turn_over(&mut self, thread: &str, completed: bool) -> Vec<String> {
        let open = self.open.remove(thread).unwrap_or_default();
        if completed {
            open
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_left_open_when_the_next_item_starts_is_given_up() {
        let mut s = Streams::default();
        s.delta("", "m1");
        s.delta("", "m1");
        assert_eq!(s.started("", "m1"), Vec::<String>::new(), "its own start ends nothing");
        assert_eq!(s.started("", "steer"), vec!["m1".to_string()]);
        assert!(!s.completed("", "m1"), "given up once, not again");
    }

    #[test]
    fn a_completed_message_is_not_given_up_and_a_subagent_does_not_close_the_agent() {
        let mut s = Streams::default();
        s.delta("", "m1");
        assert!(s.started("th2", "x1").is_empty(), "a subagent's item");
        assert!(s.completed("", "m1"));
        assert!(s.started("", "x2").is_empty());
        assert!(!s.completed("", "m9"), "never streamed: shown whole from its completion");
    }

    #[test]
    fn a_turn_that_completed_gives_up_what_is_open_one_stopped_keeps_it() {
        let mut s = Streams::default();
        s.delta("", "m1");
        assert_eq!(s.turn_over("", true), vec!["m1".to_string()]);
        s.delta("", "m2");
        assert!(s.turn_over("", false).is_empty());
        assert!(s.started("", "x").is_empty(), "the turn's end forgot it");
    }
}
