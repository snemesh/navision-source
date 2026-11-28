// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One session in the hub: its journal, and the clients watching it.

use super::{asked, follow_up, now_ms, past, rounds, updates, Slot};
use crate::{journal::Journal, server::Client};
use nova_agent::wire::{Entry, Item, Message, SessionInfo, State};
use std::time::Instant;

pub(super) fn no_session(id: u64) -> String {
    format!("no session {id}")
}

impl Slot {
    pub(super) fn new(info: SessionInfo, journal: Journal) -> Slot {
        Slot {
            info,
            journal,
            project_reads: Default::default(),
            evidence: Default::default(),
            agent: None,
            generation: 0,
            pending: Vec::new(),
            persons: Vec::new(),
            subscribers: Vec::new(),
            waiting: Vec::new(),
            loading: None,
            limits: None,
            past: past::Past::default(),
            quiet_since: Instant::now(),
            warned: false,
            stop_asked: None,
            turn: false,
            turns: 0,
            request_origin: None,
            person_turn: None,
            reconfigure: false,
            on: Default::default(),
            endpoint: None,
            resolving: None,
            resolving_since: Instant::now(),
            queued: Vec::new(),
            held: false,
            updates: updates::Updates::default(),
            delegates: false,
            sub: Default::default(),
            heard: Default::default(),
            round: rounds::Round::default(),
            host_allowed: Vec::new(),
            asked: asked::Asked::default(),
            project: None,
            later: follow_up::Later::default(),
            carried: Default::default(),
            soul: Default::default(),
            handing_wait: None,
            after_mark: None,
            unheard: Default::default(),
            commands: None,
            talk: Default::default(),
            whom: Default::default(),
            compact: Default::default(),
            keep: Default::default(),
            told_cut: false,
            feed: Default::default(),
            thoughts: Default::default(),
        }
    }

    /// Send the journal after `after` to `client` and subscribe it. The
    /// replay goes in pieces of up to [`REPLAY_CHUNK`] bytes of lines, each
    /// one line of its queue: a long journal neither fills the queue nor
    /// becomes one line past the client's [`nova_agent::wire::MAX_LINE`].
    /// A client cut off meanwhile is not subscribed.
    pub(super) fn attach(&mut self, client: &Client, after: u64) -> Message {
        let mut chunk = String::new();
        let mut sent = true;
        for entry in self.journal.entries().iter().filter(|e| e.seq > after) {
            let line = line(self.info.id, entry);
            if !chunk.is_empty() && chunk.len() + line.len() >= REPLAY_CHUNK {
                sent = client.send_replay(std::mem::take(&mut chunk));
                if !sent {
                    break;
                }
            }
            if !chunk.is_empty() {
                chunk.push('\n');
            }
            chunk.push_str(&line);
        }
        if sent && !chunk.is_empty() {
            sent = client.send_replay(chunk);
        }
        if sent && !self.subscribers.iter().any(|c| c.id == client.id) {
            self.subscribers.push(client.clone());
        }
        Message::Attached { info: Box::new(self.info.clone()), last_seq: self.journal.last_seq(), pending: self.pending.clone() }
    }

    /// Journal `item` and send it to the attached clients.
    pub(super) fn record(&mut self, item: Item) {
        // The person's word is their turn, whichever way it came ([`Slot::answered`]).
        if matches!(item, Item::User { source: None, .. }) {
            self.answered();
        }
        let now = now_ms();
        self.info.updated = now;
        self.record_at(item, now);
    }

    /// Journal `item` said at `at`; held while the past is read ([`past`]).
    pub(super) fn record_at(&mut self, item: Item, at: i64) {
        let Some(item) = self.past.hold(item, at) else { return };
        let entries = self.journal.push(item, at);
        self.tell(&entries);
    }

    /// Write the entry still streaming; long tool output's end goes out.
    pub(super) fn flush(&mut self) {
        let entries = self.journal.flush();
        self.tell(&entries);
    }

    pub(super) fn tell(&mut self, entries: &[Entry]) {
        // A voice's talk goes to the chat it is about too ([`super::voice_feed`]).
        if self.info.role == nova_agent::wire::Role::Companion {
            self.feed.heard(entries);
        }
        for entry in entries {
            let delta_line = line(self.info.id, entry);
            let snapshot = self.subscribers.iter().any(|c| c.snapshots).then(|| {
                let full = self.journal.entries().iter().find(|e| e.seq == entry.seq).unwrap_or(entry);
                line(self.info.id, full)
            });
            self.subscribers.retain(|c| c.send(if c.snapshots { snapshot.as_ref().unwrap_or(&delta_line).clone() } else { delta_line.clone() }));
        }
    }

    /// Unload the journal if nobody needs it: the agent sleeps and no
    /// client watches. Returns whether anything was unloaded.
    pub(super) fn cool(&mut self) -> bool {
        if self.info.state != State::Asleep || !self.subscribers.is_empty() || !self.waiting.is_empty() || self.reading_past() {
            return false;
        }
        // A load under way would miss what is written from now on.
        self.loading = None;
        // The line of an end its parent was not told yet needs the journal ([`super::outcome`]).
        self.read_ending();
        self.journal.unload()
    }
}

/// Bytes of replayed lines sent as one line of a client's queue. Why: a
/// replay as one line would grow with the journal past what a client takes
/// in one line ([`nova_agent::wire::MAX_LINE`]); a line per entry would use
/// up the queue's places ([`crate::server::QUEUE`]) on a journal of
/// thousands. At this size a journal of 100 MB takes 400 places. It cuts
/// nothing: every entry goes, only grouped. One entry longer than this is a
/// piece of its own (entries are cut to 256 KB, `journal::cap`).
pub(super) const REPLAY_CHUNK: usize = 256 * 1024;

fn line(id: u64, entry: &Entry) -> String {
    serde_json::to_string(&Message::Entry { id, entry: entry.clone() }).unwrap_or_default()
}
