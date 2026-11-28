// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Read-only session list from the hub cache; no persistence access.
use super::Hub;
use nova_agent::wire::SessionInfo;

impl Hub {
    /// Open sessions, the most recent first.
    pub fn list(&self) -> Vec<SessionInfo> {
        let mut list: Vec<SessionInfo> = self.sessions.values().map(|s| s.info.clone()).collect();
        list.sort_by_key(|i| std::cmp::Reverse(i.updated));
        list
    }

}
