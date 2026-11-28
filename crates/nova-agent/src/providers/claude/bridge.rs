// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code's Remote Control from the `-p` stream-json protocol
//! ([`crate::publish`]), as 2.1.319 does it (tried live 2026-11-14):
//!
//! - `{"subtype":"remote_control","enabled":true,"name":…,
//!   "keep_session_on_exit":true,"reattach_session_id":…}` publishes the
//!   session; the answer names `bridge_session_id` and `session_url`
//!   ([`Event::Published`]). A refusal (signed in with a key, Remote Control
//!   off by policy) is no error of the chat: it stays NovaOS's alone.
//! - A message written in the app is a `command_lifecycle` (`queued`, then
//!   `started`, then `completed`) of its `command_uuid`, and its echo is a
//!   `user` message with that `uuid` (`isReplay`; `isSynthetic` with
//!   `origin.kind: "peer"` when another Claude session sent it): the
//!   service tells it as said ([`Event::Bridged`]). Messages NovaOS writes
//!   have no lifecycle, so the echo of ours is never taken for the app's.
//! - `system`/`bridge_state` tells how the publishing goes; one that went
//!   down for good (`failed` but for `network`, `policy_disabled`) is
//!   [`Event::RemoteDown`] ([`crate::publish::Down`]).
//! - A permission request goes to the app too; answered there, the CLI
//!   withdraws it from us with a `control_cancel_request` of its id
//!   ([`Event::Withdrawn`]).

use super::protocol::text_of;
use crate::{event::Event, publish::{Link, Publish}};
use serde_json::{json, Value};
use std::collections::HashSet;

/// The id of our request to publish.
const REQUEST: &str = "nova-publish";

/// The most app messages remembered between their lifecycle and their
/// echo: a few come at most (the echo follows at once); a CLI that never
/// echoed would otherwise grow the set for the session's life.
const REMEMBERED: usize = 64;

#[derive(Default)]
pub(super) struct Bridge {
    /// What to publish as, when it is asked for.
    publish: Option<Publish>,
    /// Commands the app sent whose echo has not come yet.
    from_app: HashSet<String>,
    /// The turn running now is one the app asked for.
    theirs: bool,
}

impl Bridge {
    pub(super) fn new(publish: Option<Publish>) -> Self {
        Self { publish, from_app: HashSet::new(), theirs: false }
    }

    /// The request that publishes the session, sent right after `initialize`.
    pub(super) fn hello(&self) -> Option<String> {
        let p = self.publish.as_ref()?;
        let mut request = json!({ "subtype": "remote_control", "enabled": true, "keep_session_on_exit": true });
        // No name yet (a new chat is named after its first answer): Remote
        // Control names the entry from the conversation, as the app does.
        if !p.name.is_empty() {
            request["name"] = json!(p.name);
        }
        if let Some(entry) = &p.reattach {
            request["reattach_session_id"] = json!(entry);
        }
        Some(json!({ "type": "control_request", "request_id": REQUEST, "request": request }).to_string())
    }

    /// Whether the control response `id` answers our request.
    pub(super) fn ours(id: &str) -> bool {
        id == REQUEST
    }

    /// The answer to our request: where it went, nothing when it was refused.
    pub(super) fn answered(&self, response: &Value) -> Option<Event> {
        if response["subtype"].as_str() == Some("error") {
            tracing::info!(error = response["error"].as_str().unwrap_or(""), "claude: the session is not published");
            return None;
        }
        let r = &response["response"];
        let bridge = r["bridge_session_id"].as_str().filter(|b| !b.is_empty())?;
        Some(Event::Published(Link { bridge: bridge.into(), url: r["session_url"].as_str().unwrap_or("").into(), account: None }))
    }

    /// A `command_lifecycle` line: a message of the app's is on its way.
    pub(super) fn lifecycle(&mut self, msg: &Value) {
        let Some(uuid) = msg["command_uuid"].as_str() else { return };
        match msg["state"].as_str() {
            Some("queued" | "started") if self.from_app.len() < REMEMBERED => {
                self.from_app.insert(uuid.into());
            }
            Some("completed" | "cancelled" | "failed") => {
                self.from_app.remove(uuid);
            }
            _ => {}
        }
    }

    /// The echo `msg` of a user message: the app's, as said there.
    pub(super) fn echoed(&mut self, msg: &Value) -> Option<Event> {
        let uuid = msg["uuid"].as_str()?;
        if !self.from_app.remove(uuid) {
            // Ours begins a turn of ours; the CLI's own notes (an `origin`) begin none.
            if msg.get("origin").is_none() {
                self.theirs = false;
            }
            return None;
        }
        self.theirs = true;
        let peer = msg["isSynthetic"].as_bool() == Some(true) || msg["origin"]["kind"].as_str() == Some("peer");
        let text = text_of(&msg["message"]["content"]);
        Some(Event::Bridged { text, peer })
    }
}

impl Bridge {
    /// A turn ended (`result`): whether it was one the app asked for while
    /// `ours` messages of NovaOS wait behind it. The service then sees one
    /// turn that ends with ours: its end is not taken for the answer to a
    /// message of ours that has not run yet (its «Готово», a task's news,
    /// the next queued message).
    pub(super) fn merges_end(&mut self, ours: usize) -> bool {
        std::mem::take(&mut self.theirs) && ours > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_asks_to_publish_only_when_told_and_comes_back_to_its_entry() {
        assert_eq!(Bridge::new(None).hello(), None);
        let first: Value = serde_json::from_str(&Bridge::new(Some(Publish::at("Сборка", None))).hello().unwrap()).unwrap();
        assert_eq!(first["request"]["subtype"], "remote_control");
        assert_eq!((first["request"]["name"].as_str(), first["request"]["keep_session_on_exit"].as_bool()), (Some("Сборка"), Some(true)));
        assert!(first["request"].get("reattach_session_id").is_none());
        let nameless: Value = serde_json::from_str(&Bridge::new(Some(Publish::at("", None))).hello().unwrap()).unwrap();
        assert!(nameless["request"].get("name").is_none(), "named by Remote Control itself");
        let again = Publish { name: "Сборка".into(), reattach: Some("cse_1".into()) };
        let again: Value = serde_json::from_str(&Bridge::new(Some(again)).hello().unwrap()).unwrap();
        assert_eq!(again["request"]["reattach_session_id"], "cse_1");
        assert!(Bridge::ours(again["request_id"].as_str().unwrap()));
    }

    #[test]
    fn its_answer_says_where_and_a_refusal_is_quiet() {
        let b = Bridge::new(None);
        // As 2.1.319 answered (2026-11-14).
        let ok = json!({ "subtype": "success", "request_id": REQUEST, "response": {
            "session_url": "https://claude.ai/code/session_01F", "connect_url": "https://claude.ai/code?environment=",
            "environment_id": "", "bridge_epoch": 1, "bridge_session_id": "cse_01F" } });
        let url = "https://claude.ai/code/session_01F".into();
        assert_eq!(b.answered(&ok), Some(Event::Published(Link { bridge: "cse_01F".into(), url, account: None })));
        assert_eq!(b.answered(&json!({ "subtype": "error", "request_id": REQUEST, "error": "Remote Control is disabled" })), None);
    }

    #[test]
    fn only_the_apps_messages_are_told_as_said_there() {
        let mut b = Bridge::new(None);
        // Ours: no lifecycle before its echo.
        assert_eq!(b.echoed(&json!({ "type": "user", "uuid": "u0", "isReplay": true, "message": { "content": "наше" } })), None);
        b.lifecycle(&json!({ "type": "command_lifecycle", "command_uuid": "u1", "state": "queued" }));
        b.lifecycle(&json!({ "type": "command_lifecycle", "command_uuid": "u1", "state": "started" }));
        let echo = json!({ "type": "user", "uuid": "u1", "isReplay": true, "message": { "role": "user", "content": "проверь сборку" } });
        assert_eq!(b.echoed(&echo), Some(Event::Bridged { text: "проверь сборку".into(), peer: false }));
        assert_eq!(b.echoed(&echo), None, "told once");
        // Another Claude session's, as 2.1.319 echoes it.
        b.lifecycle(&json!({ "command_uuid": "u2", "state": "queued" }));
        let peer = json!({ "uuid": "u2", "isReplay": true, "isSynthetic": true, "origin": { "kind": "peer", "from": "unknown" },
            "message": { "content": [{ "type": "text", "text": "Another Claude session sent a message" }] } });
        assert!(matches!(b.echoed(&peer), Some(Event::Bridged { peer: true, .. })));
        // One whose echo never came is forgotten when it ends.
        b.lifecycle(&json!({ "command_uuid": "u3", "state": "queued" }));
        b.lifecycle(&json!({ "command_uuid": "u3", "state": "completed" }));
        assert!(b.from_app.is_empty());
    }

    #[test]
    fn a_cli_that_never_echoes_does_not_grow_the_set() {
        let mut b = Bridge::new(None);
        for i in 0..(REMEMBERED * 3) {
            b.lifecycle(&json!({ "command_uuid": format!("u{i}"), "state": "queued" }));
        }
        assert_eq!(b.from_app.len(), REMEMBERED);
    }
}
