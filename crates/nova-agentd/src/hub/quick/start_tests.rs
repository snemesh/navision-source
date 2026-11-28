// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The first phrase of a Dispatcher's agent that is still being started (a new chat, the
//! service just restarted) is asked in the manner of its soul: the soul comes with the start.

use super::tests::{dispatcher, phrases, talk, world};
use nova_agent::{dispatcher_settings::store::FileStore, soul::{quick_words, Soul}, wire::Request};

#[test]
fn the_first_phrase_of_an_agent_being_started_has_its_soul() {
    let (mut w, script) = world(&["Про почту, секунду.", "Гляну сразу."]);
    w.hub.set_dispatcher_settings_store(std::sync::Arc::new(FileStore::at(w.dir.join("dispatcher-settings.json"))));
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    let manner = quick_words(&Soul::default()).expect("the default soul has a manner");
    assert_eq!(w.ask(Request::say(d, "что там с почтой?")), nova_agent::wire::Message::Ok);
    w.next();
    assert_eq!(phrases(&w).len(), 1, "one phrase, asked once the agent started");
    let asked = script.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains(&manner), "the first phrase knows the soul: {}", asked[0]);
    // A running agent's next turn is asked at once, in the same manner.
    assert_eq!(w.ask(Request::say(d, "а календарь?")), nova_agent::wire::Message::Ok);
    w.next();
    let asked = script.asked.lock().unwrap().clone();
    assert!(asked.len() == 2 && asked[1].contains(&manner), "{asked:?}");
}
