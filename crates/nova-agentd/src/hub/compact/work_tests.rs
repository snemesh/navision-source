// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A chat's or task's conversation compacted as a dispatcher's is, with a
//! digest of its work ([`nova_agent::compact::shape::WORK`]), unless
//! «Автосжатие» is off; the window in effect with the user's limit; what
//! the CLI is told; the service's restart.

use super::tests::{from_main, side_answers, side_started, talk_for};
use crate::hub::{agents::IDLE_SLEEP, world::World};
use crate::journal::tests::scratch;
use nova_agent::{
    compact::policy,
    window::{self, Prefs},
    wire::{Item, Message, Request, Role},
    Approval, Context, Event, Provider, Tool,
};
use std::{sync::Arc, time::Duration};

const WORK: &str = "## Goal\n- [G1] Предел контекста для всех чатов (#1)\n## Preferences and requirements of the user\n\
- [P1] Метку train не ставить (#2)\n## Done so far\n- [W1] policy.rs: предел вместо потолков (#4)\n## Open questions\n- [Q1] Настройки (#6)\n\
## Branch, PR and commits\n- [B1] nova/s466, PR не открыт (#8)\n## Verified\n- [V1] cargo test -p nova-agent (#9)\n## Chronicle\n- начали (#1–#14)";

fn chat(w: &mut World) -> u64 {
    let id = w.create_on(Provider::CLAUDE, None);
    assert_eq!(w.hub.sessions[&id].info.role, Role::Chat);
    id
}

fn limit(w: &World, prefs: Prefs) {
    w.models.lock().unwrap().context = prefs;
}

/// The windows told in its journal, last first.
fn told(w: &World, id: u64) -> Vec<Context> {
    w.hub.sessions[&id].journal.entries().iter().rev().filter_map(|e| match &e.item {
        Item::Agent { event: Event::Context(c) } => Some(*c),
        _ => None,
    }).collect()
}

#[test]
fn a_tasks_conversation_is_compacted_with_a_digest_of_its_work_and_the_next_turn_hears_it() {
    let mut w = World::new(scratch());
    let id = chat(&mut w);
    talk_for(&mut w, id, 7, 210_000);
    w.later(policy::CALM_HARD);
    side_started(&mut w);
    let asked = w.fakes.lock().unwrap().said.last().unwrap().clone();
    assert!(asked.contains("working session of an agent") && asked.contains("## Branch, PR and commits\n- [B1]"), "{asked}");
    assert!(!asked.contains("dispatcher of NovaOS"), "not the dispatcher's words");
    side_answers(&mut w, id, WORK);
    let info = w.hub.sessions[&id].info.clone();
    assert!(w.hub.sessions[&id].agent.is_none(), "applied at once: nobody talks to a task by voice");
    assert_eq!(info.handing.as_ref().and_then(|h| h.compacted), Some(1));

    // The service restarts before the next message: it still hears the digest.
    let mut w = w.restart();
    assert_eq!(w.ask(Request::say(id, "продолжай")), Message::Ok);
    w.next();
    let fakes = w.fakes.lock().unwrap();
    assert_eq!(fakes.configs.last().unwrap().resume, None, "a new session");
    let first = fakes.said.last().unwrap();
    assert!(first.contains("[B1] nova/s466, PR не открыт (#8)") && first.contains("[V1] cargo test -p nova-agent (#9)"), "{first}");
    assert!(first.ends_with("продолжай"));
}

#[test]
fn with_autocompaction_off_a_chat_is_not_compacted_but_the_dispatcher_still_is() {
    let mut w = World::new(scratch());
    limit(&w, Prefs { auto_off: true, ..Prefs::default() });
    let id = chat(&mut w);
    talk_for(&mut w, id, 7, 900_000);
    w.later(IDLE_SLEEP);
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "no side agent");
    let dispatcher = match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: None, project: None }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    };
    assert!(w.hub.sessions[&dispatcher].compacts(), "the dispatcher's behaviour does not change");
    assert!(!w.hub.sessions[&id].compacts());
}

#[test]
fn a_task_waiting_for_the_users_answer_on_a_card_is_not_compacted() {
    let mut w = World::new(scratch());
    let id = chat(&mut w);
    talk_for(&mut w, id, 6, 210_000);
    assert_eq!(w.ask(Request::say(id, "ещё")), Message::Ok);
    let card = Approval { id: "r1".into(), tool: Tool::Command { command: "sudo reboot".into(), cwd: None }, reason: None };
    from_main(&mut w, Event::Context(Context { used: 220_000, window: 1_000_000, ..Default::default() }));
    from_main(&mut w, Event::Approval(card));
    w.later(Duration::from_secs(600));
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "it waits for the person");
}

#[test]
fn the_users_limit_is_the_window_in_effect_and_its_shares_decide() {
    let mut w = World::new(scratch());
    limit(&w, Prefs { limit: Some(600_000), ..Prefs::default() });
    let id = chat(&mut w);
    // 200 000 of a million: past the caps (hard), but 600 000 chosen: below its soft 270 000.
    talk_for(&mut w, id, 7, 200_000);
    assert_eq!(told(&w, id)[0], Context { used: 200_000, window: 600_000, model: Some(1_000_000), guessed: false }, "the chip's share is of 600 000");
    w.later(policy::CALM);
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "not yet");
    let config = w.fakes.lock().unwrap().configs[0].clone();
    assert_eq!(config.context.map(|t| t.limit), Some(Some(600_000)), "its CLI is told the limit");
    talk_for(&mut w, id, 1, 280_000);
    w.later(policy::CALM);
    side_started(&mut w);
}

#[test]
fn a_models_window_its_cli_told_is_kept_for_the_next_start() {
    let mut w = World::new(scratch());
    let id = chat(&mut w);
    talk_for(&mut w, id, 1, 10_000);
    w.hub.store.sync();
    let kept = window::known::Learned::read(&w.dir.join(window::known::FILE));
    assert_eq!(kept.get("claude:default").map(|m| m.tokens), Some(1_000_000));
    limit(&w, Prefs { limit: Some(400_000), ..Prefs::default() });
    w.later(IDLE_SLEEP);
    assert_eq!(w.ask(Request::say(id, "снова")), Message::Ok);
    let fakes = w.fakes.lock().unwrap();
    let again = fakes.configs.last().unwrap().context.unwrap();
    assert_eq!(again.window.map(|w| (w.tokens, w.limited)), Some((400_000, true)), "known before any turn tells it");
}

#[test]
fn a_profiles_cli_works_in_its_servers_window_and_one_that_told_none_in_the_cautious_one() {
    for (served, expect) in [(Some(131_072), 131_072), (None, window::UNTOLD_SERVER)] {
        let mut w = World::new(scratch());
        w.hub.set_serve(Arc::new(move |_| served));
        limit(&w, Prefs { limit: Some(800_000), ..Prefs::default() });
        let id = w.create_on(Provider::CLAUDE, Some("Шлюз"));
        assert_eq!(w.ask(Request::say(id, "hi")), Message::Ok);
        w.resolved();
        let config = w.fakes.lock().unwrap().configs[0].clone();
        assert_eq!(config.context.and_then(|t| t.window).map(|w| w.tokens), Some(expect), "not 800 000");
        w.agent(Event::Context(Context { used: 20_000, window: 200_000, ..Default::default() }));
        assert_eq!(told(&w, id)[0].window, expect, "the chip counts in it too");
        assert!(!w.hub.sessions[&id].compacts(), "a profile's chat is compacted by its CLI, not by NovaOS");
    }
}
