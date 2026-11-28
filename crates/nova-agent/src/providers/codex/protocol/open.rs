// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How a Codex thread opens — `initialize`, then `thread/start` or
//! `thread/resume` — and what a refusal of either does, as the opening
//! contract says ([`crate::providers::opening`]): a thread to resume that
//! Codex no longer has is [`Event::Lost`]; any other refusal ends the
//! messages waiting for the thread as failed turns, and the next message
//! asks again from where it failed; «Стоп» ends what waits.
//!
//! Codex writes a thread's rollout only with its first message
//! (`deferred_creation` in `codex-rs/rollout`): a thread `thread/start`
//! gave that never had a turn is gone after Codex restarts, and resuming
//! it says «no rollout found for thread id …» (-32600). An archived one
//! says «session … is archived» (0.164 looks in `archived_sessions` and
//! refuses it there).

use super::{str_of, CodexProtocol};
use crate::{
    event::Event,
    providers::opening::{self, Again},
    Protocol, Step,
};
use serde_json::{json, Value};
use std::collections::HashSet;

/// How Codex 0.164 begins refusing a thread it has no rollout of, or one
/// the user archived (`thread_processor.rs`, `thread_store_resume_read_error`).
const LOST: [&str; 3] = ["no rollout found", "thread not found", "is archived"];

impl CodexProtocol {
    /// Ask for the thread: a new one, or the one to go on.
    pub(super) fn thread_start(&mut self) -> String {
        let method = if self.resume.is_some() { "thread/resume" } else { "thread/start" };
        let (req, line) = self.request(method, self.thread_params());
        self.thread_req = Some(req);
        line
    }

    pub(super) fn thread_params(&self) -> Value {
        let (policy, sandbox, reviewer) = super::modes::policy(self.autonomy, self.read_only, self.caged);
        let mut p = json!({ "cwd": self.cwd, "approvalPolicy": super::modes::approval(policy), "sandbox": sandbox });
        if reviewer != "user" {
            p["approvalsReviewer"] = json!(reviewer);
        }
        if let Some(model) = &self.model {
            p["model"] = json!(model);
        }
        if let Some(thread) = &self.resume {
            p["threadId"] = json!(thread);
        }
        if let Some(text) = &self.instructions {
            p["developerInstructions"] = json!(text);
        }
        p
    }

    /// The answer `msg` to request `id` if it is the handshake's or the
    /// thread's; false: another request's.
    pub(super) fn opening(&mut self, id: Option<u64>, msg: &Value, step: &mut Step) -> bool {
        let init = id == Some(self.init_id);
        let thread = id.is_some() && id == self.thread_req;
        if !init && !thread {
            return false;
        }
        if thread {
            self.thread_req = None;
        }
        if let Some(err) = msg.get("error") {
            let why = str_of(&err["message"]).to_string();
            self.again = Some(if init { Again::Handshake } else { Again::Open });
            let lost = thread && self.resume.is_some() && LOST.iter().any(|l| why.contains(l));
            match lost.then(|| self.resume.take()).flatten() {
                // The service goes on in a new session with the journal, and
                // says again what this one never heard.
                Some(session) => {
                    self.queue.clear();
                    step.events.push(Event::Lost { session });
                }
                None => {
                    let waiting = std::mem::take(&mut self.queue).len();
                    step.events.extend(opening::refused(waiting, &why));
                }
            }
            return true;
        }
        if init {
            step.replies.push(json!({ "jsonrpc": "2.0", "method": "initialized" }).to_string());
            // Its skills first: the thread starts once they are set ([`super::skills`]).
            let line = self.skills_request().unwrap_or_else(|| self.thread_start());
            step.replies.push(line);
            return true;
        }
        let r = &msg["result"];
        let thread = str_of(&r["thread"]["id"]).to_string();
        self.thread = Some(thread.clone());
        let (model, cwd) = (str_of(&r["model"]).into(), str_of(&r["cwd"]).into());
        step.events.push(Event::Started { session: thread.clone(), model, cwd });
        // A new thread began with the instructions whole ([`super::renew`]).
        if self.resume.is_none() {
            step.events.extend(crate::renew::held(self.instructions.as_deref(), &thread).map(Event::Instructed));
        }
        // What changed in its instructions first ([`super::renew`]): the messages go once it is taken.
        match self.renew_request() {
            Some(line) => step.replies.push(line),
            None => self.send_waiting(step),
        }
        true
    }

    /// The messages that waited for the thread go now.
    pub(super) fn send_waiting(&mut self, step: &mut Step) {
        for (text, paths) in std::mem::take(&mut self.queue) {
            let line = self.turn_start(&text, &paths);
            step.replies.push(line);
        }
    }

    /// A message said before the thread is there: it waits for it, and
    /// after a refusal it asks again from where that was.
    pub(super) fn wait_for_thread(&mut self, text: &str, paths: Vec<String>) -> Vec<String> {
        self.queue.push((text.into(), paths));
        match self.again.take() {
            Some(Again::Handshake) => self.hello(),
            Some(Again::Open) => vec![self.thread_start()],
            None => Vec::new(),
        }
    }

    /// «Стоп» with no turn running: what waits for the thread ends as
    /// stopped turns; each turn asked for and not begun yet is interrupted
    /// as soon as Codex names it ([`Stopping`]).
    pub(super) fn stop_waiting(&mut self) -> Step {
        if (self.thread.is_none() || self.renewing()) && !self.queue.is_empty() {
            let waiting = std::mem::take(&mut self.queue).len();
            return Step { events: opening::stopped(waiting), replies: Vec::new() };
        }
        self.stopping.asked.extend(self.starting.iter().copied());
        Step::default()
    }

    /// The answer `msg` to `turn/start` request `id`: the interrupt of its
    /// turn if «Стоп» came before it, now that Codex names it. One refused
    /// is no turn to stop; one named only by `turn/started` waits for it.
    pub(super) fn stop_answered(&mut self, id: u64, msg: &Value) -> Option<String> {
        if !self.stopping.asked.remove(&id) || msg.get("error").is_some() {
            return None;
        }
        match msg["result"]["turn"]["id"].as_str().map(String::from).or_else(|| self.turn.clone()) {
            Some(turn) => self.interrupt_turn(turn),
            None => {
                self.stopping.unnamed += 1;
                None
            }
        }
    }

    /// The interrupt of a turn stopped before Codex named it, once it
    /// says it began.
    pub(super) fn stop_begun(&mut self) -> Option<String> {
        let turn = self.turn.clone().filter(|_| self.stopping.unnamed > 0)?;
        self.stopping.unnamed -= 1;
        self.interrupt_turn(turn)
    }

    fn interrupt_turn(&mut self, turn: String) -> Option<String> {
        let thread = self.thread.clone()?;
        Some(self.request("turn/interrupt", json!({ "threadId": thread, "turnId": turn })).1)
    }
}

/// The turns «Стоп» came before: asked for (`turn/start`) and not begun.
#[derive(Default)]
pub(super) struct Stopping {
    /// Their `turn/start` requests, not answered yet.
    asked: HashSet<u64>,
    /// Answered without naming the turn: stopped when `turn/started` comes.
    unnamed: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn method(line: &str) -> String {
        serde_json::from_str::<Value>(line).unwrap()["method"].as_str().unwrap_or("answer").to_string()
    }

    #[test]
    fn a_thread_codex_no_longer_has_is_lost_and_never_asked_for_again() {
        // #1130: every message, and every start of the agent, asked for the
        // dead thread again.
        let mut config = Config::new(crate::providers::codex::ID, "/p");
        config.resume = Some("gone".into());
        let mut p = CodexProtocol::new(&config);
        p.hello();
        let resume: Value = serde_json::from_str(&p.read(r#"{"id":1,"result":{}}"#).replies[1]).unwrap();
        assert_eq!((resume["method"].as_str(), resume["params"]["threadId"].as_str()), (Some("thread/resume"), Some("gone")));
        let step = p.read(r#"{"id":2,"error":{"code":-32600,"message":"no rollout found for thread id gone"}}"#);
        assert_eq!(step.events, [Event::Lost { session: "gone".into() }]);
        let again: Value = serde_json::from_str(&p.say("hi")[0]).unwrap();
        assert_eq!(again["method"], "thread/start", "a new thread, not the lost one");
        // Another refusal of a resume is no loss: asked again as it was.
        let mut config = Config::new(crate::providers::codex::ID, "/p");
        config.resume = Some("th1".into());
        let mut p = CodexProtocol::new(&config);
        p.hello();
        p.read(r#"{"id":1,"result":{}}"#);
        assert!(p.say("hi").is_empty());
        let step = p.read(r#"{"id":2,"error":{"code":-32603,"message":"connection reset"}}"#);
        assert_eq!(step.events, [Event::TurnStarted, Event::TurnFinished { ok: false, error: Some("connection reset".into()) }]);
        let again: Value = serde_json::from_str(&p.say("again")[0]).unwrap();
        assert_eq!((again["method"].as_str(), again["params"]["threadId"].as_str()), (Some("thread/resume"), Some("th1")));
    }

    #[test]
    fn a_refused_handshake_is_tried_again_with_the_next_message() {
        // #1131: the message waited for good behind a handshake that was over.
        let mut p = CodexProtocol::new(&Config::new(crate::providers::codex::ID, "/p"));
        p.hello();
        assert!(p.say("hi").is_empty());
        let step = p.read(r#"{"id":1,"error":{"code":-32600,"message":"unsupported client"}}"#);
        assert_eq!(step.events, [Event::TurnStarted, Event::TurnFinished { ok: false, error: Some("unsupported client".into()) }]);
        let again = p.say("again");
        assert_eq!(again.iter().map(|l| method(l)).collect::<Vec<_>>(), ["initialize"]);
        let step = p.read(r#"{"id":2,"result":{}}"#);
        assert_eq!(step.replies.iter().map(|l| method(l)).collect::<Vec<_>>(), ["initialized", "thread/start"]);
    }

    #[test]
    fn a_stop_before_the_turn_began_interrupts_it_once_it_does() {
        let mut p = CodexProtocol::new(&Config::new(crate::providers::codex::ID, "/p"));
        p.hello();
        p.read(r#"{"id":1,"result":{}}"#);
        p.read(r#"{"id":2,"result":{"thread":{"id":"th1"},"model":"m","cwd":"/p"}}"#);
        let turn: Value = serde_json::from_str(&p.say("go")[0]).unwrap();
        let stop = p.interrupt();
        assert!(stop.replies.is_empty() && stop.events.is_empty(), "no turn id yet: {stop:?}");
        // Codex names the turn in its answer, then says it began.
        let began = p.read(&json!({ "id": turn["id"], "result": { "turn": { "id": "t1" } } }).to_string());
        let lines: Vec<Value> = began.replies.iter().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!((lines[0]["method"].as_str(), lines[0]["params"]["turnId"].as_str()), (Some("turn/interrupt"), Some("t1")));
        assert!(p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1"}}}"#).replies.is_empty(), "once");
        // One that is named only when it begins is stopped then.
        let turn: Value = serde_json::from_str(&p.say("go on")[0]).unwrap();
        p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1","status":"interrupted"}}}"#);
        p.interrupt();
        assert!(p.read(&json!({ "id": turn["id"], "result": {} }).to_string()).replies.is_empty());
        let began = p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t1b"}}}"#);
        assert_eq!(serde_json::from_str::<Value>(&began.replies[0]).unwrap()["params"]["turnId"], "t1b");
        // Asked once: the next turn runs.
        p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t1b","status":"interrupted"}}}"#);
        let next: Value = serde_json::from_str(&p.say("next")[0]).unwrap();
        assert!(p.read(&json!({ "id": next["id"], "result": { "turn": { "id": "t2" } } }).to_string()).replies.is_empty());
        assert!(p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t2"}}}"#).replies.is_empty());
        // A turn refused before it began leaves no stop behind.
        let turn: Value = serde_json::from_str(&p.say("bad")[0]).unwrap();
        p.read(r#"{"method":"turn/completed","params":{"threadId":"th1","turn":{"id":"t2","status":"completed"}}}"#);
        p.interrupt();
        p.read(&json!({ "id": turn["id"], "error": { "message": "bad effort" } }).to_string());
        p.say("fine");
        assert!(p.read(r#"{"method":"turn/started","params":{"threadId":"th1","turn":{"id":"t3"}}}"#).replies.is_empty());
    }
}
