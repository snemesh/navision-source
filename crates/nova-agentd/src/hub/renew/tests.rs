// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A thread begun on old rules goes on after the service's update and hears the new ones once (#1800). The fake CLI
//! stands for the adapter: what it would tell is [`nova_agent::renew::of`] of the config it got, and it says
//! [`Event::Instructed`] as Codex's adapter does once the thread has them (`providers/codex/protocol/renew.rs`).
use crate::{hub::world::World, journal::tests::scratch};
use nova_agent::{
    dispatcher_settings::{store::FileStore, Command, Scope, Settings},
    renew::{self, Held},
    wire::{Message, Request},
    Config, Event, Provider,
};

/// The thread has `config`'s instructions, as the adapter says.
fn instructed(w: &mut World, thread: &str, config: &Config) {
    w.agent(Event::Instructed(Held { thread: thread.into(), text: config.instructions.clone().unwrap() }));
}

fn last_config(w: &World) -> Config {
    w.fakes.lock().unwrap().configs.last().cloned().unwrap()
}

/// A Dispatcher on `provider`, its first thread begun with its instructions whole.
fn begun(provider: Provider) -> (World, u64) {
    let mut w = World::new(scratch());
    settings(&mut w);
    let Message::Created { id } = w.ask(Request::Dispatcher { provider: Some(provider), model: None, autonomy: None, project: None })
    else { panic!() };
    w.ask(Request::say(id, "привет"));
    w.agent(Event::Started { session: "thread-1".into(), model: "m".into(), cwd: "/".into() });
    let first = last_config(&w);
    assert!(first.held.is_none() && renew::of(&first).is_none(), "a new thread hears its instructions whole, on thread/start");
    if provider == Provider::CODEX {
        instructed(&mut w, "thread-1", &first);
    }
    (w, id)
}

fn settings(w: &mut World) {
    w.hub.set_dispatcher_settings_store(std::sync::Arc::new(FileStore::at(w.dir.join("dispatcher-settings.json"))));
}

/// The service restarts (an update, a fall) and the chat says `text`: the launch that goes on.
fn again(w: World, id: u64, text: &str) -> (World, Config) {
    let mut w = w.restart();
    settings(&mut w);
    w.ask(Request::say(id, text));
    let config = last_config(&w);
    assert_eq!(config.resume.as_deref(), Some("thread-1"), "the thread goes on");
    (w, config)
}

/// The person adds a rule in Настройки → Диспетчер.
fn add_rule(w: &mut World, rule: &str) {
    let save = Request::DispatcherSettings { command: Box::new(Command::Save { scope: Scope::System, expected_revision: 0,
        settings: Settings { instructions: rule.into(), ..Settings::default() }, reason: "новое правило".into() }) };
    assert!(matches!(w.ask(save), Message::DispatcherSettings { .. }));
}

const RULE: &str = "Каждый отчёт начинай со слова «Сводка».";

#[test]
fn a_codex_thread_begun_on_old_rules_hears_the_new_ones_once_and_nothing_when_nothing_changed() {
    let (mut w, id) = begun(Provider::CODEX);
    add_rule(&mut w, RULE);

    let (mut w, config) = again(w, id, "как дела?");
    let held = config.held.as_ref().expect("what the thread was told at its start");
    assert!(held.thread == "thread-1" && !held.text.contains(RULE));
    let told = renew::of(&config).expect("the rules changed since the thread heard them");
    assert!(told.contains("Now in force") && told.contains(RULE), "{told}");
    assert!(told.len() < held.text.len() / 2, "what changed, not the whole again: {told}");
    assert!(!w.fakes.lock().unwrap().said.iter().any(|s| s.contains("Сводка")), "never as the user's words");
    instructed(&mut w, "thread-1", &config);

    let (_, config) = again(w, id, "и ещё");
    assert_eq!(renew::of(&config), None, "nothing changed since: the conversation does not grow");
}

#[test]
fn a_change_not_taken_is_told_again_at_the_next_launch() {
    let (mut w, id) = begun(Provider::CODEX);
    add_rule(&mut w, RULE);
    let (w, config) = again(w, id, "как дела?");
    assert!(renew::of(&config).is_some());
    // Codex refused it (no `Instructed`): the record stays as it was.
    let (_, config) = again(w, id, "и ещё");
    assert!(renew::of(&config).is_some_and(|t| t.contains(RULE)), "told again");
}

#[test]
fn a_thread_from_before_this_build_hears_its_instructions_whole_once() {
    let (w, id) = begun(Provider::CODEX);
    w.hub.store.sync();
    // Begun by a service that kept no record (the live Dispatcher 195 of 16.11).
    std::fs::remove_file(super::file(&w.hub.store.journal_path(id))).expect("the new thread's record");
    let (mut w, config) = again(w, id, "как дела?");
    let told = renew::of(&config).expect("unknown: told whole");
    assert!(told.contains("replace in full") && told.ends_with(config.instructions.as_deref().unwrap()), "{told}");
    assert!(told.contains("YOUR MANNER"), "the soul with them: the thread began before it");
    instructed(&mut w, "thread-1", &config);
    let (_, config) = again(w, id, "и ещё");
    assert_eq!(renew::of(&config), None);
}

#[test]
fn after_its_cli_compacted_the_thread_hears_its_instructions_whole_again() {
    let (mut w, id) = begun(Provider::CODEX);
    w.agent(Event::Compacted);
    let (_, config) = again(w, id, "как дела?");
    assert!(renew::of(&config).is_some_and(|t| t.contains("replace in full")), "what was told may be gone with the compaction");
}

#[test]
fn claude_hears_its_instructions_on_every_launch_and_is_given_no_record() {
    let (mut w, id) = begun(Provider::CLAUDE);
    add_rule(&mut w, RULE);
    let (_, config) = again(w, id, "как дела?");
    assert_eq!(config.held, None);
    assert!(config.instructions.unwrap().contains(RULE), "in its system prompt already");
}

#[test]
fn instructed_is_the_services_alone_and_never_journaled() {
    let (w, id) = begun(Provider::CODEX);
    w.hub.store.sync();
    let journal = std::fs::read_to_string(w.hub.store.journal_path(id)).unwrap();
    assert!(!journal.contains("instructed"), "{journal}");
    assert!(super::file(&w.hub.store.journal_path(id)).is_file(), "kept beside it instead");
}
