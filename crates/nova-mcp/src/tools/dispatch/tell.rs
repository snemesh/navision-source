// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `tell_user`: the dispatcher's words for the person from its own work (`docs/system-brain/secretary.md`). The person
//! talks by voice with the dispatcher's secretary, not with the dispatcher: what it must hear — a result it waits for,
//! a question for its decision, something broken for it — goes there, said in the secretary's words when it fits the
//! talk (`nova-agentd`'s `hub/secretary.rs`).

use super::Dispatch;
use crate::tools::{text, Args, Tool};
use nova_agent::{
    tell::{Kind, TOOL},
    wire::{Message, Request},
};
use serde_json::Value;

impl Dispatch {
    pub(super) fn tell_tools(&self) -> Vec<Value> {
        vec![Tool::new(
            TOOL,
            "Tell the user something from your work: the user talks by voice with your secretary, never with you, and \
             nothing you write is spoken. Call it only for what they must hear now — a result they wait for, a question \
             that needs their decision, something broken for them — once, in one or two plain spoken sentences, naming the \
             work by what it does (no ids, paths or code). Most news needs no word to them: a round, a step, a note of the \
             scribe or an observer, a task you accept or set right yourself. Not for your answer to what the user said to \
             you: that answer is yours, in your text. Returns at once.",
        )
        .arg("text", "string", "What to tell them, short, in the user's language.")
        .optional("kind", "string", "result (default), question (their decision is needed) or urgent (broken for them now).")
        .json()]
    }

    /// `tell_user`: to the service, which brings it to the secretary.
    pub(super) fn tell_user(&self, args: &Value) -> Result<Vec<Value>, String> {
        let Some(id) = self.me else { return Err("there is no dispatcher to tell from".into()) };
        let args = Args(args);
        let said = args.text("text")?;
        let kind = match args.text("kind") {
            Ok(word) => Kind::parse(&word).ok_or_else(|| format!("kind is result, question or urgent, not {word}"))?,
            Err(_) => Kind::Result,
        };
        self.reply(Request::TellUser { id, text: said, kind, about: Vec::new() }, |m| match m {
            Message::Said { text: told } => Ok(vec![text(told)]),
            other => Err(Box::new(other)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::dispatch::tests::{said, Fake};
    use crate::tools::ToolSet;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn dispatch() -> (Dispatch, Arc<Mutex<Vec<Request>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let fake = Fake { seen: seen.clone(), reply: Box::new(|_: &Request| Ok(Message::Said { text: "Passed to your secretary.".into() })) };
        (Dispatch::new(Box::new(fake), Some(4)), seen)
    }

    #[test]
    fn the_words_and_their_kind_go_to_the_service() {
        let (d, seen) = dispatch();
        assert!(d.tools().iter().any(|t| t["name"] == TOOL));
        assert!(said(d.call(TOOL, &json!({ "text": "Бэкенд собран, тесты зелёные.", "kind": "result" }))).contains("secretary"));
        assert!(said(d.call(TOOL, &json!({ "text": "Брать Kafka?", "kind": "question" }))).contains("secretary"));
        let asked: Vec<Request> = seen.lock().unwrap().clone();
        assert_eq!(asked[0], Request::TellUser { id: 4, text: "Бэкенд собран, тесты зелёные.".into(), kind: Kind::Result, about: vec![] });
        assert!(matches!(&asked[1], Request::TellUser { kind: Kind::Question, .. }));
        assert!(said(d.call(TOOL, &json!({ "text": "x", "kind": "news" }))).contains("result, question or urgent"));
        assert_eq!(seen.lock().unwrap().len(), 2, "a wrong kind is never sent");
    }
}
