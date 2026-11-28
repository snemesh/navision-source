// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Words the microphone heard reach a Dispatcher with the note that keeps its spoken answer short
//! ([`nova_agent::quick::SPOKEN`]); typed words, and any words to another agent, as they were.
use crate::{hub::world::World, journal::tests::scratch};
use nova_agent::{
    follow::Follow,
    quick::SPOKEN,
    wire::{Message, Request},
    Autonomy, Event,
};

fn dispatcher(w: &mut World) -> u64 {
    match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

fn say(id: u64, text: &str, follow: Follow, heard: bool) -> Request {
    Request::Say { id, text: text.into(), attachments: Vec::new(), follow, aside: None, reaction: None, heard }
}

fn said(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.clone()
}

fn brief(text: &str) -> String {
    format!("{SPOKEN}\n\n{text}")
}

#[test]
fn a_dispatcher_hears_words_said_aloud_with_the_brief_note_and_typed_words_without_it() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w);
    assert_eq!(w.ask(say(d, "Что там происходит?", Follow::Direct, true)), Message::Ok);
    let heard = said(&w);
    assert!(heard[0].ends_with(&brief("Что там происходит?")), "{heard:?}");
    w.agent(Event::TurnFinished { ok: true, error: None });
    assert_eq!(w.ask(say(d, "Что там происходит?", Follow::Direct, false)), Message::Ok);
    let typed = said(&w);
    assert_eq!(typed.len(), 2, "{typed:?}");
    assert!(!typed[1].contains(SPOKEN) && typed[1].ends_with("Что там происходит?"), "a typed turn is as it was: {typed:?}");
    // The journal keeps the person's words as said, the note is the agent's alone.
    let users: Vec<String> = w.hub.sessions[&d].journal.entries().iter().filter_map(|e| match &e.item {
        nova_agent::wire::Item::User { text, .. } => Some(text.clone()),
        _ => None,
    }).collect();
    assert_eq!(users, ["Что там происходит?", "Что там происходит?"]);
}

#[test]
fn a_phrase_heard_while_the_dispatcher_works_keeps_the_note_through_the_queue() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w);
    assert_eq!(w.ask(Request::say(d, "набрано")), Message::Ok);
    // As a phone's phrase goes: queued behind the running turn, a turn of its own.
    assert_eq!(w.ask(say(d, "А с почтой что?", Follow::Queue, true)), Message::Ok);
    assert_eq!(w.ask(say(d, "и набрано ещё", Follow::Queue, false)), Message::Ok);
    assert_eq!(w.hub.sessions[&d].info.queued.len(), 2);
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.agent(Event::TurnFinished { ok: true, error: None });
    let all = said(&w);
    assert_eq!(all.len(), 3, "{all:?}");
    assert!(!all[0].contains(SPOKEN), "{all:?}");
    assert!(all[1].ends_with(&brief("А с почтой что?")), "{all:?}");
    assert!(!all[2].contains(SPOKEN) && all[2].ends_with("и набрано ещё"), "{all:?}");
}

#[test]
fn words_heard_aloud_by_a_chat_are_told_as_they_were() {
    let mut w = World::new(scratch());
    let id = w.create();
    w.ask(Request::Attach { id, after: 0 });
    assert_eq!(w.ask(say(id, "Посмотри логи", Follow::Direct, true)), Message::Ok);
    assert_eq!(said(&w), ["Посмотри логи"], "only a Dispatcher's answer is kept short");
}
