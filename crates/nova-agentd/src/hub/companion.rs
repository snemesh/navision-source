// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's voice companion ([`Role::Companion`]): the user, talking by
//! voice in a chat's window, talks with it about that chat alone. It is a
//! session of its own, one per chat, made on first use and kept with the
//! chat (closed with it: it is the chat's by [`SessionInfo::parent`]). It
//! runs the voice's agent, like the dispatcher, with eyes only; its hands
//! are the tasks' tools (`nova-subtasks`) by the tasks' door, which lets it
//! look at, tell, stop and answer that one chat and nothing else
//! ([`super::task_door`]). The chat's news — its turn over, a question —
//! goes to it as the dispatcher's tasks' news goes to the dispatcher, but
//! only while someone listens to it (the window talking through it).
//!
//! [`SessionInfo::parent`]: nova_agent::wire::SessionInfo::parent

use super::{no_session, Hub};
use nova_agent::{
    role_agents::AgentRole,
    wire::{Role, State},
    Autonomy,
};

impl Hub {
    /// The voice companion of chat `of`, made now if it has none.
    pub(super) fn companion(&mut self, of: u64) -> Result<u64, String> {
        let chat = self.sessions.get(&of).ok_or_else(|| no_session(of))?;
        // A dispatcher's voice is its secretary ([`super::secretary`]).
        if chat.info.role == Role::Dispatcher {
            return self.secretary(of);
        }
        if chat.info.role != Role::Chat {
            return Err(format!("session {of} is no chat: the dispatcher is talked to itself"));
        }
        let title = chat.info.title.clone();
        if let Some(id) = self.companion_of(of) {
            // Where «Роли» run the voice now ([`super::voice_down`]).
            self.voice_follows_role(id);
            return Ok(id);
        }
        // Like the dispatcher: in the agents' home, on the voice's agent of «Роли».
        let home = Some(nova_paths::xdg::agents_home()).filter(|h| h.is_dir()).map_or_else(|| "/".into(), |h| h.to_string_lossy().into_owned());
        let voice = (self.models)().agents.voice.map(|r| r.agent.provider);
        let place = self.place(Some(AgentRole::Voice), voice.unwrap_or_default(), None, None);
        let id = self.create_at(place, &home, Autonomy::Ask, Role::Companion, Some(of))?;

        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.info.title = crate::words::tasks::companion(&title);
            self.store.save(&slot.info, false);
        }
        Ok(id)
    }

    /// Chat `of`'s voice companion, if it has one.
    pub(super) fn companion_of(&self, of: u64) -> Option<u64> {
        self.sessions.values().find(|s| s.info.role == Role::Companion && s.info.parent == Some(of)).map(|s| s.info.id)
    }

    /// Chat `id`'s news for its companion, while someone listens to it: its
    /// turn is over, or it waits for an answer.
    pub(super) fn tell_companion(&mut self, id: u64) {
        let Some(chat) = self.sessions.get(&id).filter(|s| s.info.role == Role::Chat) else { return };
        if !matches!(chat.info.state, State::Idle | State::Asleep | State::Waiting) {
            return;
        }
        let line = chat.update_line();
        let Some(c) = self.companion_of(id).and_then(|c| self.sessions.get_mut(&c)) else { return };
        if !c.subscribers.is_empty() {
            c.updates.note(id, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{hub::world::World, journal::tests::scratch};
    use nova_agent::wire::{Message, Request, Role};

    #[test]
    fn one_companion_per_chat_kept_and_closed_with_it() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let Message::Created { id } = w.ask(Request::Companion { of: chat }) else { panic!() };
        let Message::Created { id: again } = w.ask(Request::Companion { of: chat }) else { panic!() };
        assert_eq!(id, again, "made on first use, then the same");
        let info = w.hub.sessions.get(&id).unwrap().info.clone();
        assert_eq!((info.role, info.parent), (Role::Companion, Some(chat)));
        let other = w.create();
        let Message::Created { id: theirs } = w.ask(Request::Companion { of: other }) else { panic!() };
        assert_ne!(theirs, id, "each chat its own");
        assert!(matches!(w.ask(Request::Companion { of: id }), Message::Error { .. }), "a companion has none");
        assert!(matches!(w.ask(Request::Companion { of: 999 }), Message::Error { .. }));
        w.ask(Request::Close { id: chat });
        assert!(!w.hub.sessions.contains_key(&id), "closed with its chat");
    }

    #[test]
    fn the_chats_news_while_someone_listens() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let Message::Created { id } = w.ask(Request::Companion { of: chat }) else { panic!() };
        w.hub.tell_companion(chat);
        assert!(w.hub.sessions[&id].updates.is_empty(), "nobody listens: nothing to tell");
        w.ask(Request::Attach { id, after: 0 });
        w.hub.tell_companion(chat);
        assert!(!w.hub.sessions[&id].updates.is_empty(), "the window talks through it: it hears the chat");
    }

    /// The companion's parent is its chat, but it is no subtask: its turn
    /// over or what the user said to it is not the chat's news. Told as a
    /// task's, the chat answered it, its answer went back to the companion
    /// as the chat's news, and the two talked to each other for ever. The
    /// chat's news still reaches the companion: the voice's updates.
    #[test]
    fn the_companion_does_not_wake_its_chat() {
        let mut w = World::new(scratch());
        let chat = w.create();
        let Message::Created { id } = w.ask(Request::Companion { of: chat }) else { panic!() };
        w.ask(Request::Attach { id, after: 0 });
        w.hub.tell_parent(chat, id, "Задача 229 «Голос · чат»: закончила, ответ: «Ждём.»".into());
        w.hub.tell_parent_said(chat, id, "Задача 229: человек сам написал ей: «Какие новости?»".into());
        assert!(w.hub.sessions[&chat].updates.is_empty(), "the chat hears nothing of its voice");
        w.hub.tell_companion(chat);
        assert!(!w.hub.sessions[&id].updates.is_empty(), "the voice still hears the chat");
        let task = w.create();
        w.hub.sessions.get_mut(&task).unwrap().info.parent = Some(chat);
        w.hub.tell_parent(chat, task, "Задача: закончила".into());
        assert!(!w.hub.sessions[&chat].updates.is_empty(), "a real subtask still tells its chat");
    }
}
