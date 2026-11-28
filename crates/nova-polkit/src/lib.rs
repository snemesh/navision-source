// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! NovaOS's polkit authentication agent, without a window: when a program
//! of the user's session (Диски, Помощник) asks the system for an
//! administrator's action, polkitd asks the session's agent, the agent
//! asks the user for the password, and `polkit-agent-helper-1` checks it
//! with PAM and tells polkitd. The window is `nova-polkit-agent`'s.
//!
//! - [`agent`]: the D-Bus object polkitd calls, and the registration for
//!   the login session;
//! - [`driver`]: the agent's thread, one request at a time ([`queue`]),
//!   each a [`flow`] from first prompt to outcome;
//! - [`helper`]: the conversation with `polkit-agent-helper-1`;
//! - [`prompt`]: the dialog as a trait, with a terminal adapter;
//! - [`actions`] and [`asker`]: what the dialog says («Диски» хотят
//!   отформатировать /dev/nvme1n1);
//! - [`root`]: the words for a command an agent wants to run as root:
//!   the whole command, and what in it deserves a second look;
//! - [`phone`]: the words for a phone that asks to be connected: the code to compare, the device, its projects and
//!   rights; a question missing any of them gets no dialog;
//! - [`secret`]: the password, wiped when dropped, never logged.
//!
//! The password leaves the agent's process only into the helper's input.

pub mod actions;
pub mod agent;
pub mod asker;
pub mod driver;
pub mod flow;
pub mod helper;
pub mod phone;
pub mod prompt;
pub mod queue;
pub mod request;
pub mod root;
pub mod secret;

pub use flow::Outcome;
pub use request::{Identity, Request};
pub use secret::Secret;
