// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session continued from a CLI's own ([`Request::Resume`]) shows what
//! was said there before: that session's file is read back into the
//! journal ([`nova_agent::history::past`], [`crate::journal::made`]).
//!
//! It is read on a thread of its own (a file of tens of megabytes) when the
//! session is continued, or when a window first opens one continued by an
//! older build. Meanwhile what the session journals (the user's message,
//! the agent's first steps) is held, and windows that attach wait as for a
//! journal read back; once the past is in, it is written as the journal's
//! start and what was held goes on after it, so the seqs stay in order.
//! A session whose file is gone or unreadable simply starts empty, as
//! before. Nothing runs once it is in, and nothing is read again.
//!
//! [`Request::Resume`]: nova_agent::wire::Request::Resume

use super::{Hub, Slot};
use crate::actor::Msg;
use nova_agent::{
    history::History,
    wire::{Entry, Item},
    Provider,
};
use std::sync::Arc;

/// Reads a CLI's session back as items: the user's sessions, or a test's.
pub type Reader = Arc<dyn Fn(Provider, &str) -> Option<Vec<(i64, Item)>> + Send + Sync>;

/// The user's CLI sessions ([`History::of_user`]).
pub fn of_user() -> Reader {
    Arc::new(|provider, id| History::of_user().transcript(provider, id))
}

/// A slot's reading of its past.
#[derive(Default)]
pub(super) struct Past {
    /// Read once per run of the service: a file that held nothing is not
    /// read again at every attach.
    tried: bool,
    /// While it is read: what the session journaled meanwhile, and when.
    held: Option<Vec<(Item, i64)>>,
}

impl Past {
    /// Hold `item` while the past is read; given back when nothing is.
    pub(super) fn hold(&mut self, item: Item, at: i64) -> Option<Item> {
        match &mut self.held {
            Some(held) => {
                held.push((item, at));
                None
            }
            None => Some(item),
        }
    }

    pub(super) fn reading(&self) -> bool {
        self.held.is_some()
    }
}

impl Hub {
    /// Start reading session `id`'s past if it continues a CLI's session
    /// and has journaled nothing yet.
    pub(super) fn read_past(&mut self, id: u64) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let Some(session) = slot.info.agent_session.clone() else { return };
        if slot.past.tried || slot.loading.is_some() || slot.journal.last_seq() > 0 {
            return;
        }
        slot.past.tried = true;
        self.loads += 1;
        let (load, provider, inbox, reader) = (self.loads, slot.info.provider, self.inbox.clone(), self.past_reader.clone());
        slot.loading = Some(load);
        slot.past.held = Some(Vec::new());
        let spawned = std::thread::Builder::new().name("nova-agentd-past".into()).spawn(move || {
            let started = std::time::Instant::now();
            let items = reader(provider, &session).unwrap_or_default();
            let (entries, lines) = crate::journal::made(items);
            tracing::info!(id, entries = entries.len(), took = ?started.elapsed(), "past of a continued session read");
            let _ = inbox.send(Msg::Past(id, load, entries, lines));
        });
        if let Err(err) = spawned {
            tracing::warn!(id, %err, "cannot read the past of a continued session");
            self.on_past(id, load, Vec::new(), String::new());
        }
    }

    /// Session `id`'s past is read for `load`: written as the journal's
    /// start, the windows that waited get it, and what was held goes on.
    pub fn on_past(&mut self, id: u64, load: u64, entries: Vec<Entry>, lines: String) {
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        if slot.loading != Some(load) {
            return;
        }
        if !entries.is_empty() {
            self.store.write_journal(slot.journal.path(), lines);
        }
        // The past first, what was held after it; then the windows that
        // waited get both (the journal is whole now: nothing more to read).
        slot.journal.merge(entries);
        for (item, at) in slot.past.held.take().unwrap_or_default() {
            slot.record_at(item, at);
        }
        self.on_loaded(id, load, Vec::new());
    }
}

impl Slot {
    /// The past is being read: windows wait for it.
    pub(super) fn reading_past(&self) -> bool {
        self.past.reading()
    }
}

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Message, Request},
        Event,
    };
    use std::sync::Arc;

    fn said(entries: &[nova_agent::wire::Entry]) -> Vec<(u64, String)> {
        entries
            .iter()
            .map(|e| match &e.item {
                Item::User { text, .. } => (e.seq, text.clone()),
                Item::Agent { event: Event::Text { delta, .. } } => (e.seq, delta.clone()),
                other => (e.seq, serde_json::to_value(other).unwrap()["type"].to_string()),
            })
            .collect()
    }

    #[test]
    fn a_continued_session_starts_with_its_past_and_goes_on_after_it() {
        let mut w = World::new(scratch());
        w.hub.past_reader = Arc::new(|_, id| (id == "abc").then(|| vec![(1, Item::user("Почини вход")), (2, Item::Agent { event: Event::Text { id: "m".into(), delta: "Починил".into() } })]));
        let id = w.create();
        assert_eq!(w.ask(Request::Resume { id, session: "abc".into(), title: "Вход".into(), read_only: false }), Message::Ok);
        // Said before the past is in: held, then after it.
        w.ask(Request::say(id, "дальше"));
        let Message::Attached { last_seq, .. } = w.ask(Request::Attach { id, after: 0 }) else { panic!() };
        assert_eq!(last_seq, 3);
        let journal = w.hub.store.reload(id);
        assert_eq!(said(journal.entries()), [(1, "Почини вход".into()), (2, "Починил".into()), (3, "дальше".into())]);
        assert_eq!(w.fakes.lock().unwrap().said, ["дальше"], "the agent got the message at once");
    }

    #[test]
    fn a_session_continued_before_opens_with_its_past_once_and_a_missing_file_is_no_error() {
        let dir = scratch();
        let mut w = World::new(dir.clone());
        w.hub.past_reader = Arc::new(|_, _| None);
        let id = w.create();
        assert_eq!(w.ask(Request::Resume { id, session: "gone".into(), title: "Старая".into(), read_only: false }), Message::Ok);
        let Message::Attached { last_seq, .. } = w.ask(Request::Attach { id, after: 0 }) else { panic!() };
        assert_eq!(last_seq, 0, "nothing to read: an empty chat, as before");
        // A later service (an older build continued it, the file is there now).
        w.hub.store.sync();
        drop(w);
        let mut w = World::new(dir);
        w.hub.past_reader = Arc::new(|_, _| Some(vec![(1, Item::user("было"))]));
        let Message::Attached { last_seq, .. } = w.ask(Request::Attach { id, after: 0 }) else { panic!() };
        assert_eq!(last_seq, 1, "the past");
        w.hub.past_reader = Arc::new(|_, _| panic!("read twice"));
        w.ask(Request::Detach { id });
        assert!(matches!(w.ask(Request::Attach { id, after: 0 }), Message::Attached { last_seq: 1, .. }));
    }
}
