// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A voice talk shown in the chat it is about (`docs/system-brain/secretary.md`, «Разговор в ленте»): what the person
//! says to a session's voice — a dispatcher's secretary ([`SessionInfo::voice_of`]), a chat's voice companion (its
//! `parent`) — and each message the voice answers are recorded in that session's journal as [`Item::Voice`], where the
//! person reads the talk among the rest of the chat, as when they talked with the agent itself. Its own seq there keeps
//! what a window hangs on entries (appearing, reactions, cards) whole, and the talk stays after it ends, for a window
//! opened later and for the phone. The session's agent is never told these entries: what the voice passes on reaches
//! it as the person's word marked `relayed` ([`Hub::relayed_by_voice`]).
//!
//! [`SessionInfo::voice_of`]: nova_agent::wire::SessionInfo::voice_of

use super::Hub;
use nova_agent::{
    wire::{is_silent, Entry, Item, Role},
    Event,
};

/// What a voice's journal took that its chat is to show, gathered by [`super::Slot::tell`] as it is written.
#[derive(Debug, Default)]
pub(super) struct Feed {
    /// The voice's message so far: shown once whole, one entry, not a piece per word.
    answer: String,
    /// Entries for the chat, in order.
    out: Vec<Item>,
}

impl Feed {
    /// The voice's journal took `entries` (what its watchers are sent: new entries and pieces of the one growing).
    pub(super) fn heard(&mut self, entries: &[Entry]) {
        for e in entries {
            match &e.item {
                Item::Agent { event: Event::Text { delta, .. } } => self.answer.push_str(delta),
                // What comes beside its message without ending it (`journal::entries::rides_text`).
                Item::Agent { event: Event::Thinking { .. } | Event::Checkpoint { .. } | Event::Limits(_) | Event::Sub { .. } | Event::Job(_) } => {}
                Item::Agent { .. } => self.answered(),
                Item::User { text, source: None, .. } => {
                    self.answered();
                    self.out.push(Item::Voice { text: text.clone(), answer: false });
                }
                // Heard near the microphone, said to someone else: the chat shows it as such, as when it was the agent's.
                Item::Aside { text, delivery } => {
                    self.answered();
                    self.out.push(Item::Aside { text: text.clone(), delivery: delivery.clone() });
                }
                _ => {}
            }
        }
    }

    /// The voice's message is over: one entry, unless it said nothing or kept silent.
    fn answered(&mut self) {
        let said = std::mem::take(&mut self.answer);
        let said = said.trim();
        if !said.is_empty() && !is_silent(said) {
            self.out.push(Item::Voice { text: said.to_string(), answer: true });
        }
    }

    fn take(&mut self) -> Vec<Item> {
        std::mem::take(&mut self.out)
    }
}

impl Hub {
    /// Every voice's talk gathered since, recorded in the journal of the chat it is about.
    pub(super) fn voice_feed(&mut self) {
        let mut feeds = Vec::new();
        for slot in self.sessions.values_mut().filter(|s| s.info.role == Role::Companion) {
            let items = slot.feed.take();
            if let Some(of) = slot.info.voice_of.or(slot.info.parent).filter(|_| !items.is_empty()) {
                feeds.push((of, items));
            }
        }
        for (of, items) in feeds {
            let Some(slot) = self.sessions.get_mut(&of) else { continue };
            for item in items {
                slot.record(item);
            }
        }
    }

    /// Whether session `me` is the voice of session `of` (its secretary or its chat's voice): what it says to it is the
    /// person's word passed on, marked `relayed`.
    pub(super) fn relayed_by_voice(&self, me: u64, of: u64) -> bool {
        self.sessions.get(&me).is_some_and(|s| s.info.role == Role::Companion && s.info.voice_of.or(s.info.parent) == Some(of))
    }
}

#[cfg(test)]
mod tests {
    use super::Feed;
    use crate::{doors::Door, hub::world::World, journal::tests::scratch};
    use nova_agent::{
        wire::{Entry, Item, Message, Request},
        Autonomy, Event,
    };

    /// The pid of the secretary's agent, which its tools descend from.
    const VOICE_PID: u32 = 5151;

    fn talk(w: &World, id: u64) -> Vec<Item> {
        w.hub.sessions[&id].journal.seen().iter().filter(|e| matches!(e.item, Item::Voice { .. } | Item::User { .. })).map(|e| e.item.clone()).collect()
    }

    fn voice(text: &str, answer: bool) -> Item {
        Item::Voice { text: text.into(), answer }
    }

    /// The person's words to the secretary, its answer and what it passed on stand in the dispatcher's chat in order;
    /// what it passed on is marked, the person's words to the dispatcher itself are not.
    #[test]
    fn a_secretarys_talk_stands_in_its_dispatchers_chat() {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        let Message::Created { id: s } = w.ask(Request::Companion { of: d }) else { panic!() };
        w.ask(Request::Attach { id: s, after: 0 });
        w.fakes.lock().unwrap().pid = Some(VOICE_PID);
        assert_eq!(w.ask(Request::say(s, "Запусти бэкенд")), Message::Ok);
        w.fakes.lock().unwrap().pid = None;
        w.agent(Event::Text { id: "a".into(), delta: "Передаю ".into() });
        w.agent(Event::Text { id: "a".into(), delta: "Диспетчеру.".into() });
        assert_eq!(talk(&w, d), vec![voice("Запусти бэкенд", false)], "the answer goes once whole, not word by word");
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(talk(&w, d), vec![voice("Запусти бэкенд", false), voice("Передаю Диспетчеру.", true)]);
        // The secretary passes the person's word on by its door.
        let door = w.client.clone().behind(Door::Task).with_chain(vec![VOICE_PID + 1, VOICE_PID, 1]);
        assert_eq!(w.ask_as(&door, Request::say(d, "Человек просит запустить бэкенд.")), Message::Ok);
        let said = talk(&w, d);
        assert!(matches!(&said[2], Item::User { relayed: true, source: None, .. }), "{said:?}");
        // Typed in the dispatcher's own chat: the person's own word.
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.ask(Request::say(d, "И тесты")), Message::Ok);
        assert!(matches!(talk(&w, d).last(), Some(Item::User { relayed: false, .. })));
        assert!(talk(&w, s).iter().all(|i| !matches!(i, Item::Voice { .. })), "the voice's own journal keeps its talk as it was");
    }

    fn entry(seq: u64, item: Item) -> Entry {
        Entry { seq, at: 0, item }
    }

    #[test]
    fn a_message_ends_at_the_voices_next_step_and_silence_is_no_answer() {
        let mut f = Feed::default();
        let text = |d: &str| Item::Agent { event: Event::Text { id: "m".into(), delta: d.into() } };
        let tool = Item::Agent { event: Event::ToolStarted { id: "t".into(), tool: nova_agent::Tool::Other { name: "tasks".into(), input: serde_json::json!({}) } } };
        f.heard(&[entry(1, Item::user("Как тесты?")), entry(2, text("Сейчас гляну.")), entry(3, tool)]);
        f.heard(&[entry(4, Item::Agent { event: Event::Thinking { id: "k".into(), delta: "…".into() } }), entry(5, text("Идут, 3 из 5."))]);
        f.heard(&[entry(6, Item::Agent { event: Event::TurnFinished { ok: true, error: None } })]);
        f.heard(&[entry(7, Item::user("Это не вам")), entry(8, text(nova_agent::wire::SILENT)), entry(9, Item::Agent { event: Event::TurnFinished { ok: true, error: None } })]);
        assert_eq!(
            f.take(),
            vec![voice("Как тесты?", false), voice("Сейчас гляну.", true), voice("Идут, 3 из 5.", true), voice("Это не вам", false)]
        );
        f.heard(&[entry(10, Item::said_by(nova_agent::wire::UPDATES, "[обновления задач]\nЗадача 5: готово"))]);
        assert!(f.take().is_empty(), "news to the voice is not the person's talk");
    }
}
