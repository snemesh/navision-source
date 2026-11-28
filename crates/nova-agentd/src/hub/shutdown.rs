// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Flush session journals and outstanding promises when the service shuts down.

use super::Hub;

impl Hub {
    /// Write what is still being streamed and wait for the disk, before
    /// the service stops.
    pub fn shutdown(&mut self) {
        self.keep_cards();
        // Words heard still waiting for whom they were said to: queued, held ([`super::whom`]).
        self.keep_heard();
        for slot in self.sessions.values_mut() {
            slot.flush();
        }
        self.keep_promises();
        self.keep_boards();
        self.store.sync();
    }
}
