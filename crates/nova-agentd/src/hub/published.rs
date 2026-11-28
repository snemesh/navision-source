// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Chats shown in Claude's own apps too ([`nova_agent::publish`]): a Claude
//! chat or task is published with Remote Control when its CLI starts, and
//! the user sees and drives the same session from Claude Desktop's Code tab
//! (claude.ai/code, the phone) under the account the CLI is signed in with.
//!
//! One writer, two windows: the CLI NovaOS started is the only process of
//! the session. What the app sends is a turn that CLI runs; NovaOS journals
//! the message as the user's ([`Event::Bridged`]) and the turn as any other.
//! A card answered there is withdrawn here ([`Event::Withdrawn`]). The
//! entry's id is kept ([`SessionInfo::remote`]), so every start of the chat
//! comes back to the same entry: no second entry after a sleep, a restart
//! of the service or a crash. Codex, the user's own servers, side questions
//! and the dispatchers are not published.
//!
//! While «Задачи на других устройствах» is on, a published chat's CLI keeps running
//! ([`super::remote_keep`]): the app reaches the session only through it.
//! Off, nothing is published from the next start.

use super::Hub;
use nova_agent::{
    publish::Publish,
    wire::{Item, Role, SessionInfo},
    Config, Event, Provider,
};
use std::time::Instant;

/// Whether a session of `info` is published: a Claude chat or task on the
/// subscription (no server of the user's) of this computer. One over SSH
/// runs on the other computer's login, which no subscription here names.
pub(super) fn publishes(info: &SessionInfo) -> bool {
    info.provider == Provider::CLAUDE && info.role == Role::Chat && info.profile.is_none() && !info.past_only && !info.cwd.starts_with("ssh://")
}

/// Whether the app can reach it while its agent runs: published, and
/// still where it was (not switched to Codex or a server since).
pub(super) fn reachable(info: &SessionInfo) -> bool {
    publishes(info) && info.remote.is_some()
}

/// Ask its CLI to publish it, back at the chat's entry: one entry per chat,
/// whatever CLI session it goes on in (a lost one goes on in a new one,
/// [`super::lost`]), but never an entry of another subscription. The
/// protocol leaves out what has no claude.ai login or no tools (side
/// questions, looks).
pub(super) fn configure(info: &SessionInfo, on: bool, config: &mut Config) {
    if on && publishes(info) && config.endpoint.is_none() {
        let entry = info.remote.as_ref().filter(|l| l.account == info.account);
        config.publish = Some(Publish::at(&name(info), entry));
    }
}

/// The name it has in the app: its title; none until it has one (Remote
/// Control then names the entry from the conversation).
fn name(info: &SessionInfo) -> String {
    info.title.trim().to_string()
}

impl Hub {
    /// What publishing tells of session `id`'s agent of `generation`:
    /// taken here, not journaled as the agent's own. False for any other event.
    pub(super) fn published(&mut self, id: u64, generation: u32, event: &Event, now: Instant) -> bool {
        if !matches!(event, Event::Published(_) | Event::Bridged { .. } | Event::Withdrawn { .. } | Event::RemoteDown(_)) {
            return false;
        }
        if let Event::RemoteDown(down) = event {
            if self.sessions.get(&id).is_some_and(|s| s.generation == generation && s.agent.is_some()) {
                self.remote_down(id, *down);
            }
            return true;
        }
        let Some(slot) = self.sessions.get_mut(&id).filter(|s| s.generation == generation && s.agent.is_some()) else { return true };
        slot.quiet_since = now;
        match event {
            Event::Published(link) => {
                // Made under the login its CLI started on.
                let account = slot.heard_on().map_or(slot.info.account, |(_, account)| account);
                let link = nova_agent::publish::Link { account, ..link.clone() };
                if slot.info.remote.as_ref() != Some(&link) {
                    tracing::info!(id, bridge = %link.bridge, "the chat is published in Claude's apps");
                    slot.info.remote = Some(link);
                    self.store.save(&slot.info, false);
                }
            }
            // The user's words, written there; another Claude session's, marked as its.
            Event::Bridged { text, peer: false } => slot.record(Item::user(text.clone())),
            Event::Bridged { text, peer: true } => slot.record(Item::said_by(PEER, nova_agent::publish::peer_words(text))),
            Event::Withdrawn { approval } if slot.pending.contains(approval) => {
                slot.record(Item::Agent { event: event.clone() });
                self.unpended(id, approval, now);
            }
            _ => {}
        }
        if matches!(event, Event::Published(_)) {
            self.remote_up(id);
        }
        self.tell_watchers();
        true
    }
}

use nova_agent::publish::PEER;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::{approval, World};
    use crate::journal::tests::scratch;
    use nova_agent::{
        publish::Link,
        wire::{Message, Request, State},
    };

    fn link() -> Link {
        Link { bridge: "cse_1".into(), url: "https://claude.ai/code/session_1".into(), account: None }
    }

    #[test]
    fn a_claude_chat_is_published_and_comes_back_to_its_entry() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "собери"));
        w.agent(Event::Started { session: "s1".into(), model: "m".into(), cwd: "/".into() });
        let first = w.fakes.lock().unwrap().configs.last().unwrap().publish.clone().expect("published");
        assert_eq!(first.reattach, None);
        w.agent(Event::Published(link()));
        assert_eq!(w.hub.sessions[&id].info.remote, Some(link()), "kept");
        assert!(!w.seen().iter().any(|e| matches!(&e.item, Item::Agent { event: Event::Published(_) })), "not journaled");
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        w.agent(Event::Exited { code: Some(0) });
        w.ask(Request::say(id, "ещё"));
        let again = w.fakes.lock().unwrap().configs.last().unwrap().publish.clone().unwrap();
        assert_eq!(again.reattach.as_deref(), Some("cse_1"), "the same entry, not a second one");
    }

    #[test]
    fn codex_and_the_users_servers_are_not_published() {
        let mut info: SessionInfo = serde_json::from_value(serde_json::json!({ "id": 7, "provider": "codex", "cwd": "/", "state": "asleep" })).unwrap();
        let mut config = Config::new(info.provider, "/");
        configure(&info, true, &mut config);
        assert_eq!(config.publish, None, "Codex");
        info.provider = Provider::CLAUDE;
        info.profile = Some("local".into());
        configure(&info, true, &mut config);
        assert_eq!(config.publish, None, "a server of the user's");
        info.profile = None;
        info.role = Role::Dispatcher;
        configure(&info, true, &mut config);
        assert_eq!(config.publish, None, "a dispatcher");
        info.role = Role::Chat;
        configure(&info, true, &mut config);
        assert_eq!(config.publish.as_ref().map(|p| p.name.as_str()), Some(""), "no title yet: Remote Control names it");
        let mut off = Config::new(info.provider, "/");
        configure(&info, false, &mut off);
        assert_eq!(off.publish, None, "«Задачи на других устройствах» off");
        info.remote = Some(link());
        configure(&info, true, &mut config);
        assert_eq!(config.publish.as_ref().unwrap().reattach.as_deref(), Some("cse_1"), "the chat's entry");
        // Moved to another subscription: an entry of its own there.
        info.account = Some(1);
        configure(&info, true, &mut config);
        assert_eq!(config.publish.as_ref().unwrap().reattach, None, "never another account's entry");
        info.account = None;
        info.cwd = "ssh://mac/~/p".into();
        let mut config = Config::new(info.provider, "/");
        configure(&info, true, &mut config);
        assert_eq!(config.publish, None, "over SSH: the other computer's login");
    }

    #[test]
    fn a_message_written_in_the_app_is_the_users_and_its_turn_runs_here() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "начни"));
        w.agent(Event::TurnStarted);
        w.agent(Event::TurnFinished { ok: true, error: None });
        assert_eq!(w.hub.sessions[&id].info.state, State::Idle);
        w.seen();
        // Written in Claude Desktop: the CLI runs it as a turn of its own.
        w.agent(Event::TurnStarted);
        w.agent(Event::Bridged { text: "что с тестами?".into(), peer: false });
        w.agent(Event::Text { id: "a".into(), delta: "Зелёные.".into() });
        w.agent(Event::TurnFinished { ok: true, error: None });
        let seen = w.seen();
        assert!(seen.iter().any(|e| e.item == Item::user("что с тестами?")), "{seen:?}");
        assert_eq!(w.hub.sessions[&id].info.state, State::Idle);
        assert_eq!(w.fakes.lock().unwrap().said, ["начни"], "nothing was said to the agent for it");
    }

    #[test]
    fn a_card_answered_in_the_app_waits_no_more() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        w.ask(Request::say(id, "удали старое"));
        w.agent(approval("r1"));
        assert_eq!(w.hub.sessions[&id].info.state, State::Waiting);
        w.agent(Event::Withdrawn { approval: "r1".into() });
        assert_eq!(w.hub.sessions[&id].info.state, State::Working, "back to work");
        assert!(w.seen().iter().any(|e| e.item == Item::Agent { event: Event::Withdrawn { approval: "r1".into() } }));
        assert!(matches!(w.ask(Request::Answer { id, approval: "r1".into(), decision: nova_agent::Decision::Allow }), Message::Error { .. }), "answered once");
    }
}
