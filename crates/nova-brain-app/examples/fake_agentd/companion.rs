// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's voice companion (`Request::Companion`), as the service makes
//! it: one per chat, kept, out of the window's lists. Said to, it answers
//! at once in a sentence about its chat, as its instructions ask.

use crate::world::{session, World};
use nova_agent::{
    wire::{Item, Message, Role, State},
    Event, Provider,
};

impl World {
    /// Chat `of`'s companion, made on first ask.
    pub(crate) fn companion(&mut self, of: u64) -> Message {
        let Some(chat) = self.sessions.iter().find(|s| s.id == of && s.role == Role::Chat).cloned() else {
            return Message::Error { message: format!("session {of} is no chat") };
        };
        if let Some(c) = self.sessions.iter().find(|s| s.role == Role::Companion && s.parent == Some(of)) {
            return Message::Created { id: c.id };
        }
        let id = self.next_id;
        self.next_id += 1;
        let home = std::env::var("HOME").unwrap_or_else(|_| "/home/user".into());
        let mut s = session(id, Provider::CLAUDE, &home, Some("haiku"), &format!("Голос · {}", chat.title), State::Idle);
        s.role = Role::Companion;
        s.parent = Some(of);
        self.sessions.push(s);
        Message::Created { id }
    }

    /// `text` said to session `id`, if it is a companion: it answers about its chat.
    pub(crate) fn said_to_companion(&mut self, id: u64, text: &str) -> bool {
        let Some(chat) = self.sessions.iter().find(|s| s.id == id && s.role == Role::Companion).and_then(|s| s.parent) else { return false };
        let title = self.sessions.iter().find(|s| s.id == chat).map(|s| s.title.clone()).unwrap_or_default();
        self.push(id, Item::user(text), false);
        let answer = format!("Задача «{title}» сейчас ждёт вас: всё, что просили, сделано.\n");
        self.push(id, Item::Agent { event: Event::Text { id: "c".into(), delta: answer } }, false);
        self.push(id, Item::Agent { event: Event::TurnFinished { ok: true, error: None } }, false);
        true
    }
}
