// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's conversation compacted as the service lives it: the
//! calm moment, the digest made on the side, its files, the new session
//! that hears it, a voice talk that holds it, the service's restart.

use super::files;
use crate::hub::{agents::IDLE_SLEEP, world::World};
use crate::journal::tests::scratch;
use nova_agent::{
    compact::{digest::KEPT_MARK, policy, shape},
    wire::{Item, Message, Request},
    Autonomy, Context, Event,
};
use std::time::Duration;

fn dispatcher(w: &mut World) -> u64 {
    match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

/// The dispatcher's agent: the first one started (side agents come after).
pub(super) fn main_agent(w: &World) -> std::sync::mpsc::Sender<Event> {
    w.fakes.lock().unwrap().voices[0].clone()
}

pub(super) fn from_main(w: &mut World, event: Event) {
    main_agent(w).send(event).unwrap();
    w.next();
}

/// `turns` exchanges with the dispatcher; the last turn says how full its context is.
pub(super) fn talk_for(w: &mut World, id: u64, turns: usize, used: u64) {
    for i in 0..turns {
        assert_eq!(w.ask(Request::say(id, format!("вопрос {i}: не трогай файл X"))), Message::Ok);
        if i == 0 && w.fakes.lock().unwrap().voices.len() == 1 {
            from_main(w, Event::Started { session: "old-1".into(), model: "opus".into(), cwd: "/p".into() });
        }
        from_main(w, Event::Text { id: format!("a{i}"), delta: format!("ответ {i}") });
        if i + 1 == turns {
            from_main(w, Event::Context(Context { used, window: 1_000_000, ..Default::default() }));
        }
        from_main(w, Event::TurnFinished { ok: true, error: None });
    }
}

/// Take in what the threads send (the writer's, the side agent's, a
/// talk's quick voice) until `done` holds. Bounded so that a step that
/// never comes fails the test, saying which; on a loaded runner the
/// threads may take seconds.
pub(super) fn wait_for(w: &mut World, what: &str, done: impl Fn(&World) -> bool) {
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while !done(w) {
        assert!(std::time::Instant::now() < until, "never came: {what}");
        w.next_for(Duration::from_millis(100));
    }
}

/// The digest's side agent started.
pub(super) fn side_started(w: &mut World) {
    // Started and told on its own thread: told once something was said after it started.
    wait_for(w, "the digest's side agent", |w| {
        let f = w.fakes.lock().unwrap();
        f.voices.len() == 2 && f.said_at_start.get(1).is_some_and(|&n| f.said.len() > n)
    });
}

/// The digest's side agent (the latest started) answers `answer`; the
/// digest is written.
pub(super) fn side_answers(w: &mut World, id: u64, answer: &str) {
    let side = w.fakes.lock().unwrap().voices.last().unwrap().clone();
    side.send(Event::Text { id: "d".into(), delta: answer.into() }).unwrap();
    side.send(Event::TurnFinished { ok: true, error: None }).unwrap();
    wait_for(w, "the digest written", |w| w.hub.sessions[&id].compact.running.is_none());
}

pub(super) const DIGEST: &str = "## Decisions\n- [D1] Диспетчер на Codex (#2)\n## Preferences and requirements of the user\n- [P1] Не трогать файл X (#1)\n\
## Open questions\n- [Q1] Когда перезапускать NovaOS (#3)\n## Tasks and promises\n- [T1] PR 1448 поездом (#5)\n## Chronicle\n- обсудили сжатие (#1–#20)";

#[test]
fn side_regression_compaction_skips_a_known_exhausted_login() {
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 130_000);
    let info = &w.hub.sessions[&id].info;
    let login = (info.provider, info.account);
    w.hub.on_accounts(vec![(login, "fixture@example.org".into())]);
    w.hub.heard_limits(login, nova_agent::Limits {
        used_percent: 100.0, resets_at: Some(crate::hub::now_ms() / 1000 + 3600), window: "seven_day".into(),
    });
    w.later(policy::CALM);
    let started = |w: &World| w.fakes.lock().unwrap().configs.len() > 1;
    wait_for(&mut w, "compaction's decision", |w| w.hub.sessions[&id].compact.running.is_none() || started(w));
    assert!(!started(&w), "compaction started on an exhausted subscription");
    assert!(w.hub.sessions[&id].info.compaction.is_none());
}

#[test]
fn at_a_calm_moment_a_digest_is_made_and_the_next_turn_is_a_new_session_that_hears_it() {
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 130_000);
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "nothing at once after the turn");
    assert!(w.hub.next_deadline().is_some_and(|at| at <= w.now + policy::CALM));
    w.later(policy::CALM);
    side_started(&mut w);
    let asked = w.fakes.lock().unwrap().said.last().unwrap().clone();
    let side = w.fakes.lock().unwrap().configs.last().unwrap().clone();
    assert_eq!((side.resume.as_deref(), side.read_only, side.aside), (None, true, true), "a side agent of its own, eyes only");
    assert!(asked.contains("working memory") && asked.contains("**User:**\nвопрос 6: не трогай файл X"), "{asked}");
    assert!(asked.contains("first digest"), "no state before");
    side_answers(&mut w, id, DIGEST);

    let dir = files::dir(&w.hub.store.files_dir(id));
    let index = files::index(&dir).unwrap();
    let record = &index.records[0];
    assert_eq!((record.n, record.level, record.from, record.session.as_deref()), (1, 0, 1, Some("old-1")));
    let file = std::fs::read_to_string(dir.join(&record.file)).unwrap();
    assert!(file.starts_with("# Digest 1 · level 0") && file.contains("[P1] Не трогать файл X (#1)"), "{file}");
    let stretch = std::fs::read_to_string(dir.join(record.stretch.as_ref().unwrap())).unwrap();
    assert!(stretch.contains("**User:**\nвопрос 0: не трогай файл X") && stretch.contains("ответ 6"), "word for word");

    // Applied at once with nobody talking: the agent stopped, its session let go.
    let info = w.hub.sessions[&id].info.clone();
    assert!(w.hub.sessions[&id].agent.is_none());
    assert_eq!((info.agent_session, info.handing.as_ref().and_then(|h| h.compacted)), (None, Some(1)));
    assert!(!info.compaction.unwrap().due);

    assert_eq!(w.ask(Request::say(id, "что дальше?")), Message::Ok);
    w.next(); // the handoff made
    let fakes = w.fakes.lock().unwrap();
    let new = fakes.configs.last().unwrap();
    assert_eq!((new.resume.as_deref(), new.aside), (None, false), "a new session of the dispatcher");
    let first = fakes.said.last().unwrap();
    assert!(first.starts_with("NovaOS compacted this chat's conversation"), "{first}");
    assert!(first.contains("<digest>\nDigest 1 covers the conversation up to journal seq #") && first.contains("[P1] Не трогать файл X (#1)"));
    assert!(first.contains("обсудили сжатие") && first.ends_with("The user's message:\nчто дальше?"), "{first}");
    drop(fakes);
    let marks: Vec<_> = w.hub.sessions[&id].journal.entries().iter().filter_map(|e| match &e.item {
        Item::Handoff { handed } => Some(handed.clone()),
        _ => None,
    }).collect();
    assert_eq!(marks.iter().map(|h| h.compacted).collect::<Vec<_>>(), [Some(1)], "the chat shows the mark");
}

#[test]
fn in_a_voice_talk_the_digest_waits_for_a_long_pause_and_is_applied_at_the_sleep() {
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 130_000);
    // The person starts talking by voice (here after the turns: a talk's quick voice would answer each).
    assert_eq!(w.ask(Request::Talk { id, on: true, paused: false }), Message::Ok);
    w.later(policy::CALM);
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "a minute and a half is a pause between phrases");
    w.later(policy::CALM_VOICE - policy::CALM);
    side_started(&mut w);
    side_answers(&mut w, id, DIGEST);
    assert!(w.hub.sessions[&id].agent.is_some(), "the talk goes on with its agent");
    assert!(w.hub.sessions[&id].info.compaction.as_ref().unwrap().due);
    w.later(IDLE_SLEEP);
    let info = &w.hub.sessions[&id].info;
    assert!(w.hub.sessions[&id].agent.is_none() && info.handing.as_ref().is_some_and(|h| h.compacted == Some(1)), "applied as it slept");
}

#[test]
fn a_digest_made_survives_the_services_restart_and_the_next_turn_hears_it() {
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 130_000);
    assert_eq!(w.ask(Request::Talk { id, on: true, paused: false }), Message::Ok);
    w.later(policy::CALM);
    w.later(policy::CALM_VOICE - policy::CALM);
    side_started(&mut w);
    side_answers(&mut w, id, DIGEST);
    assert!(w.hub.sessions[&id].info.compaction.as_ref().unwrap().due, "held by the talk");
    let mut w = w.restart();
    assert_eq!(w.ask(Request::say(id, "я вернулся")), Message::Ok);
    w.next();
    let fakes = w.fakes.lock().unwrap();
    assert_eq!(fakes.configs.last().unwrap().resume, None, "not the old session");
    assert!(fakes.said.last().unwrap().contains("[Q1] Когда перезапускать NovaOS (#3)"));
}

#[test]
fn a_small_context_is_not_compacted_until_its_agent_sleeps_and_a_side_failure_leaves_the_chat_as_it_was() {
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 30_000);
    w.later(Duration::from_secs(600));
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "below every level");
    talk_for(&mut w, id, 1, 70_000);
    w.later(policy::CALM);
    assert_eq!(w.fakes.lock().unwrap().voices.len(), 1, "past the sleep's level only: waits for the sleep");
    w.later(IDLE_SLEEP);
    w.next();
    side_started(&mut w); // made as it sleeps
    let side = w.fakes.lock().unwrap().voices.last().unwrap().clone();
    side.send(Event::TurnFinished { ok: false, error: Some("limit".into()) }).unwrap();
    w.next();
    let info = &w.hub.sessions[&id].info;
    assert_eq!((info.compaction.is_none(), info.agent_session.as_deref()), (true, Some("old-1")), "nothing changed");
    assert!(files::index(&files::dir(&w.hub.store.files_dir(id))).unwrap().records.is_empty());
}

#[test]
fn the_next_digest_keeps_what_the_model_left_out_and_four_are_gathered_one_level_up() {
    let dir = scratch().join("digests");
    let journal = dir.join("../7.jsonl");
    let entries = |from: u64| -> Vec<nova_agent::wire::Entry> {
        (from..from + 14).map(|seq| nova_agent::wire::Entry { seq, at: 0, item: Item::user(format!("сообщение {seq}")) }).collect()
    };
    let made = || files::Made { by: "haiku".into(), at: 1_794_600_000_000, session: None };
    let mut after = 0;
    for round in 0..4 {
        let prepared = files::prepare(files::Job::Digest { entries: Some(entries(after + 1)), after }, &dir, &journal, &shape::DISPATCHER);
        let files::Prepared::Digest(piece) = &prepared else { panic!("a digest is asked") };
        assert_eq!(piece.before.is_empty(), round == 0);
        // The second answer forgets the open question.
        let answer = if round == 1 { DIGEST.replace("- [Q1] Когда перезапускать NovaOS (#3)\n", "") } else { DIGEST.to_string() };
        let (record, rollup) = files::write(&dir, &journal, prepared, &answer, made()).unwrap();
        assert_eq!(record.restored, u32::from(round == 1), "round {round}");
        assert_eq!(rollup, round == 3);
        after = record.to;
    }
    let second = std::fs::read_to_string(dir.join("L0-0002.md")).unwrap();
    assert!(second.contains(&format!("[Q1] Когда перезапускать NovaOS (#3) {KEPT_MARK}")) && second.contains("put back 1 (Q1)"), "{second}");
    // A digest that does not read gives way to the one before it, which tells up to its own end.
    let fourth = std::fs::read_to_string(dir.join("L0-0004.md")).unwrap();
    std::fs::write(dir.join("L0-0004.md"), "garbage").unwrap();
    assert_eq!(files::told(&dir, 4, &[]).map(|(_, upto)| upto), Some(42));
    std::fs::write(dir.join("L0-0004.md"), fourth).unwrap();
    let files::Prepared::Rollup(gather) = files::prepare(files::Job::Rollup, &dir, &journal, &shape::DISPATCHER) else { panic!("four to gather") };
    assert!(gather.prompt.contains("chronicles of 4") && gather.prompt.contains("обсудили сжатие"));
    let (top, more) = files::write(&dir, &journal, files::Prepared::Rollup(gather), "- всё о сжатии (#1–#56, digest 1–4)", made()).unwrap();
    assert_eq!((top.level, top.from, top.to, top.children.clone(), more), (1, 1, 56, vec![1, 2, 3, 4], false));
    let (told, upto) = files::told(&dir, 4, &["#9 «Сжатие» — working".into()]).unwrap();
    assert_eq!(upto, 56);
    assert!(told.contains("### #1–#56 (digest 5, level 1)\n- всё о сжатии") && !told.contains("(digest 2, level 0)"), "{told}");
    assert!(told.contains("[Q1] Когда перезапускать NovaOS") && told.contains("#9 «Сжатие» — working"));
    let little = files::Job::Digest { entries: Some(entries(57)[..3].to_vec()), after: 56 };
    assert!(matches!(files::prepare(little, &dir, &journal, &shape::DISPATCHER), files::Prepared::Nothing), "too little");
    std::fs::write(dir.join("index.json"), "{broken").unwrap();
    assert!(matches!(files::prepare(files::Job::Rollup, &dir, &journal, &shape::DISPATCHER), files::Prepared::Broken(_)), "never written over");
}

/// A dispatcher whose digest 1 was made and applied, as in the first test.
fn compacted(w: &mut World) -> u64 {
    let id = dispatcher(w);
    talk_for(w, id, 7, 130_000);
    w.later(policy::CALM);
    side_started(w);
    side_answers(w, id, DIGEST);
    assert!(w.hub.sessions[&id].info.handing.as_ref().is_some_and(|h| h.compacted == Some(1)), "applied");
    id
}

/// What the dispatcher's next new session is told first.
fn next_told(w: &mut World, id: u64) -> String {
    assert_eq!(w.ask(Request::say(id, "что дальше?")), Message::Ok);
    w.next();
    let fakes = w.fakes.lock().unwrap();
    assert_eq!(fakes.configs.last().unwrap().resume, None, "a new session");
    fakes.said.last().unwrap().clone()
}

#[test]
fn a_digest_that_does_not_read_tells_the_conversation_from_its_start_not_nothing() {
    for broken in ["L0-0001.md", "index.json"] {
        let mut w = World::new(scratch());
        let id = compacted(&mut w);
        let dir = files::dir(&w.hub.store.files_dir(id));
        std::fs::write(dir.join(broken), "{not a digest").unwrap();
        let first = next_told(&mut w, id);
        // #1588: the session's past was told by the digest alone, and the new session heard only what came after it.
        assert!(first.contains("вопрос 0: не трогай файл X") && first.contains("ответ 6"), "{broken}: {first}");
        assert!(first.ends_with("The user's message:\nчто дальше?"), "{first}");
    }
}

#[test]
fn an_answer_of_empty_sections_is_no_digest_and_the_session_goes_on() {
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 130_000);
    w.later(policy::CALM);
    side_started(&mut w);
    // Headings and nothing under them: no point, no chronicle, nothing a new session could hear.
    side_answers(&mut w, id, "## Decisions\n- none\n## Chronicle\n");
    let info = &w.hub.sessions[&id].info;
    assert_eq!((info.compaction.is_none(), info.agent_session.as_deref()), (true, Some("old-1")), "not applied: {:?}", info.handing);
    assert!(files::index(&files::dir(&w.hub.store.files_dir(id))).unwrap().records.is_empty(), "not written");
}

#[test]
fn a_digest_listed_but_not_recorded_in_the_session_is_not_made_again() {
    let mut w = World::new(scratch());
    let id = compacted(&mut w);
    let dir = files::dir(&w.hub.store.files_dir(id));
    let upto = files::index(&dir).unwrap().records[0].to;
    // The service fell between writing the list and the session's record of it.
    w.hub.sessions.get_mut(&id).unwrap().info.compaction = None;
    let voices = w.fakes.lock().unwrap().voices.len();
    w.hub.start_compaction(id, files::Job::Digest { entries: None, after: 0 });
    let asked = |w: &World| w.fakes.lock().unwrap().voices.len() > voices;
    wait_for(&mut w, "the digest's step", |w| w.hub.sessions[&id].compact.running.is_none() || asked(w));
    assert_eq!(w.fakes.lock().unwrap().voices.len(), voices, "no model asked to digest #1–#{upto} a second time");
    let made = w.hub.sessions[&id].info.compaction.clone().expect("the list's digest recorded");
    assert_eq!((made.digest, made.upto), (1, upto));
    assert_eq!(files::index(&dir).unwrap().records.len(), 1, "one digest of level 0 for those seqs");
}

#[test]
fn a_tasks_news_the_dispatcher_did_not_retell_is_in_what_the_digest_is_made_from() {
    let dir = scratch().join("digests");
    let journal = dir.join("../7.jsonl");
    let mut entries: Vec<nova_agent::wire::Entry> =
        (1..=14).map(|seq| nova_agent::wire::Entry { seq, at: 0, item: Item::user(format!("сообщение {seq}")) }).collect();
    entries.push(nova_agent::wire::Entry { seq: 15, at: 0, item: Item::said_by(nova_agent::wire::UPDATES, "Задача #12: PR 1448 влит") });
    let files::Prepared::Digest(piece) = files::prepare(files::Job::Digest { entries: Some(entries), after: 0 }, &dir, &journal, &shape::DISPATCHER) else {
        panic!("a digest is asked")
    };
    assert!(piece.prompt.contains("#15 **News of the tasks") && piece.prompt.contains("PR 1448 влит"), "{}", piece.prompt);
    assert!(piece.transcript.contains("PR 1448 влит"), "and in the stretch's file");
}

/// A real journal digested by hand, to look at what a model keeps
/// (`docs/system-brain/compaction.md`, «Проверка на настоящем журнале»):
/// `NOVA_DIGEST_JOURNAL=<a copy of agents/N.jsonl> NOVA_DIGEST_DIR=<dir>
/// [NOVA_DIGEST_AFTER=<seq>] cargo test -p nova-agentd -- --ignored a_real_journal`
/// writes the next piece's question to `<dir>/question.md`; with the
/// model's answer in `<dir>/answer.md` the next run writes the digest first.
#[test]
#[ignore = "reads a journal named by NOVA_DIGEST_JOURNAL, for a look by hand"]
fn a_real_journal_digested_by_hand() {
    let journal = std::path::PathBuf::from(std::env::var("NOVA_DIGEST_JOURNAL").expect("NOVA_DIGEST_JOURNAL"));
    let dir = std::path::PathBuf::from(std::env::var("NOVA_DIGEST_DIR").expect("NOVA_DIGEST_DIR"));
    let after: u64 = std::env::var("NOVA_DIGEST_AFTER").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let digests = dir.join("digests");
    let latest = files::index(&digests).unwrap().latest().map_or(after, |r| r.to.max(after));
    let job = || files::Job::Digest { entries: None, after: latest };
    if let Ok(answer) = std::fs::read_to_string(dir.join("answer.md")) {
        let made = files::Made { by: "by hand".into(), at: crate::hub::now_ms(), session: None };
        let (record, rollup) = files::write(&digests, &journal, files::prepare(job(), &digests, &journal, &shape::DISPATCHER), &answer, made).unwrap();
        std::fs::remove_file(dir.join("answer.md")).unwrap();
        let (n, from, to) = (record.n, record.from, record.to);
        eprintln!("written: digest {n} #{from}–#{to}, put back {}, doubtful {}, rollup due {rollup}", record.restored, record.doubtful);
        return;
    }
    match files::prepare(job(), &digests, &journal, &shape::DISPATCHER) {
        files::Prepared::Digest(piece) => {
            std::fs::write(dir.join("question.md"), &piece.prompt).unwrap();
            eprintln!("question: #{}–#{}, {} bytes, more: {}", piece.from, piece.to, piece.prompt.len(), piece.more);
        }
        _ => eprintln!("nothing to digest after #{latest}"),
    }
}

/// #1816: applying a digest stops the CLI, and a subagent it left in the
/// background with it. A calm moment waits for the subagent's end.
#[test]
fn a_subagent_in_the_background_holds_the_compaction_until_its_end() {
    use crate::hub::at_rest::tests::subagent;
    let mut w = World::new(scratch());
    let id = dispatcher(&mut w);
    talk_for(&mut w, id, 7, 130_000);
    from_main(&mut w, subagent(nova_agent::JobState::Running));
    assert_eq!(w.fakes.lock().unwrap().commands, 0, "no shell under the CLI");
    w.later(policy::CALM);
    assert!(w.hub.sessions[&id].compact.running.is_none(), "no digest made to be applied while the subagent runs");
    assert!(w.hub.sessions[&id].agent.is_some(), "its CLI is not stopped");
}
