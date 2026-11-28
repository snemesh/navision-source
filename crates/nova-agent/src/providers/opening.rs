// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a session of a CLI ends when it does not open: one contract for
//! every adapter, so no chat waits for good (#1101, #1130, #1131).
//!
//! - **Lost.** The CLI no longer has the conversation it was asked to go on
//!   with: Claude Code's «No conversation found», Codex's «no rollout
//!   found» (its thread file is written only with the first message, so a
//!   thread that never had a turn cannot be resumed after a restart), an
//!   ACP agent refusing `session/load` or `session/resume` (-32002, or
//!   OpenCode's -32602 «session not found»). The adapter tells
//!   [`Event::Lost`] instead of a failed turn; the service goes on in a new
//!   session of the same CLI with the chat's journal (`nova-agentd`'s
//!   `hub/lost.rs`). Asking for the same session again would fail the same
//!   way at every message.
//! - **Not opened.** The handshake or the session is refused (a sign-in, a
//!   protocol version, a model the CLI does not have): every message waiting
//!   for the session ends as a turn that failed, with the reason
//!   ([`refused`]), and the adapter keeps where it failed ([`Again`]): the
//!   next message tries from there — after `codex login` in a terminal the
//!   chat works without a restart.
//! - **Stopped while opening.** «Стоп» while messages wait for the session
//!   ends them as turns the user stopped ([`stopped`]): `Protocol::interrupt`
//!   gives these events, and none of the messages is sent when the session
//!   opens later.
//!
//! Zed's ACP client shows a refused load with «Retry» and a sign-in screen
//! for -32000; Codex's TUI says «No saved session found»: none goes on
//! silently in a new session. NovaOS does go on, but tells it in the chat
//! (the handoff's mark) and gives the new session the journal.
//!
//! `providers/contract` checks every adapter of the registry for all three
//! through a fake of its CLI; an adapter without one fails that test.

use crate::event::Event;

/// Where an adapter whose session did not open starts again with the next
/// message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Again {
    /// The handshake was refused (`initialize`): it is sent again.
    Handshake,
    /// The handshake went, the session was refused: it is asked for again.
    Open,
}

/// The turns of `waiting` messages whose session did not open: each starts
/// and fails with `why`, as a turn the CLI ran would. With none waiting the
/// reason is still told, as an error.
pub(crate) fn refused(waiting: usize, why: &str) -> Vec<Event> {
    if waiting == 0 {
        return vec![Event::Error(why.to_string())];
    }
    ended(waiting, Some(why))
}

/// The turns of `waiting` messages the user stopped before their session
/// opened ([`Event::is_stop`]).
pub(crate) fn stopped(waiting: usize) -> Vec<Event> {
    ended(waiting, None)
}

fn ended(waiting: usize, why: Option<&str>) -> Vec<Event> {
    let turn = [Event::TurnStarted, Event::TurnFinished { ok: false, error: why.map(String::from) }];
    turn.into_iter().cycle().take(2 * waiting).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_waiting_message_ends_and_a_refusal_is_told_even_with_none() {
        let failed = Event::TurnFinished { ok: false, error: Some("войдите".into()) };
        assert_eq!(refused(2, "войдите"), [Event::TurnStarted, failed.clone(), Event::TurnStarted, failed]);
        assert_eq!(refused(0, "войдите"), [Event::Error("войдите".into())]);
        let ends = stopped(1);
        assert!(ends[1].is_stop(), "{ends:?}");
        assert!(stopped(0).is_empty());
    }
}
