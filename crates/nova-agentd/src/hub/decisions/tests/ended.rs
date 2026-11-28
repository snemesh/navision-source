// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A wait ends with the person's turn, whatever brought it (#1590), and
//! its repeats end with it (#1591).

use super::*;
use nova_agent::follow::Follow;

/// `n` rounds, LATEST apart, the dispatcher done with each: its agent is
/// the latest started then.
fn rounds_pass(w: &mut World, n: u32) {
    for _ in 0..n {
        w.later(LATEST);
        dispatcher_done(w);
    }
}

fn told_count(w: &mut World, chat: u64) -> Vec<u32> {
    decisions(w, Door::Dispatcher).iter().filter(|d| d.id == chat).map(|d| d.told).collect()
}

#[test]
fn a_word_written_in_claudes_apps_ends_the_wait() {
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    assert_eq!(decisions(&mut w, Door::Full).len(), 1);
    // The person answers in Claude Desktop: the CLI hears it there, the service only sees it go by.
    voice.says(&mut w, Event::Bridged { text: "да, вливай".into(), peer: false });
    assert_eq!(info(&w, chat).asks, None, "their word is their answer");
    assert!(decisions(&mut w, Door::Full).is_empty());
    voice.says(&mut w, Event::TurnStarted);
    voice.answers(&mut w, "Влито, PR 1500.");
    assert!(decisions(&mut w, Door::Full).is_empty(), "nothing waits after it");
    // Another Claude session's word there is not the person's.
    voice.answers(&mut w, ASKED);
    voice.says(&mut w, Event::Bridged { text: "что с тестами?".into(), peer: true });
    assert_eq!(info(&w, chat).asks.as_deref(), Some(QUESTION));
}

#[test]
fn a_word_steered_into_a_running_turn_ends_the_wait() {
    let mut w = World::new(scratch());
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    // A turn of its own (a background job ended) runs, and the person answers into it.
    voice.says(&mut w, Event::TurnStarted);
    let steer = Request::Say { id: chat, text: "да".into(), attachments: Vec::new(), follow: Follow::Steer, aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(steer), Message::Ok);
    assert_eq!(w.fakes.lock().unwrap().steered, ["да"]);
    voice.answers(&mut w, "Влито.");
    assert_eq!(info(&w, chat).asks, None);
    assert!(decisions(&mut w, Door::Full).is_empty());
}

#[test]
fn the_same_question_asked_again_after_an_answer_is_a_new_wait() {
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    dispatcher_done(&mut w);
    rounds_pass(&mut w, REPEATS);
    assert_eq!(told_count(&mut w, chat), [REPEATS]);
    // Answered, and the next pull request asks the same in a few minutes, no round between.
    assert_eq!(w.ask(Request::say(chat, "да")), Message::Ok);
    let voice = Voice(w.fakes.lock().unwrap().speak.clone().unwrap());
    voice.answers(&mut w, ASKED);
    assert_eq!(told_count(&mut w, chat), [0], "a new wait: no round told it yet");
    let before = told(&w).len();
    rounds_pass(&mut w, 1);
    let last = told(&w).pop().unwrap();
    assert_eq!(told(&w).len(), before + 1, "a round tells it");
    assert!(last.contains(&format!("Задача {chat} ")) && !last.contains("уже сказано в обходах"), "{last}");
}

#[test]
fn a_cards_id_used_again_after_its_cli_restarted_is_a_new_wait() {
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "поставь docker");
    voice.says(&mut w, approval("codex-1"));
    rounds_pass(&mut w, REPEATS);
    assert_eq!(told_count(&mut w, chat), [REPEATS]);
    assert_eq!(w.ask(Request::Answer { id: chat, approval: "codex-1".into(), decision: nova_agent::Decision::Allow }), Message::Ok);
    voice.answers(&mut w, "Поставил.");
    voice.says(&mut w, Event::Exited { code: Some(0) });
    // A new CLI counts its cards from one again.
    assert_eq!(w.ask(Request::say(chat, "теперь compose")), Message::Ok);
    let voice = Voice(w.fakes.lock().unwrap().speak.clone().unwrap());
    voice.says(&mut w, approval("codex-1"));
    assert_eq!(told_count(&mut w, chat), [0], "another card under the same id");
    let before = told(&w).len();
    rounds_pass(&mut w, 1);
    assert_eq!(told(&w).len(), before + 1, "a round tells it");
}
