// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Words that waited in the queue start a turn of the person's words when they go, as words that went at once: the
//! quick voice speaks first. A phone's direct phrase heard while the agent works goes this way (`Follow::Queue`), and
//! before 19.11 its turn got no phrase at all (docs/phone/b2-voice-direct.md, «Streamed replies»).

use super::tests::{dispatcher, talk, world};
use super::*;
use nova_agent::{follow::Follow, wire::Request, Event};

/// The quick phrases the talk got since last asked: turn, text and the journal entry they are on.
fn phrases(w: &crate::hub::world::World) -> Vec<(u64, String, u64)> {
    w.seen_rx
        .try_iter()
        .flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>())
        .filter_map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Quick { turn, text, about, .. } => Some((turn, text, about)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_queued_message_that_goes_gets_its_quick_phrase_on_its_own_entry() {
    let (mut w, script) = world(&["Про почту, секунду.", "Про тесты, сейчас гляну."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что с почтой?"));
    w.next();
    assert_eq!(phrases(&w).len(), 1);
    let queued = Request::Say { id: d, text: "а что с тестами?".into(), attachments: vec![], follow: Follow::Queue, aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(queued), Message::Ok);
    assert!(!w.next_for(std::time::Duration::from_millis(50)), "nothing asked while it waits");
    assert_eq!(script.asked.lock().unwrap().len(), 1);
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.next();
    let queued = |e: &&nova_agent::wire::Entry| matches!(&e.item, Item::User { text, .. } if text == "а что с тестами?");
    let entry = w.hub.sessions[&d].journal.entries().iter().rev().find(queued).map(|e| e.seq);
    let got = phrases(&w);
    assert_eq!(got.iter().map(|(_, t, about)| (t.as_str(), Some(*about))).collect::<Vec<_>>(), [("Про тесты, сейчас гляну.", entry)], "{got:?}");
    assert!(script.asked.lock().unwrap()[1].contains("а что с тестами?"));
}

/// The lines a phone's talk got since last asked: its quick phrases (the journal entry each is on, its text).
fn quick_lines(rx: &std::sync::mpsc::Receiver<String>) -> Vec<(u64, String)> {
    rx.try_iter()
        .flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>())
        .filter_map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Quick { text, about, .. } => Some((about, text)),
            _ => None,
        })
        .collect()
}

/// A phone's direct talk is the talk's client as the window is: the quick voice is asked on its heard phrase
/// (straight away or after the queue), the phrase reaches the phone on that phrase's own journal entry before the
/// agent wrote anything, and «Быстрый голос» off is silence there too.
#[test]
fn a_phones_direct_talk_gets_the_quick_phrase_on_its_phrase_before_the_reply_as_the_window_does() {
    let (mut w, script) = world(&["Секунду, гляну задачи.", "Про сборку, сейчас."]);
    let d = dispatcher(&mut w);
    let (tx, rx) = std::sync::mpsc::sync_channel(256);
    let mut p = crate::server::Client::new(77, tx, None);
    p.not_said = true;
    assert_eq!(w.ask_as(&p, Request::Talk { id: d, on: true, paused: false }), Message::Ok);
    let phrase = |w: &mut crate::hub::world::World, n: &str, text: &str| {
        let mut from = p.clone();
        from.delivery = Some(nova_agent::follow::Delivery { device_id: "phone:1".into(), client_msg_id: format!("voice:{n}") });
        let say = Request::Say { id: d, text: text.into(), attachments: vec![], follow: Follow::Queue, aside: None, reaction: None, heard: true };
        assert_eq!(w.ask_as(&from, say), Message::Ok);
        while w.hub.sessions[&d].info.judging > 0 { w.next(); }
    };
    let entry = |w: &crate::hub::world::World, n: &str| w.hub.sessions[&d].journal.entries().iter().find(|e| {
        matches!(&e.item, Item::User { delivery: Some(x), .. } if x.client_msg_id == format!("voice:{n}"))
    }).map(|e| e.seq);
    let wrote = |w: &crate::hub::world::World| w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(e.item, Item::Agent { event: Event::Text { .. } }));
    // The agent rests: the phrase goes at once.
    phrase(&mut w, "a", "что с задачами?");
    w.next();
    assert_eq!(quick_lines(&rx), [(entry(&w, "a").unwrap(), "Секунду, гляну задачи.".to_string())]);
    assert!(!wrote(&w), "before the agent wrote anything of the reply");
    w.agent(Event::Text { id: "m".into(), delta: "Две задачи ждут.".into() });
    // The agent works: the next phrase waits in the queue, and its turn gets its own quick phrase when it goes.
    phrase(&mut w, "b", "а сборка?");
    assert!(quick_lines(&rx).is_empty());
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.next();
    let got = quick_lines(&rx);
    assert!(matches!(&got[..], [(about, text)] if Some(*about) == entry(&w, "b") && text.starts_with("Про сборку")), "{got:?}");
    w.agent(Event::TurnFinished { ok: true, error: None });
    // «Быстрый голос» off: nothing asked, nothing comes.
    w.models.lock().unwrap().quick_off = true;
    phrase(&mut w, "c", "а почта?");
    assert!(!w.next_for(std::time::Duration::from_millis(50)));
    assert!(quick_lines(&rx).is_empty());
    assert_eq!(script.asked.lock().unwrap().len(), 2);
}
