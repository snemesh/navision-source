// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The end-to-end check of the writer's owed writes ([`crate::journal`]) as
//! a chat lives them: a disk that refused, then took writes again, and the
//! journal unloaded and read back meanwhile (#1128). The hub's own part of
//! a refused disk — the chat saying so — is [`super::disk`].

#[cfg(test)]
mod tests {
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::wire::{Item, Request};
    use std::fs;

    /// #1128 as the chat lives it: refused, the disk well again, the journal
    /// unloaded and read back — every message is there.
    #[test]
    fn a_chat_said_while_the_disk_refused_is_whole_when_read_back() {
        let mut w = World::new(scratch());
        let id = w.create();
        let journal = w.hub.store.dir().join(format!("{id}.jsonl"));
        fs::create_dir_all(&journal).unwrap();
        w.ask(Request::say(id, "сохрани меня"));
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        // The disk refused it before it is well again.
        w.hub.store.sync();
        fs::remove_dir(&journal).unwrap();
        w.ask(Request::say(id, "второе"));
        w.agent(nova_agent::Event::TurnFinished { ok: true, error: None });
        w.later(crate::hub::agents::IDLE_SLEEP);
        w.hub.store.sync();
        assert!(!w.hub.sessions[&id].journal.is_loaded(), "unloaded");
        w.ask(Request::Attach { id, after: 0 });
        let said: Vec<Item> = w.seen().into_iter().map(|e| e.item).filter(|i| matches!(i, Item::User { .. })).collect();
        assert_eq!(said, [Item::user("сохрани меня"), Item::user("второе")]);
    }
}
