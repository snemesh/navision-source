// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Release client subscriptions and cold journal memory.
use super::{Hub, Slot};
use std::time::Instant;

impl Hub {
    /// The client is gone.
    pub fn drop_client(&mut self, client: u64) {
        self.phone_scopes.remove(&client);
        self.talks_gone(client);
        self.drain_gone(client, Instant::now());
        self.judges_rest();
        self.unfollow_history(client);
        self.unfollow_sessions(client);
        for slot in self.sessions.values_mut() {
            slot.subscribers.retain(|c| c.id != client);
            slot.waiting.retain(|(c, ..)| c.id != client);
            slot.cool();
        }
        self.watchers.retain(|c| c.id != client);
    }

    /// Unload the journals nobody needs (memory is short). Returns how many.
    pub fn drop_cold(&mut self) -> usize {
        self.sessions.values_mut().map(Slot::cool).filter(|&cooled| cooled).count()
    }

}
