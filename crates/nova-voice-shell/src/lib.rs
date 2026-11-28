// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The shell's side of voice, free of Wayland: what the compositor keeps
//! about dictation and «Голос NovaOS» while `nova-voxd` does the work.
//! The course of one dictation is [`coordinator`] over the plan of its
//! live text ([`live_text`]) and when text waiting for Ctrl+V may go
//! ([`release`]); the voice of the system as the control socket sees it is
//! [`speech`], set up by [`settings`]; Settings → Голос is [`page`].
//! `nova-comp/src/voice/` puts all of it on `NovaState`.

pub mod coordinator;
pub mod live_text;
pub mod page;
pub mod release;
/// Settings → Голос as kept in `settings.json`: in `nova-voice`, where the phone's talk at the owner reads it too.
pub use nova_voice::settings;
pub mod speech;

/// What sending text to the focused window did (`TextInputState::send`
/// in the compositor).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendOutcome {
    Sent,
    GateClosed,
    Nobody,
}
