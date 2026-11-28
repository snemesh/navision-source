// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::voices::Place;
use super::*;
use crate::hub::world::World;
use crate::journal::tests::scratch;
use nova_agent::{
    quick::QuickVoice,
    role_agents::RoleAgent,
    wire::{Request, Role},
    Autonomy, Event,
};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

/// A quick voice that answers what the test gives, and says where it was opened.
#[derive(Default)]
pub(super) struct Scripted {
    answers: Mutex<VecDeque<Result<String, String>>>,
    opened: Mutex<Vec<Place>>,
    pub(super) asked: Mutex<Vec<String>>,
    /// Places it cannot open (its CLI is not there).
    missing: Vec<Provider>,
    /// When given, each answer waits for the test's word on it.
    pub(super) gate: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

struct Said(Arc<Scripted>);

impl QuickVoice for Said {
    fn phrase(&mut self, prompt: &str) -> Result<String, String> {
        self.0.asked.lock().unwrap().push(prompt.into());
        if let Some(gate) = self.0.gate.lock().unwrap().as_ref() {
            let _ = gate.recv();
        }
        self.0.answers.lock().unwrap().pop_front().unwrap_or_else(|| Err("no answer scripted".into()))
    }
}

struct Opens(Arc<Scripted>);

impl Voices for Opens {
    fn open(&self, place: &Place) -> Result<Box<dyn QuickVoice>, String> {
        self.0.opened.lock().unwrap().push(place.clone());
        if self.0.missing.contains(&place.agent.provider) {
            return Err(format!("{} is not installed", place.agent.provider));
        }
        Ok(Box::new(Said(self.0.clone())))
    }
}

pub(super) fn world(answers: &[&str]) -> (World, Arc<Scripted>) {
    world_missing(answers, Vec::new())
}

fn world_missing(answers: &[&str], missing: Vec<Provider>) -> (World, Arc<Scripted>) {
    let mut w = World::new(scratch());
    let script = Arc::new(Scripted { answers: Mutex::new(answers.iter().map(|a| Ok(a.to_string())).collect()), missing, ..Scripted::default() });
    w.hub.set_quick_voices(Arc::new(Opens(script.clone())));
    (w, script)
}

pub(super) fn dispatcher(w: &mut World) -> u64 {
    match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

/// The quick phrases the window got since last asked.
pub(super) fn phrases(w: &World) -> Vec<(u64, u64, String)> {
    w.seen_rx
        .try_iter()
        .flat_map(|l| l.lines().map(String::from).collect::<Vec<_>>())
        .filter_map(|l| match serde_json::from_str(&l).unwrap() {
            Message::Quick { id, turn, text, .. } => Some((id, turn, text)),
            _ => None,
        })
        .collect()
}

pub(super) fn talk(w: &mut World, id: u64, on: bool, paused: bool) {
    assert_eq!(w.ask(Request::Talk { id, on, paused }), Message::Ok);
}

#[test]
fn a_window_that_talks_hears_a_phrase_and_the_one_it_said_goes_into_the_turn_and_the_journal() {
    let (mut w, script) = world(&["Так, про почту, сейчас гляну."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    assert_eq!(w.ask(Request::say(d, "что там с почтой?")), Message::Ok);
    w.next();
    assert_eq!(phrases(&w), [(d, 1, "Так, про почту, сейчас гляну.".to_string())], "whole, its full stop kept");
    let asked = script.asked.lock().unwrap().clone();
    assert!(asked[0].contains("Человек только что сказал:\nчто там с почтой?"), "{asked:?}");
    let opened = script.opened.lock().unwrap()[0].clone();
    assert_eq!((opened.agent.provider, opened.model.as_deref(), opened.effort.as_deref()), (Provider::CLAUDE, None, Some("low")), "Haiku, low effort");
    assert_eq!(opened.instead.map(|p| p.agent.provider), Some(Provider::CODEX), "Codex's fast model where Claude Code is not there");

    assert_eq!(w.ask(Request::QuickSaid { id: d, turn: 1, text: "Так, про почту, сейчас гляну.".into() }), Message::Ok);
    assert_eq!(w.fakes.lock().unwrap().notes, [note("Так, про почту, сейчас гляну.")], "the agent goes on from it");
    let kept = w.hub.sessions[&d].journal.entries().iter().any(|e| e.item == Item::Quick { text: "Так, про почту, сейчас гляну.".into(), noted: true });
    assert!(kept, "the journal keeps it");
    assert_eq!(w.hub.sessions[&d].talk.said, ["Так, про почту, сейчас гляну."], "the next is told not to repeat it");
}

#[test]
fn no_phrase_unless_a_window_talks_unpaused_with_the_quick_voice_on() {
    let (mut w, script) = world(&["Секунду, гляну…", "Секунду, гляну…", "Секунду, гляну…"]);
    let d = dispatcher(&mut w);
    w.ask(Request::say(d, "привет"));
    talk(&mut w, d, true, true);
    w.ask(Request::say(d, "это я не тебе"));
    talk(&mut w, d, true, false);
    w.models.lock().unwrap().quick_off = true;
    w.ask(Request::say(d, "что нового?"));
    w.models.lock().unwrap().quick_off = false;
    talk(&mut w, d, false, false);
    w.ask(Request::say(d, "а теперь?"));
    assert!(script.asked.lock().unwrap().is_empty(), "nobody talks, paused, off, ended");
    assert!(!w.next_for(std::time::Duration::from_millis(50)), "nothing asked, nothing comes");
    assert!(w.hub.sessions[&d].talk.worker.is_none(), "no thread when nobody talks");
    // A chat talks by its voice, not itself.
    let chat = w.create();
    assert!(matches!(w.ask(Request::Talk { id: chat, on: true, paused: false }), Message::Error { .. }));
}

#[test]
fn a_phrase_after_its_turn_is_not_given_and_an_old_one_not_kept() {
    let (mut w, script) = world(&["Ага, сейчас гляну…", "Хм, секунду…"]);
    let (release, gate) = std::sync::mpsc::channel();
    *script.gate.lock().unwrap() = Some(gate);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "сколько времени?"));
    // The agent answered before the phrase came in: its turn's end is taken first.
    w.agent(Event::TurnFinished { ok: true, error: None });
    assert_eq!(w.hub.sessions[&d].info.state, nova_agent::wire::State::Idle);
    release.send(()).unwrap();
    w.next();
    assert!(phrases(&w).is_empty(), "too late: the turn is over");
    assert_eq!(w.ask(Request::QuickSaid { id: d, turn: 7, text: "Хм, секунду…".into() }), Message::Ok);
    assert!(w.fakes.lock().unwrap().notes.is_empty(), "not this turn's");
    assert!(!w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(e.item, Item::Quick { .. })));
}

#[test]
fn a_phrase_said_as_the_answer_began_is_neither_noted_nor_journaled() {
    let (mut w, _) = world(&["Ага, сейчас гляну…"]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что с почтой?"));
    w.next();
    w.agent(Event::Text { id: "m".into(), delta: "Почта пуста.".into() });
    assert_eq!(w.ask(Request::QuickSaid { id: d, turn: 1, text: "Ага, сейчас гляну…".into() }), Message::Ok);
    assert!(w.fakes.lock().unwrap().notes.is_empty());
    assert!(!w.hub.sessions[&d].journal.entries().iter().any(|e| matches!(e.item, Item::Quick { .. })));
    assert_eq!(w.hub.sessions[&d].talk.said, ["Ага, сейчас гляну…"], "but the next phrase is told the person heard it");
}

#[test]
fn a_silent_or_failing_voice_says_nothing_and_a_gone_window_ends_the_talk() {
    let (mut w, script) = world(&["[молчу]"]);
    script.answers.lock().unwrap().push_back(Err("claude ended".into()));
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "ага"));
    w.next();
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "что с задачами?"));
    w.next();
    assert!(phrases(&w).is_empty(), "silence, not an error");
    w.hub.drop_client(w.client.id);
    assert!(w.hub.sessions[&d].talk.client.is_none() && w.hub.sessions[&d].talk.worker.is_none(), "its thread and CLI go");
}

#[test]
fn the_quick_voice_runs_where_roles_chose_and_codex_when_claude_code_is_not_there() {
    let (mut w, script) = world_missing(&["Ага, секунду…"], vec![Provider::CLAUDE]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что нового?"));
    w.next();
    let opened: Vec<Provider> = script.opened.lock().unwrap().iter().map(|p| p.agent.provider).collect();
    assert_eq!(opened, [Provider::CLAUDE, Provider::CODEX]);
    assert_eq!(phrases(&w).len(), 1);

    let mut m = RoleModels::default();
    m.agents.quick = Some(RoleAgent { agent: AgentRef::server(Provider::CLAUDE, "Шлюз"), fallback: None });
    m.quick.set(Provider::CLAUDE, Some("sonnet".into()));
    let place = w.hub.quick_place(d, &m, "test").unwrap();
    assert_eq!((place.agent.profile.as_deref(), place.model, place.effort, place.instead.is_none()), (Some("Шлюз"), None, None, true), "a server's own model");
    m.agents.quick = Some(RoleAgent { agent: AgentRef::login(Provider::CODEX, None), fallback: None });
    m.quick.set(Provider::CODEX, Some("gpt-6-luna".into()));
    m.efforts.quick.set(Provider::CODEX, Some("medium".into()));
    let place = w.hub.quick_place(d, &m, "test").unwrap();
    assert_eq!((place.agent.provider, place.model.as_deref(), place.effort.as_deref()), (Provider::CODEX, Some("gpt-6-luna"), Some("medium")));
}

#[test]
fn a_chats_voice_talks_too() {
    let (mut w, _) = world(&["Ага, про тесты, сейчас гляну…"]);
    let chat = w.create();
    let Message::Created { id: voice } = w.ask(Request::Companion { of: chat }) else { panic!() };
    assert_eq!(w.hub.sessions[&voice].info.role, Role::Companion);
    talk(&mut w, voice, true, false);
    w.ask(Request::say(voice, "как там тесты?"));
    w.next();
    assert_eq!(phrases(&w).len(), 1);
}

/// Claude Code takes no note in a turn: what the quick voice said for it
/// comes ahead of its next message, so the talk it remembers is the one heard.
#[test]
fn a_cli_that_takes_no_note_hears_the_phrase_ahead_of_its_next_message() {
    let (mut w, _) = world(&["Сейчас посмотрю почту."]);
    w.fakes.lock().unwrap().no_steer = true;
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что с почтой?"));
    w.next();
    assert_eq!(w.ask(Request::QuickSaid { id: d, turn: 1, text: "Сейчас посмотрю почту.".into() }), Message::Ok);
    assert!(w.fakes.lock().unwrap().notes.is_empty(), "not into the turn");
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "а календарь?"));
    let heard = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert_eq!(heard, nova_agent::quick::ahead(&[said_before("Сейчас посмотрю почту.")], "а календарь?"));
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "спасибо"));
    assert_eq!(w.fakes.lock().unwrap().said.last().map(String::as_str), Some("спасибо"), "told once");
}

/// Live 13.11 16:50 and 16:54: an answer came while the person talked and
/// was never said; the agent believed it said it. The window tells, and the
/// agent hears it ahead of the person's next words — sent, steered or the
/// tasks' news, whichever comes first — and the journal keeps the words alone.
#[test]
fn an_answer_the_person_did_not_hear_is_told_ahead_of_the_next_message() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    let answer = "Поручила проверку диалога отдельной задаче.";
    assert_eq!(w.ask(Request::Unheard { id: d, text: answer.into(), cut: false, rest: false }), Message::Ok);
    w.ask(Request::say(d, "проверку логики диалога поручи"));
    let heard = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert_eq!(heard, nova_agent::quick::ahead(&[unheard(answer, false)], "проверку логики диалога поручи"));
    let words = w.hub.sessions[&d].journal.entries().iter().rev().find_map(|e| match &e.item {
        Item::User { text, .. } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(words.as_deref(), Some("проверку логики диалога поручи"), "the journal keeps what was said");

    // While a turn runs, a CLI that takes notes (Codex) is told at once, in it.
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Остаток ответа.".into(), cut: true, rest: false }), Message::Ok);
    assert_eq!(w.fakes.lock().unwrap().notes, [unheard("Остаток ответа.", true)]);
    let steer = Request::Say { id: d, text: "подожди".into(), attachments: vec![], follow: nova_agent::follow::Follow::Steer,
        aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(steer), Message::Ok);
    assert_eq!(w.fakes.lock().unwrap().steered.last().map(String::as_str), Some("подожди"), "told once, not again");

    // One that takes none (Claude Code): the note waits in the journal for the message as it goes.
    w.fakes.lock().unwrap().no_steer = true;
    w.ask(Request::Unheard { id: d, text: "Ещё одно.".into(), cut: false, rest: false });
    let steer = Request::Say { id: d, text: "и это".into(), attachments: vec![], follow: nova_agent::follow::Follow::Steer,
        aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(steer), Message::Ok);
    w.agent(Event::TurnFinished { ok: true, error: None });
    let went = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert_eq!(went, nova_agent::quick::ahead(&[unheard("Ещё одно.", false)], "и это"), "queued, then sent with its note");
}

/// What is still to be told is read from the journal: a restart of the
/// service keeps it, a message journaled after it closes it, a note the
/// turn took is not told again.
#[test]
fn what_is_still_to_be_told_is_what_the_journal_holds_since_the_last_message() {
    let e = |seq: u64, item: Item| nova_agent::wire::Entry { seq, at: 0, item };
    let mut entries = vec![
        e(1, Item::user("что с почтой?")),
        e(2, Item::Quick { text: "Про почту, секунду.".into(), noted: false }),
        e(3, Item::Unheard { text: "Писем нет.".into(), cut: false, noted: false }),
        e(4, Item::Unheard { text: "Уже сказано в ходе.".into(), cut: true, noted: true }),
    ];
    assert_eq!(untold(&entries), [said_before("Про почту, секунду."), unheard("Писем нет.", false)]);
    entries.push(e(5, Item::said_by(nova_agent::wire::UPDATES, "[обновления задач] …")));
    assert!(untold(&entries).is_empty(), "the tasks' news took them");
    for n in 0..6 {
        entries.push(e(6 + n, Item::Unheard { text: format!("Ответ {n}."), cut: false, noted: false }));
    }
    let told = untold(&entries);
    assert_eq!((told.len(), told.last().cloned()), (UNTOLD, Some(unheard("Ответ 5.", false))), "the latest few, oldest first");
}

/// 14.11: the dispatcher's first tool is a fact; the talk's quick voice is
/// asked a second phrase on it, once a turn, only while the turn said nothing.
#[test]
fn the_first_tool_of_a_turn_that_said_nothing_is_asked_a_phrase_once() {
    let (mut w, script) = world(&["Поручу проверить диалог.", "Ставлю задачу на проверку диалога.", "Лишняя."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "поручи проверить диалог"));
    w.next();
    let start = nova_agent::Tool::Other { name: "dispatch · start_task".into(), input: serde_json::json!({"title": "Проверка диалога"}) };
    w.agent(Event::ToolStarted { id: "t1".into(), tool: start.clone() });
    w.next();
    let asked = script.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[1].contains("Диспетчер уже начал") && asked[1].contains("dispatch · start_task: Проверка диалога"), "{}", asked[1]);
    assert_eq!(phrases(&w).last().map(|p| p.2.as_str()), Some("Ставлю задачу на проверку диалога."));
    w.agent(Event::ToolStarted { id: "t2".into(), tool: start.clone() });
    assert_eq!(script.asked.lock().unwrap().len(), 2, "once a turn");
    // A turn that already said something is not told its tools.
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "и ещё одну"));
    w.next();
    w.agent(Event::Text { id: "m".into(), delta: "Сейчас.".into() });
    w.agent(Event::ToolStarted { id: "t3".into(), tool: start });
    assert_eq!(script.asked.lock().unwrap().len(), 3, "the third is the new turn's first phrase only");
}

/// 17.11, the analysis of a talk: the phrase on the first tool was told only the tool
/// (`$ rg …`, `dispatch · tasks`) — the person's words were replaced by it — and told the
/// person its own kitchen or the wrong act. It is told what the turn began with, as it was.
#[test]
fn the_phrase_on_what_was_started_is_told_what_the_turn_began_with() {
    let (mut w, script) = world(&["Секунду.", "Смотрю список задач."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "поручи задачу: анализ автопилота"));
    w.next();
    let list = nova_agent::Tool::Other { name: "dispatch · tasks".into(), input: serde_json::json!({}) };
    w.agent(Event::ToolStarted { id: "t1".into(), tool: list });
    w.next();
    let asked = script.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    let (words, act) = (asked[1].find("Человек только что сказал:\nпоручи задачу: анализ автопилота"), asked[1].find("Диспетчер уже начал"));
    assert!(words.is_some() && act.is_some() && words < act, "the words, then what was started: {}", asked[1]);
    assert!(asked[1].contains("dispatch · tasks"), "{}", asked[1]);
}

/// A turn the service keeps silent in (the tasks' round, a plan's step: no phrase is asked at
/// its start) is not told its tools either: `acted` and the turn number were left from the turn before.
#[test]
fn a_turn_not_asked_a_phrase_is_not_asked_one_on_its_first_tool() {
    let (mut w, script) = world(&["Секунду.", "Лишняя на инструмент.", "Лишняя."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "который час?"));
    w.next();
    w.agent(Event::TurnFinished { ok: true, error: None });
    assert_eq!(script.asked.lock().unwrap().len(), 1);
    // A round: sent to the agent, no `quick_ask` ([`Hub::deliver`] with `worth` false).
    let now = std::time::Instant::now();
    w.hub.say_as(d, "[обход задач]", &[], Some(nova_agent::wire::UPDATES), now).unwrap();
    let tool = nova_agent::Tool::Other { name: "dispatch · list_tasks".into(), input: serde_json::json!({}) };
    w.agent(Event::ToolStarted { id: "t1".into(), tool });
    assert_eq!(script.asked.lock().unwrap().len(), 1, "a round's tool is not a phrase's cause: {:?}", script.asked.lock().unwrap());
}

/// A phrase still on its way when the next message (a round) began is not given to the window in it.
#[test]
fn a_phrase_of_the_turn_before_is_not_given_in_a_turn_the_service_keeps_silent_in() {
    let (mut w, script) = world(&["Ага, сейчас гляну…"]);
    let (release, gate) = std::sync::mpsc::channel();
    *script.gate.lock().unwrap() = Some(gate);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "сколько времени?"));
    w.agent(Event::TurnFinished { ok: true, error: None });
    let now = std::time::Instant::now();
    w.hub.say_as(d, "[обход задач]", &[], Some(nova_agent::wire::UPDATES), now).unwrap();
    assert_eq!(w.hub.sessions[&d].info.state, nova_agent::wire::State::Working);
    release.send(()).unwrap();
    w.next();
    assert!(phrases(&w).is_empty(), "the phrase was of the person's words, not of the round");
}

/// The person heard the first phrase while the agent's first tool began the second's turn: its
/// `QuickSaid` is still of this message and goes into the journal.
#[test]
fn the_first_phrase_said_after_the_first_tool_began_is_kept() {
    let (mut w, _) = world(&["Гляну.", "Ставлю задачу."]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "поручи проверку"));
    w.next();
    let start = nova_agent::Tool::Other { name: "dispatch · start_task".into(), input: serde_json::json!({"title": "Проверка"}) };
    w.agent(Event::ToolStarted { id: "t1".into(), tool: start });
    w.next();
    assert_eq!(w.ask(Request::QuickSaid { id: d, turn: 1, text: "Гляну.".into() }), Message::Ok);
    let kept = w.hub.sessions[&d].journal.entries().iter().any(|e| e.item == Item::Quick { text: "Гляну.".into(), noted: true });
    assert!(kept, "its turn is this message's, though the latest is the tool's");
}

/// #1402, Claude Code: the person's new words waited for the turn's end
/// while the turn wrote on, unheard. The service journals that rest itself
/// as the turn ends, so the waiting words go with the note ahead of them;
/// the window's own word for the same text, a moment later, is no second note.
#[test]
fn the_rest_of_a_turn_silenced_by_new_words_goes_ahead_of_the_words_that_waited() {
    let (mut w, _) = world(&[]);
    w.fakes.lock().unwrap().no_steer = true;
    let d = dispatcher(&mut w);
    w.ask(Request::say(d, "что нового?"));
    w.agent(Event::Text { id: "m".into(), delta: "Сначала о сборке.".into() });
    assert_eq!(w.ask(Request::Unheard { id: d, text: String::new(), cut: false, rest: true }), Message::Ok);
    let follow = nova_agent::follow::Follow::Queue;
    let queued = Request::Say { id: d, text: "а что с тестами?".into(), attachments: vec![], follow, aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(queued), Message::Ok);
    // The same message goes on: the journal keeps it as the one entry the mark stood in.
    w.agent(Event::Text { id: "m".into(), delta: " Задача про **звук** закончила, исправление влито и ждёт установки.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    let went = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    let rest = "Задача про **звук** закончила, исправление влито и ждёт установки.";
    assert_eq!(went, nova_agent::quick::ahead(&[unheard(rest, false)], "а что с тестами?"), "the note goes with the words that waited");
    // The window, seeing the turn's end, names the same text as it would have been spoken.
    let spoken = "Задача про звук закончила, исправление влито и ждёт установки.";
    assert_eq!(w.ask(Request::Unheard { id: d, text: spoken.into(), cut: false, rest: false }), Message::Ok);
    let notes = w.hub.sessions[&d].journal.entries().iter().filter(|e| matches!(e.item, Item::Unheard { .. })).count();
    assert_eq!(notes, 1, "not journaled twice");
    // A turn nobody silenced leaves nothing.
    w.agent(Event::Text { id: "m3".into(), delta: "Тесты прошли.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    assert_eq!(w.hub.sessions[&d].journal.entries().iter().filter(|e| matches!(e.item, Item::Unheard { .. })).count(), 1);
}

/// #1402, Codex: a note given into the turn as it ended is refused there
/// and dropped; the journal says `noted`, and nothing of the agent's
/// follows it. Such a note is told again ahead of the next message; one
/// the agent went on after is not.
#[test]
fn a_note_the_agent_did_not_go_on_after_is_told_ahead_of_the_next_message() {
    let e = |seq: u64, item: Item| nova_agent::wire::Entry { seq, at: 0, item };
    let text = |seq: u64| e(seq, Item::Agent { event: Event::Text { id: "m".into(), delta: "Дальше.".into() } });
    let lost = vec![
        e(1, Item::user("что нового?")),
        text(2),
        e(3, Item::Unheard { text: "Остаток.".into(), cut: true, noted: true }),
        e(4, Item::Agent { event: Event::TurnFinished { ok: true, error: None } }),
    ];
    assert_eq!(untold(&lost), [unheard("Остаток.", true)], "the turn ended on it: told again");
    let taken = vec![e(1, Item::user("что нового?")), e(2, Item::Unheard { text: "Остаток.".into(), cut: true, noted: true }), text(3)];
    assert!(untold(&taken).is_empty(), "the agent went on after it");
    let running = vec![e(1, Item::user("что нового?")), e(2, Item::Quick { text: "Секунду.".into(), noted: true })];
    assert!(untold(&running).is_empty(), "the turn still runs: the note is with the agent");
    let quick = [running, vec![e(3, Item::Agent { event: Event::TurnFinished { ok: true, error: None } })]].concat();
    assert_eq!(untold(&quick), [said_before("Секунду.")]);
    // More of the message the note interrupted is no step of the agent: the note was not taken.
    let mid = vec![
        e(1, Item::user("что нового?")),
        text(2),
        e(3, Item::Unheard { text: "Остаток.".into(), cut: true, noted: true }),
        text(4),
        e(5, Item::Agent { event: Event::TurnFinished { ok: true, error: None } }),
    ];
    assert_eq!(untold(&mid), [unheard("Остаток.", true)], "the same message went on and the turn ended");
    let next = [mid[..4].to_vec(), vec![e(5, Item::Agent { event: Event::Text { id: "m2".into(), delta: "Понял.".into() } })]].concat();
    assert!(untold(&next).is_empty(), "another message: the agent took the note");
}

/// Only the service's own note of a turn's rest makes the window's word a
/// repeat, and once: an answer said again and unheard again is told again.
#[test]
fn an_answer_said_again_and_unheard_again_is_told_again() {
    let (mut w, _) = world(&[]);
    w.fakes.lock().unwrap().no_steer = true;
    let d = dispatcher(&mut w);
    let notes = |w: &World| w.hub.sessions[&d].journal.entries().iter().filter(|e| matches!(e.item, Item::Unheard { .. })).count();
    let answer = "Исправление влито и ждёт установки.";
    assert_eq!(w.ask(Request::Unheard { id: d, text: answer.into(), cut: false, rest: false }), Message::Ok);
    assert_eq!(w.ask(Request::Unheard { id: d, text: answer.into(), cut: false, rest: false }), Message::Ok);
    assert_eq!(notes(&w), 2, "the window's two notes are two notes");
    // A rest the service noted itself is a repeat once, and no longer after new words.
    w.ask(Request::say(d, "что нового?"));
    assert_eq!(w.ask(Request::Unheard { id: d, text: String::new(), cut: false, rest: true }), Message::Ok);
    w.agent(Event::Text { id: "m".into(), delta: answer.into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    assert_eq!(notes(&w), 3);
    assert_eq!(w.ask(Request::Unheard { id: d, text: answer.into(), cut: false, rest: false }), Message::Ok);
    assert_eq!(notes(&w), 3, "the window's word for the same rest");
    assert_eq!(w.ask(Request::Unheard { id: d, text: answer.into(), cut: false, rest: false }), Message::Ok);
    assert_eq!(notes(&w), 4, "said again and unheard again");
}

/// Live 14.11, five phrases: the person spoke again while the phrase on
/// their words before was being made; it was said after the new words, as
/// an answer to them.
#[test]
fn a_phrase_on_what_the_person_has_spoken_after_is_not_given() {
    let (mut w, script) = world(&["Про почту, секунду.", "Про календарь, секунду."]);
    let (release, gate) = std::sync::mpsc::channel();
    *script.gate.lock().unwrap() = Some(gate);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что там с почтой?"));
    let about = w.hub.sessions[&d].talk.about;
    assert_eq!(Some(about), w.hub.sessions[&d].journal.entries().last().map(|e| e.seq), "the phrase is on these words");
    // New words go into the turn under way: no turn of their own, the same phrase still on its way.
    let follow = nova_agent::follow::Follow::Steer;
    let steer = Request::Say { id: d, text: "нет, сначала календарь".into(), attachments: vec![], follow, aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(steer), Message::Ok);
    assert_eq!(w.hub.sessions[&d].info.state, nova_agent::wire::State::Working);
    release.send(()).unwrap();
    w.next();
    assert!(phrases(&w).is_empty(), "out of date: the person said something else since");
    // A phrase asked for the next words is given, with what it is on.
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "ну что там?"));
    release.send(()).unwrap();
    w.next();
    let given: Vec<Message> = w.seen_rx.try_iter().flat_map(|l| l.lines().map(|l| serde_json::from_str(l).unwrap()).collect::<Vec<Message>>()).collect();
    let about = w.hub.sessions[&d].talk.about;
    assert!(given.iter().any(|m| matches!(m, Message::Quick { about: a, text, .. } if *a == about && text == "Про календарь, секунду.")), "{given:?}");
}

/// 14.11: the quick voice said «ждёт вашего ответа» of what the list of
/// decisions did not hold (a wait put off, an ask to archive), and knew
/// nothing of a chat of the user's own that did wait.
#[test]
fn what_the_person_waits_on_is_what_the_list_of_decisions_holds() {
    const T0: i64 = 1_800_000_000_000;
    let (mut w, _) = world(&[]);
    let start = w.now;
    w.hub.set_snooze_clock(Arc::new(move |now| T0 + now.duration_since(start).as_millis() as i64));
    let d = dispatcher(&mut w);
    assert!(w.hub.known(d).is_empty());
    // A chat the user started themselves ends its turn asking: its dispatcher looks after it.
    let chat = w.create();
    assert_eq!(w.ask(Request::say(chat, "дай имена подпискам")), Message::Ok);
    let voice = w.fakes.lock().unwrap().speak.clone().unwrap();
    let asked = "Имена подписок сделаны, тесты зелёные.\n\nЧтобы дошло до сеанса, нужен PR с меткой train. Влить его? Жду вашего решения.";
    for event in [Event::Text { id: "m".into(), delta: asked.into() }, Event::TurnFinished { ok: true, error: None }] {
        voice.send(event).unwrap();
        w.next();
    }
    let listed = |w: &mut World| match w.ask(Request::Decisions) {
        Message::Decisions { decisions } => decisions.into_iter().filter(|d| d.active()).map(|d| d.id).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(listed(&mut w), [chat]);
    let known = w.hub.known(d);
    assert!(known.len() == 1 && known[0].contains("ждёт ответа человека: «") && known[0].contains("Влить его?"), "{known:?}");
    // Put off: in the list as put off, and nothing the quick voice may call a wait.
    assert_eq!(w.ask(Request::Snooze { id: chat, until: Some(T0 + 3_600_000) }), Message::Ok);
    assert!(listed(&mut w).is_empty());
    assert!(w.hub.known(d).is_empty(), "{:?}", w.hub.known(d));
    // The dispatcher's own ask to archive is a card of its session and no wait.
    let quiet = w.create();
    let tools = w.client.clone().behind(crate::doors::Door::Dispatcher);
    assert!(matches!(w.ask_as(&tools, Request::AskArchive { id: d, tasks: vec![quiet] }), Message::ArchiveAsked { .. }));
    assert!(!w.hub.sessions[&d].brief().pending.is_empty(), "the card is there");
    assert!(w.hub.known(d).is_empty(), "{:?}", w.hub.known(d));
}

/// 15.11 (chat 195): the talk turned off mid-answer told the service
/// nothing, and the agent believed every word said. Now the window says what
/// was not heard and that the turn's rest will not be — and that mark
/// outlives the talk going off, so what the turn writes after it is the
/// agent's to hear with the person's next words, not old sound replayed.
#[test]
fn the_rest_of_a_turn_the_talk_was_turned_off_over_goes_ahead_of_the_next_words() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что нового?"));
    // The quick voice's answer: none.
    w.next();
    w.agent(Event::Text { id: "m".into(), delta: "Сначала о сборке.".into() });
    // Turned off: the window tells what it was saying, then goes.
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Сначала о сборке.".into(), cut: true, rest: true }), Message::Ok);
    talk(&mut w, d, false, false);
    w.agent(Event::Text { id: "m".into(), delta: " Задача про звук ждёт вашего ответа.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "я вернулся"));
    let went = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert!(went.contains("Задача про звук ждёт вашего ответа."), "the turn's rest is told: {went}");
    assert!(went.ends_with("я вернулся"), "{went}");
}

/// Off and on again in the same turn (#1717): what was written while it was off is not heard, what comes after is —
/// the agent is told only the first as unheard.
#[test]
fn on_again_in_the_same_turn_what_comes_after_is_heard() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что нового?"));
    w.next();
    w.agent(Event::Text { id: "m".into(), delta: "Сначала о сборке.".into() });
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Сначала о сборке.".into(), cut: true, rest: true }), Message::Ok);
    talk(&mut w, d, false, false);
    w.agent(Event::Text { id: "m".into(), delta: " Сборка зелёная.".into() });
    talk(&mut w, d, true, false);
    w.agent(Event::Text { id: "m2".into(), delta: "Задача про звук ждёт.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "дальше"));
    let went = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert!(went.contains("Сборка зелёная."), "written while off: unheard: {went}");
    assert!(!went.contains("Задача про звук ждёт."), "heard once on again: {went}");
    assert!(went.ends_with("дальше"), "{went}");
}

/// Off and on again with nothing written meanwhile: nothing is told as unheard.
#[test]
fn on_again_before_anything_more_tells_nothing_unheard() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что нового?"));
    w.next();
    w.agent(Event::Text { id: "m".into(), delta: "Сначала о сборке.".into() });
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Сначала о сборке.".into(), cut: true, rest: true }), Message::Ok);
    talk(&mut w, d, false, false);
    talk(&mut w, d, true, false);
    w.agent(Event::Text { id: "m".into(), delta: " Задача про звук ждёт.".into() });
    w.agent(Event::TurnFinished { ok: true, error: None });
    w.ask(Request::say(d, "дальше"));
    let went = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert!(!went.contains("Задача про звук ждёт."), "{went}");
}

/// #2177: the gap is kept with the session, not read from the journal's window in memory — empty after the service
/// restarts, and without the person's words once enough was written since: after the longest breaks no note came.
#[test]
fn the_gap_is_told_when_the_journals_window_no_longer_holds_their_words() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что с ревью?"));
    w.next();
    w.agent(Event::TurnFinished { ok: true, error: None });
    let slot = w.hub.sessions.get_mut(&d).unwrap();
    assert!(slot.journal.unload(), "as after a restart of the service: nothing of the journal in memory");
    assert!(slot.journal.seen().is_empty());
    let notes = w.hub.missed(d, true, crate::hub::now_ms() + 3 * 60 * 60_000);
    assert!(notes.first().is_some_and(|n| n.starts_with("[NovaOS: the user's words to you before these were 3 h ago")), "{notes:?}");
}

/// #2177: a phrase said two minutes after the one before waited twenty for the turn's end. The person was not away:
/// the gap is counted to when they said it, not to the moment it goes to the agent.
#[test]
fn a_phrase_that_waited_in_the_queue_is_measured_from_when_it_was_said() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "собери релиз"));
    w.next();
    let say = |text: &str| Request::Say { id: d, text: text.into(), attachments: Vec::new(), follow: nova_agent::follow::Follow::Queue,
        aside: None, reaction: None, heard: false };
    assert_eq!(w.ask(say("и тесты прогони")), Message::Ok);
    // The turn ran twenty minutes: both phrases were said that long ago.
    let slot = w.hub.sessions.get_mut(&d).unwrap();
    let long_ago = crate::hub::now_ms() - 20 * 60_000;
    slot.info.person_at = Some(long_ago);
    let n = slot.info.queued[0].n;
    slot.later.at.insert(n, long_ago + 2 * 60_000);
    w.agent(Event::TurnFinished { ok: true, error: None });
    let went = w.fakes.lock().unwrap().said.last().cloned().unwrap();
    assert!(went.contains("и тесты прогони"), "the queued phrase went: {went}");
    assert!(!went.contains("the user's words to you before these were"), "said two minutes after: no gap: {went}");
    assert_eq!(w.hub.sessions[&d].info.person_at, Some(long_ago + 2 * 60_000), "their last words are from when they were said");
}

/// The person back in a voice talk after a break, an answer of the agent's unheard: the agent hears how long they
/// were away, then the unheard answer with how to tell it again, then their words — in that order, from the journal
/// (the 2026-11-16 eval of #1744 built them the other way round).
#[test]
fn back_after_a_break_the_agent_hears_the_gap_then_what_it_missed_then_the_words() {
    let (mut w, _) = world(&[]);
    let d = dispatcher(&mut w);
    talk(&mut w, d, true, false);
    w.ask(Request::say(d, "что с ревью?"));
    w.next();
    w.agent(Event::TurnFinished { ok: true, error: None });
    let answer = "Ревью повтора озвучки готово, PR 1710 влит.";
    assert_eq!(w.ask(Request::Unheard { id: d, text: answer.into(), cut: false, rest: false }), Message::Ok);
    let later = crate::hub::now_ms() + 40 * 60_000;
    let notes = w.hub.missed(d, true, later);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].starts_with("[NovaOS: the user's words to you before these were 40 min ago"), "the gap first: {notes:?}");
    assert_eq!(notes[1], unheard(answer, false), "then what it missed, closest to the words");
    assert!(notes[1].contains("its gist in one short sentence of your own, not these words"), "{}", notes[1]);
    assert_eq!(w.hub.missed(d, false, later), [unheard(answer, false)], "the tasks' news is no word of the person's: no gap");
}
