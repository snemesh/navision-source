// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The composer under the transcript, as a model: the message being
//! typed, the files given with it, dictated words not final yet, and the
//! `/` and `@` list over it. The window draws it; [`crate::BrainApp`]
//! sends it, restores it and dictates into it.

use crate::{attach::Attachments, complete, Draft};

/// What the composer holds.
#[derive(Default)]
pub struct Composer {
    pub draft: Draft,
    /// Files given with the draft (the chips over the composer).
    pub attachments: Attachments,
    /// Dictated text not final yet (VoX), shown at the cursor.
    pub preedit: String,
    /// The draft's `/` and `@` list.
    pub complete: complete::Completer,
    /// «/btw» and the guess of the next message ([`crate::aside`]).
    pub side: crate::aside::Side,
    /// A message sent while the agent works, and the queued one being
    /// edited ([`crate::queue`]).
    pub follow: crate::queue::FollowUp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_composer_is_empty() {
        let c = Composer::default();
        assert!(c.draft.is_blank() && c.attachments.is_empty() && c.preedit.is_empty());
    }
}
