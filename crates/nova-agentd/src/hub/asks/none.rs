// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Это не вопрос» (#1612): the user says the question the service read
//! off an answer is none. The words are read, not understood ([`super::read`]):
//! a step of instructions or a report may still read as a question, and
//! before this the only way out of «ждёт» was to write to the agent, which
//! starts it on a turn nobody wanted. Now the mark goes and the agent hears
//! nothing; the decisions list, the banner and the dispatcher's news let it
//! go as they do an answer.

use super::super::{no_session, Hub};

impl Hub {
    /// Session `id`'s question in words is none, by the user's word.
    pub(in super::super) fn not_a_question(&mut self, id: u64) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.info.asks.take().is_none() {
            return Err(crate::words::decisions::no_question(id));
        }
        tracing::info!(id, "the user says the question read off a turn's end is none: it waits for nobody");
        self.store.save(&slot.info, false);
        // What its dispatcher has not been told yet is not told: it waits no more.
        self.put_off(id);
        self.asks_over(id);
        self.tell_watchers();
        Ok(())
    }
}
