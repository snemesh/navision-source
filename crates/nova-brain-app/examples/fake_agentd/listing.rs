// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session list for the windows that follow it
//! (`Request::FollowSessions`), as the service tells it: the whole list
//! on the follower's own queue ahead of the reply, then what changed
//! (`nova_agent::listed`) after every request and every change of state.

use super::*;

/// Who follows the list, and what they were told last.
#[derive(Default)]
pub(crate) struct Followers {
    clients: HashSet<u64>,
    told: std::collections::BTreeMap<u64, SessionInfo>,
}

impl World {
    /// `client` follows the list from now on: the whole of it first.
    pub(crate) fn follow_sessions(&mut self, client: u64) -> Message {
        self.tell_listed();
        if self.listing.clients.is_empty() {
            self.listing.told = self.sessions.iter().map(|s| (s.id, s.clone())).collect();
        }
        let whole = Message::Sessions { sessions: self.sessions.clone(), limits: self.limits() };
        if let Some((_, tx)) = self.clients.get(&client) {
            let _ = tx.send(serde_json::to_string(&whole).unwrap());
        }
        self.listing.clients.insert(client);
        Message::Ok
    }

    /// Tell the followers what changed in the list.
    pub(crate) fn tell_listed(&mut self) {
        self.listing.clients.retain(|c| self.clients.contains_key(c));
        if self.listing.clients.is_empty() {
            return;
        }
        let change = nova_agent::listed::diff(&mut self.listing.told, &self.sessions);
        if change.is_empty() {
            return;
        }
        let line = serde_json::to_string(&Message::Listed { changed: change.changed, removed: change.removed, limits: None }).unwrap();
        self.tell_followers(&line);
    }

    /// Tell the followers the limits, read anew (`usage.rs`).
    pub(crate) fn tell_limits(&mut self) {
        self.listing.clients.retain(|c| self.clients.contains_key(c));
        let line = serde_json::to_string(&Message::Listed { changed: Vec::new(), removed: Vec::new(), limits: Some(self.limits()) }).unwrap();
        self.tell_followers(&line);
    }

    fn tell_followers(&self, line: &str) {
        for client in &self.listing.clients {
            if let Some((_, tx)) = self.clients.get(client) {
                let _ = tx.send(line.to_string());
            }
        }
    }
}
