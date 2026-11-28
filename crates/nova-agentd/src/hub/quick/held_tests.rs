// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! #1592: what the person says into a turn while its agent's text or
//! reasoning streams is held behind it in the journal ([`crate::journal::Journal::seen`]);
//! the quick voice still knows they spoke.

use super::tests::{dispatcher, phrases, talk, world};
use super::*;
use nova_agent::{follow::Follow, wire::Request, Event};

fn steer(id: u64, text: &str) -> Request {
    Request::Say { id, text: text.into(), attachments: vec![], follow: Follow::Steer, aside: None, reaction: None, heard: false }
}

/// The person's new words come while the agent streams `streaming`: the
/// phrase made on their words before is not given.
fn new_words_while(streaming: Event) {
    let (mut w, script) = world(&["Про почту, секунду."]);
    let (release, gate) = std::sync::mpsc::channel();
    *script.gate.lock().unwrap() = Some(gate);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что там с почтой?"));
    w.agent(streaming);
    assert_eq!(w.ask(steer(d, "нет, сначала календарь")), Message::Ok);
    assert!(!w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(&e.item, Item::User { text, .. } if text.contains("календарь"))),
        "held behind what streams: the case of #1592");
    release.send(()).unwrap();
    w.next();
    assert!(phrases(&w).is_empty(), "out of date: the person said something else since");
}

#[test]
fn new_words_while_the_reasoning_streams_stop_the_phrase_on_the_words_before() {
    new_words_while(Event::Thinking { id: "r".into(), delta: "Смотрю почту…".into() });
}

#[test]
fn new_words_while_the_answer_streams_stop_the_phrase_on_the_words_before() {
    new_words_while(Event::Text { id: "m".into(), delta: "Сейчас гляну".into() });
}

/// A note held behind the streaming text goes ahead of the words steered
/// next, and the steered words, held too, close it: it is not told twice.
#[test]
fn a_note_held_behind_the_text_is_told_once_ahead_of_the_words_steered_after_it() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    w.ask(Request::say(d, "что нового?"));
    w.agent(Event::Text { id: "m".into(), delta: "Сейчас гляну".into() });
    // Not taken into the turn (no note now): it waits for the next message.
    w.fakes.lock().unwrap().no_steer = true;
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Остаток.".into(), cut: true, rest: false }), Message::Ok);
    w.fakes.lock().unwrap().no_steer = false;
    assert_eq!(w.ask(steer(d, "подожди")), Message::Ok);
    let steered = w.fakes.lock().unwrap().steered.clone();
    assert_eq!(steered.last().cloned(), Some(nova_agent::quick::ahead(&[unheard("Остаток.", true)], "подожди")), "{steered:?}");
    assert_eq!(w.ask(steer(d, "и ещё")), Message::Ok);
    assert_eq!(w.fakes.lock().unwrap().steered.last().map(String::as_str), Some("и ещё"), "told once, not again");
}
