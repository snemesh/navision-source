// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A resumed thread hears what changed in its instructions ([`crate::renew`], #1800): Codex 0.164 takes
//! `developerInstructions` on `thread/start` alone — on `thread/resume` it keeps the thread's first ones and
//! records nothing of the new (tried 16.11: a thread begun with codeword A still says A after a resume with B).
//! `thread/inject_items` puts a `developer` message into the thread's history (seen by the model, kept in its
//! rollout over later resumes): the change goes there once, before the first turn of this launch, so the rules keep
//! a developer's standing. What was said meanwhile waits for its answer; a refusal leaves the thread on its old
//! instructions, says so, and the next launch tries again (no [`Event::Instructed`], the service keeps its old record).

use super::{str_of, CodexProtocol};
use crate::{event::Event, Step};
use serde_json::{json, Value};

impl CodexProtocol {
    /// The resumed thread is open: ask Codex to take the change, if there is one to tell.
    pub(super) fn renew_request(&mut self) -> Option<String> {
        let text = self.renew.take()?;
        let thread = self.thread.clone()?;
        let item = json!({ "type": "message", "role": "developer", "content": [{ "type": "input_text", "text": text }] });
        let (id, line) = self.request("thread/inject_items", json!({ "threadId": thread, "items": [item] }));
        self.renew_req = Some(id);
        Some(line)
    }

    /// Whether messages wait for the change to be taken before they go.
    pub(super) fn renewing(&self) -> bool {
        self.renew_req.is_some()
    }

    /// The answer `msg` to request `id` if it is the change's: what waited goes now. False: another request's.
    pub(super) fn renew_answered(&mut self, id: Option<u64>, msg: &Value, step: &mut Step) -> bool {
        if id.is_none() || id != self.renew_req {
            return false;
        }
        self.renew_req = None;
        match msg.get("error") {
            None => {
                let thread = self.thread.clone().unwrap_or_default();
                step.events.extend(crate::renew::held(self.instructions.as_deref(), &thread).map(Event::Instructed));
            }
            Some(err) => {
                // The reason only: never the instructions themselves.
                let why = str_of(&err["message"]).to_string();
                tracing::warn!(%why, "codex: the resumed thread did not take its new instructions");
                step.events.push(Event::Error(crate::words::agents::not_renewed(&why)));
            }
        }
        self.send_waiting(step);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::CodexProtocol;
    use crate::{event::Event, renew::Held, Config, Protocol, Provider};
    use serde_json::{json, Value};

    /// The thread th-1 resumed, last told `held` (none: no record), its instructions now «Rule B».
    fn resumed(held: Option<&str>) -> (CodexProtocol, Vec<Value>) {
        let mut config = Config::new(Provider::CODEX, "/p");
        config.resume = Some("th-1".into());
        config.instructions = Some("Rule B".into());
        config.held = held.map(|text| Held { thread: "th-1".into(), text: text.into() });
        let mut p = CodexProtocol::new(&config);
        let hello: Value = serde_json::from_str(&p.hello()[0]).unwrap();
        let init = json!({ "jsonrpc": "2.0", "id": hello["id"], "result": {} });
        let mut sent: Vec<Value> = p.read(&init.to_string()).replies.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        // A message said while the thread opens waits for it.
        assert!(p.say("как дела?").is_empty());
        let thread = sent.iter().find(|m| m["method"] == "thread/resume").unwrap()["id"].as_u64().unwrap();
        let open = json!({ "jsonrpc": "2.0", "id": thread, "result": { "thread": { "id": "th-1" }, "model": "m", "cwd": "/p" } });
        let step = p.read(&open.to_string());
        assert!(matches!(&step.events[0], Event::Started { session, .. } if session == "th-1"));
        sent = step.replies.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        (p, sent)
    }

    #[test]
    fn a_resumed_thread_takes_the_change_as_a_developer_message_before_its_first_turn() {
        let (mut p, sent) = resumed(Some("Rule A"));
        assert_eq!(sent.len(), 1, "the change alone, the message waits: {sent:?}");
        assert_eq!(sent[0]["method"], "thread/inject_items");
        let item = &sent[0]["params"]["items"][0];
        assert_eq!((item["role"].as_str(), sent[0]["params"]["threadId"].as_str()), (Some("developer"), Some("th-1")));
        let text = item["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with("[NovaOS:") && text.ends_with("Rule B"), "{text}");
        // Said while Codex takes it: waits too.
        assert!(p.say("и ещё").is_empty());
        let id = sent[0]["id"].as_u64().unwrap();
        let step = p.read(&json!({ "jsonrpc": "2.0", "id": id, "result": {} }).to_string());
        assert_eq!(step.events, vec![Event::Instructed(Held { thread: "th-1".into(), text: "Rule B".into() })]);
        let turns: Vec<Value> = step.replies.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(turns.iter().map(|t| t["method"].as_str().unwrap()).collect::<Vec<_>>(), ["turn/start", "turn/start"]);
        assert_eq!(turns[0]["params"]["input"][0]["text"], "как дела?", "the user's words stay theirs");
    }

    #[test]
    fn a_new_thread_holds_its_instructions_whole_as_it_begins() {
        let mut config = Config::new(Provider::CODEX, "/p");
        config.instructions = Some("Rule B".into());
        let mut p = CodexProtocol::new(&config);
        let hello: Value = serde_json::from_str(&p.hello()[0]).unwrap();
        let sent = p.read(&json!({ "jsonrpc": "2.0", "id": hello["id"], "result": {} }).to_string()).replies;
        let start: Value = sent.iter().map(|l| serde_json::from_str::<Value>(l).unwrap()).find(|m| m["method"] == "thread/start").unwrap();
        assert_eq!((start["method"].as_str(), start["params"]["developerInstructions"].as_str()), (Some("thread/start"), Some("Rule B")));
        let open = json!({ "jsonrpc": "2.0", "id": start["id"], "result": { "thread": { "id": "th-9" }, "model": "m", "cwd": "/p" } });
        let events = p.read(&open.to_string()).events;
        assert_eq!(events[1], Event::Instructed(Held { thread: "th-9".into(), text: "Rule B".into() }));
    }

    #[test]
    fn nothing_changed_nothing_injected() {
        let (_, sent) = resumed(Some("Rule B"));
        assert_eq!(sent.iter().map(|t| t["method"].as_str().unwrap()).collect::<Vec<_>>(), ["turn/start"]);
    }

    #[test]
    fn a_refused_change_is_said_and_the_messages_go_on() {
        let (mut p, sent) = resumed(None);
        let id = sent[0]["id"].as_u64().unwrap();
        let step = p.read(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32600, "message": "nope" } }).to_string());
        assert!(matches!(&step.events[..], [Event::Error(e)] if e.contains("nope")), "{:?}", step.events);
        assert_eq!(step.replies.len(), 1, "the message goes on the old instructions");
    }
}
