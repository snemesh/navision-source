// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When the phone's cards were asked (docs/phone/b2-activity.md, `DecisionsAt`): a card's revision is the journal
//! sequence number of its approval (`phone_cards`), and the time of that entry is when the person was asked.
use super::Hub;

impl Hub {
    /// The time (Unix ms) of entry `seq` of session `session`, if the journal in memory holds it. Read in the actor
    /// turn that releases the cards: the entries in memory, newest first, as the cards' own lookup reads them.
    pub fn phone_asked_at(&self, session: u64, seq: u64) -> Option<i64> {
        let slot = self.sessions.get(&session)?;
        slot.journal.entries().iter().rev().take_while(|e| e.seq >= seq).find(|e| e.seq == seq).map(|e| e.at)
    }
}

#[cfg(test)]
impl Hub {
    /// Isolated stand: `event` from the agent of session `id`, as its CLI would send it.
    pub fn phone_test_event(&mut self, id: u64, event: nova_agent::Event, now: std::time::Instant) {
        let generation = self.sessions[&id].generation;
        self.on_event(id, generation, event, now);
    }
}
