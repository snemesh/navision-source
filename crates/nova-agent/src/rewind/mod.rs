// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Putting a session's files back as they were before a message.
//!
//! Two ways, chosen by what the CLI can do. A CLI that keeps checkpoints
//! itself (Claude Code with `CLAUDE_CODE_ENABLE_SDK_FILE_CHECKPOINTING`)
//! says where they are ([`crate::Event::Checkpoint`] from its protocol) and
//! rewinds through its protocol ([`crate::Control::Rewind`]). Any other
//! gets checkpoints taken by the session itself through [`Rewind`], just
//! before each message reaches the CLI: [`Git`] in a repository.
//!
//! A checkpoint id is opaque to everyone but its maker; ours start with
//! [`git::PREFIX`] so the session knows to rewind them itself.

pub mod git;

pub use git::Git;

use crate::event::Rewound;
use std::io;

/// Checkpoints a session takes itself. Both methods block (they run git):
/// call them off the service's thread.
pub trait Rewind: Send + Sync {
    /// The files as they are now; `None`: there is nothing to keep them in
    /// (the folder is not a repository).
    fn checkpoint(&self) -> io::Result<Option<String>>;
    /// What going back to `checkpoint` changes (`dry`), or go back.
    fn rewind(&self, checkpoint: &str, dry: bool) -> Rewound;
    /// Whether `checkpoint` is one of this kind's.
    fn owns(&self, checkpoint: &str) -> bool;
}

/// What a rewind answers when it cannot go back.
pub(crate) fn failed(checkpoint: &str, dry: bool, error: impl ToString) -> Rewound {
    Rewound { checkpoint: checkpoint.into(), dry, files: Vec::new(), error: Some(error.to_string()), note: None }
}
