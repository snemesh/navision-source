// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How many messages said to the CLI no `result` answered yet.
//!
//! A message is not a turn of its own. Said while a turn runs, Claude Code
//! takes it into that turn at its next step (a `queued_command` in its
//! transcript) and ends both with one `result`; said too late for that, it
//! is the next turn, with a `result` of its own (2.1.319, recorded
//! 2026-11-26: `fixtures/said-mid-turn.jsonl`). Either way the CLI echoes a
//! message when it takes it (`--replay-user-messages`), so the echoes since
//! the last `result` are the messages that `result` answers.
//!
//! Counted one `result` a message, every message the Dispatcher's tools
//! said into a working task left one «waiting» for good (#1879): the end of
//! the next turn another Claude session began was then taken for a turn of
//! the app's with ours behind it and swallowed, and the chat worked until
//! the CLI was started again.

#[derive(Debug, Default)]
pub(super) struct Said {
    /// Said and not answered by a `result` yet.
    waiting: usize,
    /// Of those, echoed since the last `result`: the turn that runs has them.
    taken: usize,
}

impl Said {
    /// A message went to the CLI.
    pub(super) fn said(&mut self) {
        self.waiting += 1;
    }

    /// The CLI echoed a message of ours: the turn that runs took it.
    pub(super) fn taken(&mut self) {
        self.taken = (self.taken + 1).min(self.waiting);
    }

    /// A `result` that ends a turn: it answers what that turn took — one
    /// message at least, for a CLI whose echo did not come.
    pub(super) fn answered(&mut self) {
        self.waiting -= self.taken.max(1).min(self.waiting);
        self.taken = 0;
    }

    /// Messages still to be answered: a turn of ours runs or is to come.
    pub(super) fn waiting(&self) -> usize {
        self.waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_answers_every_message_its_turn_took() {
        let mut s = Said::default();
        s.said();
        s.taken();
        // Said into the running turn and taken by it: one `result` for both.
        s.said();
        s.taken();
        s.answered();
        assert_eq!(s.waiting(), 0, "nothing waits after the turn that took both");
    }

    #[test]
    fn a_message_not_taken_yet_waits_for_its_own_turn() {
        let mut s = Said::default();
        s.said();
        s.taken();
        s.said();
        s.answered();
        assert_eq!(s.waiting(), 1, "said too late for the turn: the next one is its");
        s.taken();
        s.answered();
        assert_eq!(s.waiting(), 0);
    }

    #[test]
    fn a_result_with_no_echo_answers_one_and_never_more_than_wait() {
        let mut s = Said::default();
        s.said();
        s.said();
        s.answered();
        assert_eq!(s.waiting(), 1, "a CLI that echoes nothing: a result a message, as before");
        s.answered();
        s.answered();
        assert_eq!(s.waiting(), 0, "a turn the CLI began itself answers nothing of ours");
        // An echo with nothing said (the app's told twice) takes nothing.
        s.taken();
        s.said();
        s.answered();
        assert_eq!(s.waiting(), 0);
    }

    /// #1879, as Claude Code 2.1.319 wrote it (2026-11-26): a message said
    /// while a command of the turn ran was taken into that turn, one
    /// `result` for both. The turn another Claude session began after it
    /// must end as a turn of its own: counted a `result` a message, one of
    /// ours still «waited», that end was swallowed and the chat worked on.
    #[test]
    fn a_turn_another_session_begins_ends_after_a_message_was_taken_mid_turn() {
        use crate::{providers::claude::protocol::ClaudeProtocol, Event, Protocol};
        let mut p = ClaudeProtocol::new();
        let mut events = Vec::new();
        for (n, line) in include_str!("fixtures/said-mid-turn.jsonl").lines().enumerate() {
            // The first message starts the CLI; the second is said while its command runs.
            if n == 0 {
                p.say("Run the shell command `sleep 12; echo ok` with the Bash tool, then answer with one word: done.");
            }
            if line.contains(r#""subtype":"task_started""#) {
                p.say("Also end your answer with the word fish.");
            }
            events.extend(p.read(line).events);
        }
        let ended = |events: &[Event]| events.iter().filter(|e| matches!(e, Event::TurnFinished { .. })).count();
        assert_eq!(ended(&events), 1, "one turn for the two messages: {events:?}");
        let mut events = Vec::new();
        for line in [
            r#"{"type":"command_lifecycle","command_uuid":"p1","state":"queued"}"#,
            r#"{"type":"command_lifecycle","command_uuid":"p1","state":"started"}"#,
            r#"{"type":"system","subtype":"status","status":"requesting"}"#,
            r#"{"type":"user","uuid":"p1","isReplay":true,"isSynthetic":true,"origin":{"kind":"peer","from":"uds:/run/x.sock"},"message":{"role":"user","content":"Another Claude session sent a message"}}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"result":"ок","num_turns":1}"#,
        ] {
            events.extend(p.read(line).events);
        }
        assert!(events.contains(&Event::TurnStarted), "{events:?}");
        assert_eq!(ended(&events), 1, "the peer's turn ends: {events:?}");
    }
}
