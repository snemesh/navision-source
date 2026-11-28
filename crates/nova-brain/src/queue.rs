// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A message sent while the agent works ([`nova_agent::follow`]): steered
//! into the running turn or queued in the service, as Settings → Помощник
//! chose («Во время ответа»); Ctrl+Enter does the other one, as T3 Code's
//! composer (MIT, github.com/pingdotgg/t3code, `docs/user/composer.md`).
//! The queue is the service's ([`SessionInfo::queued`]): the window shows
//! it over the composer and edits it there — a queued message's text goes
//! into the composer, Enter keeps it in its place, Esc leaves it as it was,
//! and what was being typed before comes back either way — also when the
//! message went to the agent meanwhile (with what was typed into it after),
//! or another chat is shown: an edit is of its own chat's queue (#1139).
//!
//! [`SessionInfo::queued`]: nova_agent::wire::SessionInfo::queued

use crate::{io::Req, BrainApp, Draft};
pub use nova_agent::follow::{Follow, Queued};
use nova_agent::{follow::QueueAction, wire::Request};

/// The composer's side of it.
#[derive(Default)]
pub struct FollowUp {
    /// Settings chose the queue for a message sent while the agent works
    /// (else it steers, where the agent can).
    queue_first: bool,
    /// A queued message being edited in the composer.
    editing: Option<Edit>,
}

/// A queued message being edited.
struct Edit {
    /// The chat whose queue it is in.
    chat: u64,
    /// Its number there.
    n: u64,
    /// Its text as it was put into the composer.
    was: String,
    /// The draft typed before, to come back.
    before: Draft,
}

impl FollowUp {
    /// Settings → Помощник as read (`settings.json`'s text).
    pub fn read_settings(&mut self, settings: &str) {
        self.queue_first = nova_agent::roles::RoleModels::parse(settings).queue_follow;
    }

    /// The queued message being edited (of the shown chat: another chat
    /// shown ends the edit, [`BrainApp::drop_edit`]).
    pub fn editing(&self) -> Option<u64> {
        self.editing.as_ref().map(|e| e.n)
    }

    /// The chat and the number of the queued message being edited.
    fn edited(&self) -> Option<(u64, u64)> {
        self.editing.as_ref().map(|e| (e.chat, e.n))
    }
}

impl BrainApp {
    /// The shown chat's queued message being edited.
    pub fn editing_queued(&self) -> Option<u64> {
        self.composer.follow.edited().filter(|(chat, _)| Some(*chat) == self.current).map(|(_, n)| n)
    }

    /// The shown session's queue, oldest first, and whether it is held.
    pub fn queued(&self) -> (&[Queued], bool) {
        self.current_info().map_or((&[], false), |s| (s.queued.as_slice(), s.queue_held))
    }

    /// The shown chat's agent takes a message into its running turn.
    pub fn can_steer(&self) -> bool {
        self.current.is_some_and(|id| self.steers(id))
    }

    fn steers(&self, id: u64) -> bool {
        // A chat's voice companion is listed with the talk, not with the chats (#1721).
        self.sessions.iter().chain(&self.talk.companions).find(|s| s.id == id).and_then(|s| nova_agent::providers::get(s.provider)).is_some_and(|a| a.steers())
    }

    /// What a message sent now to the shown chat does while its agent
    /// works ([`Self::follow_in`]).
    pub fn follow(&self, opposite: bool) -> Follow {
        self.current.map_or(Follow::Direct, |id| self.follow_in(id, opposite))
    }

    /// What a message to session `id` does while its agent works: the
    /// setting's choice, or the other one (`opposite`, Ctrl+Enter); a steer
    /// the agent cannot take is queued. At rest it goes at once either way.
    pub(crate) fn follow_in(&self, id: u64, opposite: bool) -> Follow {
        match self.composer.follow.queue_first != opposite || !self.steers(id) {
            true => Follow::Queue,
            false => Follow::Steer,
        }
    }

    /// Send the draft the other way ([`Self::follow`]): Ctrl+Enter.
    pub fn send_opposite(&mut self) {
        self.send_following(true);
    }

    /// The draft as queued message `n`'s new text, when one of the shown
    /// chat's is edited: true when it was (the draft typed before comes back).
    pub(crate) fn save_edit(&mut self) -> bool {
        if self.editing_queued().is_none() {
            return false;
        }
        let Some(Edit { chat, n, before, .. }) = self.composer.follow.editing.take() else { return false };
        let text = std::mem::replace(&mut self.composer.draft, before).text().trim().to_string();
        let action = if text.is_empty() {
            QueueAction::Remove
        } else {
            let mentioned = self.mentioned(&text);
            QueueAction::Edit { text: text + &mentioned }
        };
        self.ask(Req::Plain(Request::Queued { id: chat, n, action }));
        true
    }

    /// ✎ on queued message `n` of the shown chat: its text into the composer.
    pub fn edit_queued(&mut self, n: u64) {
        let Some(chat) = self.current else { return };
        let Some(text) = self.queued().0.iter().find(|q| q.n == n).map(|q| nova_agent::said::words(&q.text).to_string()) else { return };
        let before = match self.composer.follow.editing.take() {
            Some(edit) => edit.before,
            None => std::mem::take(&mut self.composer.draft),
        };
        self.composer.draft = Draft::new(&text);
        self.composer.follow.editing = Some(Edit { chat, n, was: text, before });
    }

    /// Esc while editing: the queued message stays as it was. True when one
    /// was being edited.
    pub fn cancel_edit(&mut self) -> bool {
        let Some(edit) = self.composer.follow.editing.take() else { return false };
        self.composer.draft = edit.before;
        true
    }

    /// The edit ends with its message gone or its chat no longer shown:
    /// the draft typed before comes back, and what was typed into the edit
    /// (if anything) after it, to send or drop — nothing typed is lost.
    pub(crate) fn drop_edit(&mut self) {
        let Some(edit) = self.composer.follow.editing.take() else { return };
        let typed = self.composer.draft.text();
        let typed = typed.trim();
        self.composer.draft = match (edit.before.is_blank(), typed.is_empty() || typed == edit.was.trim()) {
            (_, true) => edit.before,
            (true, false) => Draft::new(typed),
            (false, false) => Draft::new(&format!("{}\n\n{typed}", edit.before.text().trim_end())),
        };
    }

    /// × on queued message `n`.
    pub fn remove_queued(&mut self, n: u64) {
        self.queued_do(n, QueueAction::Remove);
    }

    /// «Сейчас» on queued message `n`: into the running turn, or at once.
    pub fn queued_now(&mut self, n: u64) {
        self.queued_do(n, QueueAction::Now);
    }

    fn queued_do(&mut self, n: u64, action: QueueAction) {
        if self.editing_queued() == Some(n) {
            self.cancel_edit();
        }
        if let Some(id) = self.current {
            self.ask(Req::Plain(Request::Queued { id, n, action }));
        }
    }

    /// «Продолжить» over a held queue.
    pub fn resume_queue(&mut self) {
        if let Some(id) = self.current {
            self.ask(Req::Plain(Request::ResumeQueue { id }));
        }
    }

    /// The list changed: an edit whose message went or was removed (or
    /// whose chat closed) ends ([`Self::drop_edit`]).
    pub(crate) fn queue_changed(&mut self) {
        let Some((chat, n)) = self.composer.follow.edited() else { return };
        let there = self.sessions.iter().find(|s| s.id == chat).is_some_and(|s| s.queued.iter().any(|q| q.n == n));
        if !there || self.current != Some(chat) {
            self.drop_edit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> BrainApp {
        let mut a = crate::listing::tests::app();
        let chat = |id: u64, queued: &[(u64, &str)]| {
            let mut s: nova_agent::wire::SessionInfo = serde_json::from_value(serde_json::json!({ "id": id, "provider": "claude", "cwd": "/tmp", "state": "working" })).unwrap();
            s.queued = queued.iter().map(|(n, t)| Queued { delivery: None,
                n: *n, text: t.to_string(), attachments: vec![], aside: None, reaction: None }).collect();
            s
        };
        a.sessions = vec![chat(1, &[(1, "прогони тесты"), (2, "и clippy")]), chat(2, &[(1, "чужое")])];
        a.current = Some(1);
        a
    }

    #[test]
    fn an_edit_the_service_did_not_take_keeps_its_words() {
        // The message went before Enter reached the service (#2276): the
        // worker hands the edit's words back ([`crate::io`]) and says why.
        let mut a = app();
        a.composer.draft = Draft::new("мой черновик");
        a.edit_queued(1);
        a.composer.draft = Draft::new("прогони все тесты");
        a.send();
        assert_eq!(a.composer.draft.text(), "мой черновик");
        a.on_res(crate::io::Res::Unsent { text: "прогони все тесты".into(), attachments: vec![] });
        a.on_res(crate::io::Res::Failed("queued gone".into()));
        assert_eq!(a.composer.draft.text(), "прогони все тесты\nмой черновик", "both are there to send or drop");
    }

    #[test]
    fn the_draft_typed_before_comes_back_when_the_edited_message_went() {
        // #1139: it went to the agent while being edited.
        let mut a = app();
        a.composer.draft = Draft::new("мой черновик");
        a.edit_queued(1);
        assert_eq!(a.composer.draft.text(), "прогони тесты");
        a.sessions[0].queued.remove(0);
        a.queue_changed();
        assert_eq!((a.editing_queued(), a.composer.draft.text()), (None, "мой черновик"), "nothing typed into it: the draft as it was");
        // Edited, then gone: both stay, the draft first.
        a.edit_queued(2);
        a.composer.draft = Draft::new("и clippy без предупреждений");
        a.sessions[0].queued.clear();
        a.queue_changed();
        assert_eq!(a.composer.draft.text(), "мой черновик\n\nи clippy без предупреждений");
    }

    #[test]
    fn an_edit_belongs_to_its_chat() {
        // #1139: edited in chat 1, Enter in chat 2 changed chat 2's message 1.
        let mut a = app();
        a.composer.draft = Draft::new("мой черновик");
        a.edit_queued(1);
        a.select(2);
        assert_eq!((a.editing_queued(), a.composer.draft.text()), (None, "мой черновик"), "another chat shown: the edit ends");
        assert!(!a.save_edit(), "Enter sends, edits nothing");
        a.select(1);
        a.edit_queued(1);
        a.current = Some(2);
        assert_eq!(a.editing_queued(), None, "shown only over its own chat's queue");
    }

    #[test]
    fn the_setting_is_read_and_absent_means_steer() {
        let mut f = FollowUp::default();
        f.read_settings(r#"{"role_models":{"queue_follow":true}}"#);
        assert!(f.queue_first);
        f.read_settings("{}");
        assert!(!f.queue_first);
        assert_eq!(f.editing(), None);
    }
}
