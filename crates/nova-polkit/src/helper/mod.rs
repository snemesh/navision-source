// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The conversation with `polkit-agent-helper-1`, the root program that
//! runs PAM for the agent: it gets the user name and polkit's cookie,
//! asks PAM's questions (the password) line by line, and itself tells
//! polkitd the outcome. The agent only relays the password.
//!
//! How the helper is reached is a [`Transport`]: polkit 127 runs it per
//! connection on `/run/polkit/agent-helper.socket` (systemd socket
//! activation, no setuid bit), older ones as a setuid program on pipes
//! (`system`). Lines are read on a worker thread of their own and handed
//! over as [`Event`]s; tests replay recorded transcripts instead.

pub mod protocol;
pub mod system;

pub use protocol::Line;

use crate::Secret;
use std::io;

/// What a running conversation reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Line(Line),
    /// The helper went away without a last word (killed, crashed).
    Gone,
}

/// Where conversation events go: called on the reader thread.
pub type Sink = Box<dyn Fn(Event) + Send>;

/// Starts conversations with the helper.
pub trait Transport: Send {
    /// A new conversation proving `user`'s identity for polkit's `cookie`;
    /// what the helper says comes to `sink`, ending with `SUCCESS`,
    /// `FAILURE` or [`Event::Gone`].
    fn start(&mut self, user: &str, cookie: &str, sink: Sink) -> io::Result<Box<dyn Conversation>>;
}

/// A running helper.
pub trait Conversation: Send {
    /// Answers PAM's question: the line goes to the helper, nowhere else.
    fn answer(&mut self, secret: &Secret) -> io::Result<()>;
    /// Ends the conversation now (a cancel): the helper is killed or cut
    /// off and answers polkitd with a failure, if at all. Also on drop.
    fn stop(&mut self);
}
