// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's journal read back from the disk for the clients that ask
//! while it is out of memory (a sleeping chat nobody watched): their
//! attach or brief waits for it, and the load is taken only while the
//! journal was not unloaded again meanwhile.

use super::{no_session, Hub};
use crate::{actor::Msg, server::Client};
use nova_agent::wire::{Entry, Message};
use std::sync::mpsc::Sender;

/// What a client waits for while a journal is read back.
pub(super) enum Wants {
    /// To attach, with the entries after this seq.
    Attach(u64),
    Brief,
    ProjectEvidence { dispatcher: u64, seq: u64 },
}

impl Hub {
    /// Send the journal after `after` and subscribe; `None` when the
    /// journal is being read back first ([`Hub::on_loaded`] replies).
    pub(super) fn attach(&mut self, client: &Client, id: u64, after: u64, reply: Sender<Message>) -> Result<Option<Message>, String> {
        self.read_past(id);
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if slot.journal.covers(after) && !slot.reading_past() {
            return Ok(Some(slot.attach(client, after)));
        }
        self.wait_for_journal(id, client, Wants::Attach(after), reply);
        Ok(None)
    }

    /// Read session `id`'s journal back (unless that is under way) and
    /// answer `client` once it is in ([`Hub::on_loaded`]).
    pub(super) fn wait_for_journal(&mut self, id: u64, client: &Client, wants: Wants, reply: Sender<Message>) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.loading.is_none() {
            self.loads += 1;
            let (inbox, load) = (self.inbox.clone(), self.loads);
            slot.loading = Some(load);
            self.store.load_journal(slot.journal.path(), move |entries| drop(inbox.send(Msg::Loaded(id, load, entries))));
        }
        slot.waiting.push((client.clone(), wants, reply));
    }

    /// Session `id`'s journal is read back for `load`: the attaches waiting
    /// for it go on. A load from before the journal was unloaded again
    /// misses what was written since, and is dropped.
    pub fn on_loaded(&mut self, id: u64, load: u64, entries: Vec<Entry>) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.loading != Some(load) {
            return;
        }
        slot.loading = None;
        slot.journal.merge(entries);
        let waiting = std::mem::take(&mut slot.waiting);
        for (client, wants, reply) in waiting {
            let message = match wants {
                Wants::Attach(after) => self.sessions.get_mut(&id).expect("loaded session").attach(&client, after),
                Wants::Brief => Message::Brief { brief: self.sessions[&id].brief_for(&client) },
                Wants::ProjectEvidence { dispatcher, seq } =>
                    self.evidence_now(&client, dispatcher, id, seq).unwrap_or_else(|message| Message::Error { message }),
            };
            let _ = reply.send(message);
        }
        // Read back whole for those who waited; memory keeps the window.
        let slot = self.sessions.get_mut(&id).expect("loaded session");
        slot.journal.trim();
        slot.cool();
    }
}
