// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::repeat::REPEATS;
use crate::{
    doors::Door,
    hub::{
        rounds::LATEST,
        world::{approval, World},
    },
    journal::tests::scratch,
};
use nova_agent::{
    decisions::{Decision, Source},
    wire::{Message, Request, SessionInfo, State},
    Autonomy, Event,
};
use std::{
    sync::{mpsc::Sender, Arc},
    time::Duration,
};

/// How chat 377 ended its turn on 2026-11-14, with words the reader is sure of.
const ASKED: &str = "Имена подписок сделаны, тесты зелёные.\n\nЧтобы дошло до сеанса, нужен PR с меткой train. Влить его? Жду вашего решения.";
const QUESTION: &str = "Чтобы дошло до сеанса, нужен PR с меткой train. Влить его? Жду вашего решения.";

fn dispatcher(w: &mut World, project: Option<&str>) -> u64 {
    match w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: project.map(String::from) }) {
        Message::Created { id } => id,
        other => panic!("{other:?}"),
    }
}

/// A chat the user started themselves, told `text`, and its agent's voice.
fn users_chat(w: &mut World, text: &str) -> (u64, Voice) {
    let id = w.create();
    assert_eq!(w.ask(Request::say(id, text)), Message::Ok);
    (id, Voice(w.fakes.lock().unwrap().speak.clone().unwrap()))
}

/// One agent, whichever started after it.
struct Voice(Sender<Event>);

impl Voice {
    fn says(&self, w: &mut World, event: Event) {
        self.0.send(event).unwrap();
        w.next();
    }

    fn answers(&self, w: &mut World, text: &str) {
        self.says(w, Event::Text { id: format!("m{}", text.len()), delta: text.into() });
        self.says(w, Event::TurnFinished { ok: true, error: None });
    }
}

fn info(w: &World, id: u64) -> SessionInfo {
    w.hub.list().into_iter().find(|i| i.id == id).unwrap()
}

/// What the dispatcher's agent was told by the service.
fn told(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.starts_with(nova_agent::words::updates())).cloned().collect()
}

/// The dispatcher's agent (the latest started) ends its turn.
fn dispatcher_done(w: &mut World) {
    w.agent(Event::TurnFinished { ok: true, error: None });
}

fn decisions(w: &mut World, door: Door) -> Vec<Decision> {
    let client = w.client.clone().behind(door);
    match w.ask_as(&client, Request::Decisions) {
        Message::Decisions { decisions } => decisions,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_chat_the_user_started_that_ends_asking_waits_and_its_dispatcher_hears_it() {
    // 377 and 374: the user's own chats, left to work, slept on a question nobody was told of.
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "дай имена подпискам");
    voice.answers(&mut w, ASKED);
    let now = info(&w, chat);
    assert_eq!((now.state, now.asks.as_deref(), now.parent), (State::Idle, Some(QUESTION), None));
    assert!(now.waits_for_user(), "«Ждут вас» in the window, not «Готово»");
    assert_eq!(w.hub.overseer(chat), Some(d));
    let heard = told(&w);
    assert_eq!(heard.len(), 1, "{heard:?}");
    let line = &heard[0];
    assert!(line.contains(&format!("Задача {chat} ")) && line.contains("ждёт ответа человека: «") && line.contains("это чат человека"), "{line}");
    // One answer says what waits, without reading every chat.
    let list = decisions(&mut w, Door::Dispatcher);
    assert_eq!(list.len(), 1);
    let one = &list[0];
    assert_eq!((one.id, one.source, one.text.as_str(), one.yours, one.deferred, one.approval.as_deref()), (chat, Source::Words, QUESTION, false, None, None));
    assert!(decisions(&mut w, Door::Full)[0].yours, "the user answers their own chat");
    // The user's answer ends the wait.
    assert_eq!(w.ask(Request::say(chat, "да, вливай")), Message::Ok);
    assert!(decisions(&mut w, Door::Full).is_empty());
    assert_eq!(info(&w, chat).asks, None);
}

#[test]
fn a_projects_dispatcher_hears_of_the_users_chat_in_its_project() {
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(nova_agent::projects::MemoryStore::default()));
    let folder = std::env::temp_dir().join(format!("nova-decisions-{}", std::process::id())).to_string_lossy().into_owned();
    std::fs::create_dir_all(&folder).unwrap();
    let project = nova_agent::projects::Project { name: "NovaOS".into(), folders: vec![folder.clone()], ..Default::default() };
    let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(project) }) else { panic!() };
    let d = dispatcher(&mut w, Some(&project.id));
    let (provider, autonomy) = (nova_agent::Provider::CLAUDE, Autonomy::Auto);
    let create = Request::Create { provider, cwd: folder.clone(), model: None, autonomy, profile: None, role: Default::default(), parent: None };
    let Message::Created { id: chat } = w.ask(create) else { panic!() };
    let before = w.fakes.lock().unwrap().voices.len();
    assert_eq!(w.ask(Request::say(chat, "почини разрыв сообщений")), Message::Ok);
    // Its own agent: its dispatcher, told of the new work, may start after it.
    let voice = Voice(w.fakes.lock().unwrap().voices[before].clone());
    // Its dispatcher heard of the new work first, and is done with it.
    dispatcher_done(&mut w);
    voice.answers(&mut w, "Все четыре правки в одной ветке.\n\nОткрыть PR? Службу перезапущу только после вашего «да».");
    w.later(crate::hub::updates::GAP);
    assert_eq!(w.hub.overseer(chat), Some(d), "the project's dispatcher looks after it");
    assert!(told(&w).iter().any(|l| l.contains(&format!("Задача {chat} ")) && l.contains("ждёт ответа человека")), "{:?}", told(&w));
    assert_eq!(decisions(&mut w, Door::Dispatcher).iter().map(|d| d.id).collect::<Vec<_>>(), [chat]);
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn a_wait_is_told_again_in_a_few_rounds_and_then_wakes_nobody_until_answered() {
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    assert_eq!(told(&w).len(), 1, "its news");
    for round in 0..REPEATS {
        dispatcher_done(&mut w);
        assert!(w.hub.rounds_deadline().is_some(), "round {round}: a wait keeps the rounds going, though no task is at work");
        w.later(LATEST);
        let last = told(&w).pop().unwrap();
        assert_eq!(told(&w).len(), 2 + round as usize, "{last}");
        assert!(last.contains(nova_agent::words::round()) && last.contains(&format!("Задача {chat} ")) && last.contains("ждёт ответа человека"), "{last}");
        assert_eq!(last.contains("уже сказано в обходах"), round > 0, "{last}");
    }
    dispatcher_done(&mut w);
    assert_eq!(w.hub.rounds_deadline(), None, "told {REPEATS} rounds: no round for it alone");
    w.later(LATEST * 3);
    assert_eq!(told(&w).len(), 1 + REPEATS as usize, "nobody is woken for it any more");
    // It is not forgotten: the list and the window keep it until answered.
    let list = decisions(&mut w, Door::Dispatcher);
    assert_eq!(list.iter().map(|d| (d.id, d.told)).collect::<Vec<_>>(), [(chat, REPEATS)]);
    assert!(info(&w, chat).waits_for_user());
}

#[test]
fn a_chat_the_user_has_open_is_told_at_the_next_round_if_it_still_waits() {
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    assert!(matches!(w.ask(Request::Attach { id: chat, after: 0 }), Message::Attached { .. } | Message::Ok), "the window shows it");
    voice.answers(&mut w, ASKED);
    assert!(told(&w).is_empty(), "the user sees it themselves: the dispatcher is not woken at once");
    assert!(w.hub.rounds_deadline().is_some(), "but a round is due");
    w.later(LATEST);
    assert!(told(&w).pop().is_some_and(|l| l.contains(&format!("Задача {chat} ")) && l.contains("это чат человека")), "{:?}", told(&w));
    // Answered before a round: nothing is told.
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    w.ask(Request::Attach { id: chat, after: 0 });
    voice.answers(&mut w, ASKED);
    assert_eq!(w.ask(Request::say(chat, "да")), Message::Ok);
    voice.answers(&mut w, "Влито, PR 1500.");
    w.later(LATEST);
    assert!(told(&w).is_empty(), "{:?}", told(&w));
}

#[test]
fn only_an_answer_ends_a_wait_and_a_turn_of_the_agents_own_tells_nothing_twice() {
    let mut w = World::new(scratch());
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    dispatcher_done(&mut w);
    let heard = told(&w).len();
    // A background job ended: the CLI starts a turn of its own and has nothing to say.
    voice.says(&mut w, Event::TurnStarted);
    assert!(!info(&w, chat).waits_for_user(), "at work");
    voice.answers(&mut w, nova_agent::wire::SILENT);
    assert_eq!(info(&w, chat).asks.as_deref(), Some(QUESTION), "nobody answered: it still waits");
    // No words at all: the brief's answer is still the one that asked, and it must not be news again.
    voice.says(&mut w, Event::TurnStarted);
    voice.says(&mut w, Event::ToolStarted { id: "c".into(), tool: nova_agent::Tool::Command { command: "gh pr checks".into(), cwd: None } });
    voice.says(&mut w, Event::TurnFinished { ok: true, error: None });
    assert!(info(&w, chat).waits_for_user());
    w.later(crate::hub::updates::GAP * 2);
    assert_eq!(told(&w).len(), heard, "neither turn is told again: {:?}", told(&w));
    // It went on and reported: the question still waits — the user never answered it.
    voice.says(&mut w, Event::TurnStarted);
    voice.answers(&mut w, "Фоновая сборка завершилась, всё зелёное.");
    assert_eq!(info(&w, chat).asks.as_deref(), Some(QUESTION), "a report is no answer");
    // A new question takes its place.
    voice.says(&mut w, Event::TurnStarted);
    voice.answers(&mut w, "Сборка упала на clippy.\n\nЧинить ли здесь? Жду вашего решения.");
    assert!(info(&w, chat).asks.as_deref().is_some_and(|q| q.contains("Чинить ли здесь")), "{:?}", info(&w, chat).asks);
    // A failed turn hides no error behind the question it kept.
    voice.says(&mut w, Event::TurnStarted);
    voice.says(&mut w, Event::TurnFinished { ok: false, error: Some("API Error: 529".into()) });
    assert!(info(&w, chat).waits_for_user());
    assert!(w.hub.sessions[&chat].update_line().contains("529"), "{}", w.hub.sessions[&chat].update_line());
    // The user's word ends it.
    assert_eq!(w.ask(Request::say(chat, "чини здесь")), Message::Ok);
    voice.answers(&mut w, "Починил.");
    assert_eq!(info(&w, chat).asks, None);
}

#[test]
fn the_services_own_word_to_a_task_answers_nothing() {
    // Its dispatcher's task asked; then the service woke it with its own news (a
    // returned pull request, its subtasks' lines): that is no answer of a person's.
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let (provider, autonomy) = (nova_agent::Provider::CLAUDE, Autonomy::Auto);
    let create = Request::Create { provider, cwd, model: None, autonomy, profile: None, role: Default::default(), parent: Some(d) };
    let Message::Created { id: t } = w.ask(create) else { panic!() };
    assert_eq!(w.ask(Request::say(t, "доделай PR")), Message::Ok);
    let voice = Voice(w.fakes.lock().unwrap().speak.clone().unwrap());
    voice.answers(&mut w, ASKED);
    w.hub.say_as(t, "[поезд]\nPR 1500 снят: конфликт.", &[], Some("train"), w.now).unwrap();
    assert_eq!(info(&w, t).state, State::Working);
    voice.answers(&mut w, nova_agent::wire::SILENT);
    assert_eq!(info(&w, t).asks.as_deref(), Some(QUESTION), "the service's word answered nothing");
    // The person answers in its chat (off autopilot the dispatcher's word is refused, #1782): answered.
    let tools = w.client.clone().behind(Door::Dispatcher);
    assert!(matches!(w.ask_as(&tools, Request::say(t, "Человек сказал: вливай.")), Message::Error { .. }));
    assert_eq!(w.ask(Request::say(t, "вливай")), Message::Ok);
    assert_eq!(info(&w, t).asks, None);
}

#[test]
fn a_wait_answered_before_the_dispatcher_could_hear_is_never_told() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    // The user talks to the dispatcher: it works and hears nothing meanwhile.
    assert_eq!(w.ask(Request::say(d, "как дела?")), Message::Ok);
    let dispatcher_voice = Voice(w.fakes.lock().unwrap().speak.clone().unwrap());
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    assert!(w.hub.sessions[&d].updates.has(chat), "queued for the dispatcher");
    assert_eq!(w.ask(Request::say(chat, "да, вливай")), Message::Ok);
    dispatcher_voice.says(&mut w, Event::TurnFinished { ok: true, error: None });
    w.later(crate::hub::updates::GAP * 2);
    assert!(told(&w).is_empty(), "the user answered meanwhile: {:?}", told(&w));
    assert!(!w.hub.sessions[&d].updates.has(chat));
}

#[test]
fn a_card_of_the_users_chat_is_told_at_a_round_and_the_dispatchers_pace_stays() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let tools = w.client.clone().behind(Door::Dispatcher);
    assert_eq!(w.ask_as(&tools, Request::CheckBack { id: d, minutes: 0, reason: String::new() }), Message::Ok);
    let (chat, voice) = users_chat(&mut w, "поставь docker");
    voice.says(&mut w, approval("a1"));
    assert!(told(&w).is_empty(), "the user is likely at it: no turn of the dispatcher per card");
    assert_eq!(w.hub.rounds_deadline(), Some(w.now + crate::hub::rounds::FALLBACK), "a round looks whether it still waits");
    // Allowed meanwhile: the round has nothing to tell.
    assert_eq!(w.ask(Request::Answer { id: chat, approval: "a1".into(), decision: nova_agent::Decision::Allow }), Message::Ok);
    w.later(LATEST);
    assert!(told(&w).is_empty(), "{:?}", told(&w));
    // One that still waits is told then, as the user's own to answer.
    voice.says(&mut w, approval("a2"));
    w.later(LATEST);
    let last = told(&w).pop().expect("the round tells it");
    assert!(last.contains(&format!("Задача {chat} ")) && last.contains("ждёт разрешения") && last.contains("это чат человека"), "{last}");
}

#[test]
fn a_chat_on_another_model_server_keeps_its_words_there() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "тайный план");
    voice.answers(&mut w, "Тайный план готов.\n\nВлить тайный план? Жду вашего решения.");
    dispatcher_done(&mut w);
    // As if it ran on the user's own model server (a profile is resolved by the keyring, not here).
    w.hub.sessions.get_mut(&chat).unwrap().info.profile = Some("Local agent".into());
    let line = w.hub.line_for(d, &w.hub.sessions[&chat]);
    assert!(line.starts_with(&format!("Задача {chat}: ждёт человека")) && !line.contains("тайный") && !line.contains("Тайный"), "{line}");
    let list = decisions(&mut w, Door::Dispatcher);
    assert_eq!(list.iter().map(|d| (d.id, d.title.as_str(), d.text.as_str())).collect::<Vec<_>>(), [(chat, "", "")], "that it waits, not what it says");
    assert!(decisions(&mut w, Door::Full)[0].text.contains("Влить тайный план?"), "the user's window has it whole");
}

#[test]
fn a_card_that_goes_with_its_agent_or_the_service_still_waits() {
    let mut w = World::new(scratch());
    let (chat, voice) = users_chat(&mut w, "поставь docker");
    voice.says(&mut w, approval("a1"));
    let cards: Vec<_> = decisions(&mut w, Door::Full).into_iter().map(|d| (d.id, d.source, d.approval)).collect();
    assert_eq!(cards, [(chat, Source::Permission, Some("a1".into()))]);
    voice.says(&mut w, Event::Exited { code: Some(0) });
    let now = info(&w, chat);
    assert_eq!(now.state, State::Asleep);
    assert!(now.waits_for_user() && now.asks.as_deref().is_some_and(|q| q.starts_with("Карточка осталась без ответа")), "{:?}", now.asks);
    // The service stops under a card: read back, the session waits.
    let (other, voice) = users_chat(&mut w, "почисти диск");
    voice.says(&mut w, approval("a2"));
    w.hub.shutdown();
    let mut w = w.restart();
    assert!(info(&w, other).waits_for_user(), "{:?}", info(&w, other));
    assert_eq!(decisions(&mut w, Door::Full).iter().map(|d| (d.id, d.source)).collect::<Vec<_>>().len(), 2);
    assert!(decisions(&mut w, Door::Full).iter().all(|d| d.source == Source::Words), "no card is left to answer");
    // A message to it goes on, and the wait is over.
    assert_eq!(w.ask(Request::say(other, "продолжай")), Message::Ok);
    assert_eq!(decisions(&mut w, Door::Full).iter().map(|d| d.id).collect::<Vec<_>>(), [chat]);
    // The service falls under a card (no stop, nothing read off the card): the session waits all the same.
    let (fell, voice) = users_chat(&mut w, "обнови пакеты");
    voice.says(&mut w, approval("a3"));
    let w = w.restart();
    let now = info(&w, fell);
    assert!(now.waits_for_user() && now.asks.as_deref().is_some_and(|q| q.contains("служба агентов упала")), "{now:?}");
}

#[test]
fn a_card_the_user_stopped_or_a_dispatchers_own_is_no_wait_left_behind() {
    let mut w = World::new(scratch());
    let (chat, voice) = users_chat(&mut w, "поставь docker");
    voice.says(&mut w, approval("a1"));
    w.fakes.lock().unwrap().stuck = true;
    assert_eq!(w.ask(Request::Interrupt { id: chat }), Message::Ok);
    assert_eq!(info(&w, chat).asks, None, "the user's own stop: nothing waits for them");
}

#[test]
fn a_decision_put_off_is_not_told_until_its_time_and_then_told_anew() {
    const T0: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3_600_000;
    let mut w = World::new(scratch());
    let start = w.now;
    w.hub.set_snooze_clock(Arc::new(move |now| T0 + now.duration_since(start).as_millis() as i64));
    dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    let (idle, _) = users_chat(&mut w, "просто чат");
    voice.answers(&mut w, ASKED);
    assert_eq!(told(&w).len(), 1);
    dispatcher_done(&mut w);
    // «Позже», passed on by the dispatcher: only a wait is put off by its door.
    let tools = w.client.clone().behind(Door::Dispatcher);
    let not_waiting = w.ask_as(&tools, Request::Snooze { id: idle, until: Some(T0 + 10 * HOUR) });
    assert!(matches!(not_waiting, Message::Error { .. }), "a chat that waits for nobody is the user's to put away");
    assert!(matches!(w.ask_as(&tools, Request::Snooze { id: chat, until: None }), Message::Error { .. }), "bringing back is the user's");
    assert_eq!(w.ask_as(&tools, Request::Snooze { id: chat, until: Some(T0 + 10 * HOUR) }), Message::Ok);
    let list = decisions(&mut w, Door::Dispatcher);
    assert_eq!(list.iter().map(|d| (d.id, d.deferred, d.active())).collect::<Vec<_>>(), [(chat, Some(T0 + 10 * HOUR), false)], "kept, marked put off");
    w.later(Duration::from_secs(9 * 3600));
    assert_eq!(told(&w).len(), 1, "no round tells it meanwhile: {:?}", told(&w));
    w.later(Duration::from_secs(3600));
    let last = told(&w).pop().unwrap();
    assert_eq!(told(&w).len(), 2, "its time came: {last}");
    assert!(last.contains(&format!("Задача {chat} ")) && last.contains("отложенное время вышло"), "{last}");
    assert!(info(&w, chat).waits_for_user() && info(&w, chat).snoozed.is_none());
}

#[test]
fn a_question_in_words_holds_the_chat_from_the_archive_and_is_owed_when_unheard() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    assert_eq!(w.hub.sessions[&chat].not_to_archive(), Some("it waits for the user"), "close_chat must not archive a question");
    // The dispatcher put it to the user, who did not hear; then they spoke of something else.
    w.agent(Event::Text { id: "d".into(), delta: "Чат про подписки спрашивает: влить PR?".into() });
    dispatcher_done(&mut w);
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Чат про подписки спрашивает: влить PR?".into(), cut: false, rest: false }), Message::Ok);
    assert_eq!(w.ask(Request::say(d, "А что с Telegram?")), Message::Ok);
    dispatcher_done(&mut w);
    w.later(crate::hub::updates::GAP);
    let again = told(&w).pop().unwrap();
    assert!(again.contains(&format!("Задача {chat} ")) && again.ends_with("вопрос не прозвучал человеку"), "{again}");
}

/// A turn of the dispatcher's says `said`, and the window says none of it was heard.
fn unheard_turn(w: &mut World, d: u64, said: &str) {
    w.agent(Event::Text { id: format!("d{}", told(w).len()), delta: said.into() });
    dispatcher_done(w);
    assert_eq!(w.ask(Request::Unheard { id: d, text: said.into(), cut: false, rest: false }), Message::Ok);
}

/// Everything the service told the dispatcher: a note of what went unheard may stand ahead of its news.
fn told_all(w: &World) -> Vec<String> {
    w.fakes.lock().unwrap().said.iter().filter(|s| s.contains(nova_agent::words::updates())).cloned().collect()
}

fn rounds(w: &World) -> Vec<String> {
    told_all(w).into_iter().filter(|l| l.contains(nova_agent::words::round())).collect()
}

fn unheard_lines(w: &World) -> usize {
    told_all(w).iter().filter(|l| l.contains("не прозвучал")).count()
}

/// The dispatcher told the person of the wait at every round, and every
/// time they spoke over it. The rounds were counted as said to them: after
/// three the wait woke nobody, and each line told the dispatcher «человеку
/// об этом уже сказано». Its words had no question mark, so nothing was
/// owed either. Now a round nobody heard is given back — a few times
/// (`GIVEN_BACK`), never for ever.
#[test]
fn rounds_the_person_did_not_hear_spend_no_repeats_up_to_a_limit() {
    use super::repeat::GIVEN_BACK;
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    // No question mark, no «жду вашего»: the turn was about a chat that waits, and none of it was heard.
    let said = "Чат про подписки ожидает разрешения на вливание.";
    unheard_turn(&mut w, d, said);
    let most = (REPEATS + GIVEN_BACK) as usize;
    for _ in 0..most * 4 {
        w.later(LATEST);
        if w.hub.sessions[&d].info.state == State::Working {
            unheard_turn(&mut w, d, said);
        }
    }
    let rounds = rounds(&w);
    assert_eq!(rounds.len(), most, "three rounds given back, then every round counts: {rounds:?}");
    assert!(rounds.iter().all(|l| l.contains(&format!("Задача {chat} "))), "{rounds:?}");
    let told_before: Vec<bool> = rounds.iter().map(|l| l.contains("уже сказано в обходах")).collect();
    assert!(told_before[..=GIVEN_BACK as usize].iter().all(|t| !t), "nobody heard those: {told_before:?}");
    assert_eq!(w.hub.rounds_deadline(), None, "and then it wakes nobody");
    assert_eq!(decisions(&mut w, Door::Dispatcher).iter().map(|d| (d.id, d.told)).collect::<Vec<_>>(), [(chat, REPEATS)]);
    // Between the rounds: a line of what was not heard for an answer lost, never one by itself. Once the
    // dispatcher's turns are heard and ask nothing, it is told a few times more (`owed::RETELLS`) and held.
    let quiet = |w: &mut World| {
        for _ in 0..8 {
            if w.hub.sessions[&d].info.state == State::Working {
                dispatcher_done(w);
            }
            w.later(LATEST);
        }
    };
    quiet(&mut w);
    let lines = unheard_lines(&w);
    assert!(lines <= most * 4 + 4, "one per answer lost, and three more at most: {lines}");
    quiet(&mut w);
    assert_eq!((unheard_lines(&w), self::rounds(&w).len()), (lines, most), "then nothing more by itself");
    assert!(w.hub.owes(d, chat), "still owed, in the list");
}

/// The microphone paused for the night: whatever the dispatcher says is
/// unheard. Nothing is told again into the pause — neither the line of
/// what was not heard (it came back unheard every few minutes) nor a round
/// for the wait (every 30 minutes to 4 hours, for ever) — and both go when
/// the person is back.
#[test]
fn nothing_is_told_again_into_a_paused_microphone_and_it_goes_when_the_person_is_back() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    assert_eq!(w.ask(Request::Talk { id: d, on: true, paused: true }), Message::Ok);
    voice.answers(&mut w, ASKED);
    assert_eq!(told_all(&w).len(), 1, "its news: the dispatcher works on in a pause");
    unheard_turn(&mut w, d, "Чат про подписки спрашивает: влить PR?");
    for _ in 0..24 {
        w.later(LATEST);
    }
    assert_eq!((told_all(&w).len(), unheard_lines(&w), rounds(&w).len()), (1, 0, 0), "{:?}", told_all(&w));
    assert_eq!(w.hub.rounds_deadline(), None, "no round is set for a wait nobody can hear of");
    assert!(w.hub.owes(d, chat));
    // «Включи микрофон»: the window says so, and that is what wakes it — no timer did.
    assert_eq!(w.ask(Request::Talk { id: d, on: true, paused: false }), Message::Ok);
    let last = told_all(&w).pop().unwrap();
    assert_eq!((told_all(&w).len(), unheard_lines(&w)), (2, 1), "{last}");
    assert!(last.contains(&format!("Задача {chat} ")) && last.ends_with("вопрос не прозвучал человеку"), "{last}");
    assert!(w.hub.rounds_deadline().is_some(), "and the wait has its rounds again");
    assert_eq!(decisions(&mut w, Door::Dispatcher)[0].told, 0, "the pause spent none");
}

/// A round the person heard keeps its count when a later answer about the
/// same chat is lost: only the turn a round started gives that round back.
#[test]
fn a_round_that_was_heard_is_not_given_back_for_a_later_answer_unheard() {
    let mut w = World::new(scratch());
    let d = dispatcher(&mut w, None);
    let (chat, voice) = users_chat(&mut w, "сделай");
    voice.answers(&mut w, ASKED);
    dispatcher_done(&mut w);
    w.later(LATEST);
    assert_eq!(rounds(&w).len(), 1);
    w.agent(Event::Text { id: "r".into(), delta: "Чат про подписки спрашивает: влить PR?".into() });
    dispatcher_done(&mut w);
    assert_eq!(decisions(&mut w, Door::Dispatcher)[0].told, 1, "heard");
    // The person asks about it themselves, and talks over the answer.
    assert_eq!(w.ask(Request::say(d, "А что с подписками?")), Message::Ok);
    let look = nova_agent::Tool::Other { name: "dispatch · task_status".into(), input: serde_json::json!({ "id": chat }) };
    w.agent(Event::ToolStarted { id: "s".into(), tool: look });
    unheard_turn(&mut w, d, "Чат всё ещё спрашивает: влить PR?");
    assert!(w.hub.owes(d, chat), "that answer is owed");
    assert_eq!(decisions(&mut w, Door::Dispatcher)[0].told, 1, "the round before it was heard: it stays counted");
}

/// One reading of «put to the person» opens a debt and closes it: the
/// rest of an answer they heard the start of owes when it asks, with a
/// question mark or without, and the same words said again and heard
/// close it; said again and unheard, they close nothing.
#[test]
fn the_same_words_open_a_debt_and_close_it_when_heard() {
    let asks = "Нужно ваше решение, какой вариант взять.";
    let scene = || {
        let mut w = World::new(scratch());
        let d = dispatcher(&mut w, None);
        let (chat, voice) = users_chat(&mut w, "сделай");
        voice.answers(&mut w, ASKED);
        w.agent(Event::Text { id: "a".into(), delta: format!("Чат про подписки закончил. {asks}") });
        dispatcher_done(&mut w);
        (w, d, chat)
    };
    // The rest tells a result: the question may have been in what they heard.
    let (mut w, d, chat) = scene();
    assert_eq!(w.ask(Request::Unheard { id: d, text: "Остальные чаты работают.".into(), cut: true, rest: false }), Message::Ok);
    assert!(!w.hub.owes(d, chat));
    // The rest asks: owed, and told again once the dispatcher is free.
    assert_eq!(w.ask(Request::Unheard { id: d, text: asks.into(), cut: true, rest: false }), Message::Ok);
    w.later(crate::hub::updates::GAP);
    assert_eq!(unheard_lines(&w), 1, "{:?} owes {}", told(&w), w.hub.owes(d, chat));
    // Said again and heard: closed. A turn that asks nothing («Четыре.») would not close it.
    w.agent(Event::Text { id: "b".into(), delta: format!("Чат про подписки ждёт. {asks}") });
    dispatcher_done(&mut w);
    w.later(crate::hub::updates::GAP);
    assert!(!w.hub.owes(d, chat), "put to the person and heard");
    assert_eq!(unheard_lines(&w), 1);
    // Said again and unheard: still owed.
    let (mut w, d, chat) = scene();
    assert_eq!(w.ask(Request::Unheard { id: d, text: asks.into(), cut: true, rest: false }), Message::Ok);
    w.later(crate::hub::updates::GAP);
    unheard_turn(&mut w, d, &format!("Чат про подписки ждёт. {asks}"));
    w.later(crate::hub::updates::GAP);
    assert!(w.hub.owes(d, chat), "nobody heard it");
}

mod ended;

/// B4 (acceptance 2026-11-18): a dispatcher's own question waited and
/// held its news, yet `decisions` showed only a task's card. Now the
/// person sees every dispatcher's wait; each dispatcher sees its own only
/// (never a neighbour project's nor the system's), never as its to answer,
/// and its door refuses to answer it, on autopilot or off.
#[test]
fn a_dispatchers_own_question_is_listed_for_the_person_and_never_its_to_answer() {
    use crate::hub::world::approval;
    let mut w = World::new(scratch());
    w.hub.set_projects(Box::new(nova_agent::projects::MemoryStore::default()));
    let root = std::env::temp_dir().join(format!("nova-decisions-own-{}", std::process::id()));
    let project = |w: &mut World, name: &str| {
        let folder = root.join(name).to_string_lossy().into_owned();
        std::fs::create_dir_all(&folder).unwrap();
        let p = nova_agent::projects::Project { name: name.into(), folders: vec![folder], ..Default::default() };
        let Message::Project { project } = w.ask(Request::SaveProject { project: Box::new(p) }) else { panic!() };
        project.id
    };
    let (a, b) = (project(&mut w, "A"), project(&mut w, "B"));
    // Each dispatcher's agent has a process of its own: its door is found by it.
    let start = |w: &mut World, project: Option<&str>, pid: u32, autopilot: bool| {
        let d = dispatcher(w, project);
        assert_eq!(w.ask(Request::Autopilot { id: d, on: autopilot }), Message::Ok);
        w.fakes.lock().unwrap().pid = Some(pid);
        assert_eq!(w.ask(Request::say(d, "привет")), Message::Ok);
        dispatcher_done(w);
        d
    };
    // A's waits on a card of its CLI (a personal consent) off autopilot; the system's on
    // one on autopilot; B's on a question in words its autopilot showed the person.
    let (system, da, db) = (start(&mut w, None, 100, true), start(&mut w, Some(&a), 200, false), start(&mut w, Some(&b), 300, true));
    for (d, card) in [(da, "tg-send"), (system, "publish")] {
        let generation = w.hub.sessions[&d].generation;
        w.hub.on_event(d, generation, approval(card), w.now);
        w.later(Duration::ZERO);
    }
    w.hub.sessions.get_mut(&db).unwrap().info.asks = Some("Опубликовать сборку в TestFlight от вашего имени?".into());
    let pid = |w: &World, d: u64| w.hub.sessions[&d].agent.as_ref().and_then(|a| a.pid());
    assert_eq!([system, da, db].map(|d| pid(&w, d)), [Some(100), Some(200), Some(300)], "each door is its dispatcher's");
    let door = |w: &World, pid: u32| w.client.clone().behind(Door::Dispatcher).with_chain(vec![777, pid]);
    let listed = |w: &mut World, client: &crate::server::Client| match w.ask_as(client, Request::Decisions) {
        Message::Decisions { decisions } => decisions,
        other => panic!("{other:?}"),
    };
    let all = decisions(&mut w, Door::Full);
    assert_eq!(all.iter().map(|d| d.id).collect::<std::collections::BTreeSet<_>>(), [system, da, db].into(), "the person sees every wait: {all:?}");
    assert!(all.iter().all(|d| d.dispatcher && d.yours), "each marked a dispatcher's, the person's to answer");
    let card = all.iter().find(|d| d.id == da).unwrap();
    assert_eq!((card.source, card.approval.as_deref()), (Source::Permission, Some("tg-send")));
    assert_eq!(all.iter().find(|d| d.id == db).unwrap().source, Source::Words);
    for (pid, me) in [(200, da), (300, db), (100, system)] {
        let client = door(&w, pid);
        let own = listed(&mut w, &client);
        assert_eq!(own.iter().map(|d| d.id).collect::<Vec<_>>(), [me], "its own only, never a neighbour's or the system's: {own:?}");
        assert!(own[0].dispatcher && !own[0].yours && !own[0].text.is_empty(), "its words, the person's to answer: {:?}", own[0]);
    }
    // Its door answers none of it, off autopilot (A) and on it (the system, B); nor a neighbour's.
    let refused = |w: &mut World, pid: u32, req: Request| {
        let client = door(w, pid);
        match w.ask_as(&client, req.clone()) {
            Message::Error { message } => assert!(message.starts_with(crate::hub::door::REFUSED) && !message.contains("no dispatcher"), "{req:?}: {message}"),
            other => panic!("answered for the person: {req:?} → {other:?}"),
        }
    };
    let allow = |id: u64, card: &str| Request::Answer { id, approval: card.into(), decision: nova_agent::Decision::Allow };
    for (pid, d, card) in [(200, da, "tg-send"), (100, system, "publish")] {
        refused(&mut w, pid, allow(d, card));
        refused(&mut w, pid, Request::say(d, "да, отправляй"));
        refused(&mut w, pid, Request::Snooze { id: d, until: Some(i64::MAX) });
    }
    refused(&mut w, 300, Request::say(db, "да, публикуй"));
    refused(&mut w, 300, Request::Snooze { id: db, until: Some(i64::MAX) });
    refused(&mut w, 300, allow(da, "tg-send"));
    refused(&mut w, 100, allow(da, "tg-send"));
    assert_eq!(decisions(&mut w, Door::Full).len(), 3, "all still wait for the person");
    // The person's answer ends it.
    assert_eq!(w.ask(allow(da, "tg-send")), Message::Ok);
    assert!(decisions(&mut w, Door::Full).iter().all(|d| d.id != da));
    std::fs::remove_dir_all(root).ok();
}
