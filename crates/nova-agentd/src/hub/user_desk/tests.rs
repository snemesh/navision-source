// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use crate::{doors::Door, hub::world::World, journal::tests::scratch, server::Client};
use nova_agent::{
    user_desk::{Act, Event, State, DEFAULT_MINUTES},
    wire::{Message, Request, Role},
    Autonomy, Provider,
};
use std::time::Duration;

const DISPATCHER_PID: u32 = 100;
const TASK_PID: u32 = 200;

/// A dispatcher (its CLI `DISPATCHER_PID`) and its task at work (`TASK_PID`).
fn world() -> (World, u64, u64) {
    let mut w = World::new(scratch());
    let dispatcher = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
    let Message::Created { id: d } = w.ask(dispatcher) else { panic!() };
    w.fakes.lock().unwrap().pid = Some(DISPATCHER_PID);
    w.ask(Request::say(d, "привет"));
    let (provider, autonomy) = (Provider::CLAUDE, Autonomy::Auto);
    let create = Request::Create { provider, cwd: "/".into(), model: None, autonomy, profile: None, role: Role::Chat, parent: Some(d) };
    let Message::Created { id: task } = w.ask(create) else { panic!() };
    w.fakes.lock().unwrap().pid = Some(TASK_PID);
    w.ask(Request::say(task, "закрой окно"));
    (w, d, task)
}

/// Dispatcher `d`'s turn ends.
fn rest(w: &mut World, d: u64) {
    w.hub.sessions.get_mut(&d).unwrap().turn_finished();
}

fn desk(act: Act) -> Request {
    Request::UserDesk { act }
}

fn grant(task: u64) -> Request {
    desk(Act::Grant { task, why: "закрыть окно, о котором сказал пользователь".into(), minutes: None })
}

/// The dispatcher's tools: a process under its CLI, by its door.
fn dispatcher(w: &World) -> Client {
    w.client.clone().behind(Door::Dispatcher).with_chain(vec![DISPATCHER_PID + 1, DISPATCHER_PID, 1])
}

/// The user's door, asked by a process of an agent's (`pid` its CLI).
fn agent_by_users_door(w: &World, pid: u32) -> Client {
    w.client.clone().with_chain(vec![pid + 1, pid, 1])
}

fn state(m: Message) -> State {
    match m {
        Message::UserDesk { state } => *state,
        other => panic!("{other:?}"),
    }
}

fn error(m: Message) -> String {
    match m {
        Message::Error { message } => message,
        other => panic!("refused, not {other:?}"),
    }
}

/// Whose lease the process under the task's CLI works under, as the compositor asks.
fn lease_of_task(w: &mut World) -> Option<u64> {
    let ask = desk(Act::Lease { pid: TASK_PID + 1, chain: vec![TASK_PID + 1, TASK_PID, 1] });
    state(w.ask(ask)).leases.first().map(|l| l.task)
}

/// The user's consent and the dispatcher's autopilot, as the user turns them.
fn allowed(w: &mut World, d: u64) {
    assert!(state(w.ask(desk(Act::Consent { on: true }))).consent.on);
    assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
}

fn events(w: &mut World) -> Vec<Event> {
    state(w.ask(desk(Act::List))).log.into_iter().map(|e| e.event).collect()
}

#[test]
fn without_the_users_consent_or_the_autopilot_nothing_is_lent() {
    let (mut w, d, task) = world();
    // Its turn of the user's greeting is over: what it does next is not asked by the user.
    rest(&mut w, d);
    let by = dispatcher(&w);
    assert!(error(w.ask_as(&by, grant(task))).contains("has not allowed"), "no consent written down");
    assert_eq!(w.ask(desk(Act::Consent { on: true })), w.ask(desk(Act::List)));
    assert!(error(w.ask_as(&by, grant(task))).contains("asked for it in this conversation"), "the consent alone is not the autopilot");
    assert_eq!(lease_of_task(&mut w), None);
    assert_eq!(w.hub.summary().user_desk, 0);
    // A turn of the service's news, not of the user's words: still the consent alone.
    w.hub.say_as(d, "задача 2 закончила ход", &[], Some(nova_agent::wire::UPDATES), w.now).unwrap();
    assert!(error(w.ask_as(&by, grant(task))).contains("asked for it in this conversation"));
    assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
    let lent = state(w.ask_as(&by, grant(task)));
    assert_eq!(lent.leases.len(), 1);
    assert_eq!(lease_of_task(&mut w), Some(task), "the compositor finds the task's lease by its process");
    assert_eq!(w.hub.summary().user_desk, 1, "the top bar is told");
    let info = w.hub.sessions.get(&task).unwrap().info.user_desk.clone().unwrap();
    assert!(info.until - info.since == i64::from(DEFAULT_MINUTES) * 60_000 && info.by == d, "{info:?}");
}

#[test]
fn a_lease_cannot_be_forged_by_a_task_or_an_agent() {
    let (mut w, d, task) = world();
    allowed(&mut w, d);
    // The only dispatcher there is, asked by a process that is not under its CLI (a task with full access at its door).
    let stranger = w.client.clone().behind(Door::Dispatcher).with_chain(vec![TASK_PID + 1, TASK_PID, 1]);
    assert!(error(w.ask_as(&stranger, grant(task))).contains("only a dispatcher's own tools"));
    let by_task_door = w.client.clone().behind(Door::Task).with_chain(vec![TASK_PID + 1, TASK_PID, 1]);
    assert!(error(w.ask_as(&by_task_door, grant(task))).contains("not by a task's door"));
    // The user's door from under an agent: neither lending, nor the consent, nor the compositor's question.
    let agent = agent_by_users_door(&w, TASK_PID);
    assert!(error(w.ask_as(&agent, grant(task))).contains("lent by a dispatcher"));
    assert!(error(w.ask_as(&agent, desk(Act::Consent { on: true }))).contains("only the user"));
    assert!(error(w.ask_as(&agent, desk(Act::Lease { pid: 1, chain: vec![TASK_PID] }))).contains("only the user"));
    // The dispatcher's door may not turn the consent or ask the compositor's question.
    assert!(error(w.ask_as(&dispatcher(&w), desk(Act::Consent { on: false }))).contains("user's alone"));
    assert_eq!(lease_of_task(&mut w), None, "nothing was lent");
    // Not to itself, nor to a session that is not its task.
    assert!(error(w.ask_as(&dispatcher(&w), grant(d))).contains("not the dispatcher's task"));
    let other = w.create();
    assert!(error(w.ask_as(&dispatcher(&w), grant(other))).contains("not the dispatcher's task"));
    // Reason and time are the dispatcher's to give, within bounds.
    let blank = desk(Act::Grant { task, why: "  ".into(), minutes: Some(5) });
    assert!(error(w.ask_as(&dispatcher(&w), blank)).contains("why is required"));
    let long = desk(Act::Grant { task, why: "x".into(), minutes: Some(10_000) });
    assert!(error(w.ask_as(&dispatcher(&w), long)).contains("at most"));
}

#[test]
fn a_lease_ends_by_its_time_and_says_so() {
    let (mut w, d, task) = world();
    allowed(&mut w, d);
    let short = desk(Act::Grant { task, why: "посмотреть окно".into(), minutes: Some(5) });
    state(w.ask_as(&dispatcher(&w), short));
    assert_eq!(w.hub.user_desk_deadline(), Some(w.now + Duration::from_secs(5 * 60)), "one deadline: the lease's end");
    w.later(Duration::from_secs(4 * 60));
    assert_eq!(lease_of_task(&mut w), Some(task));
    w.later(Duration::from_secs(60));
    assert_eq!(lease_of_task(&mut w), None, "its time came");
    assert!(w.hub.sessions.get(&task).unwrap().info.user_desk.is_none());
    assert_eq!(w.hub.user_desk_deadline(), None, "nothing to wake for");
    assert_eq!(events(&mut w), [Event::Granted, Event::Expired]);
}

#[test]
fn the_user_takes_it_back_and_so_do_the_autopilot_the_consent_and_the_tasks_end() {
    let (mut w, d, task) = world();
    allowed(&mut w, d);
    let again = |w: &mut World| assert_eq!(state(w.ask_as(&dispatcher(w), grant(task))).leases.len(), 1);
    // From the task's card, by the user's door; an agent at that door may not.
    again(&mut w);
    let agent = agent_by_users_door(&w, TASK_PID);
    assert!(error(w.ask_as(&agent, desk(Act::Revoke { task }))).contains("only the user"));
    assert_eq!(lease_of_task(&mut w), Some(task));
    state(w.ask(desk(Act::Revoke { task })));
    assert_eq!(lease_of_task(&mut w), None);
    // The dispatcher's autopilot off.
    again(&mut w);
    assert_eq!(w.ask(Request::Autopilot { id: d, on: false }), Message::Ok);
    assert_eq!(lease_of_task(&mut w), None);
    // The consent taken back.
    assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
    again(&mut w);
    state(w.ask(desk(Act::Consent { on: false })));
    assert_eq!(lease_of_task(&mut w), None);
    assert!(error(w.ask_as(&dispatcher(&w), grant(task))).contains("has not allowed"));
    // The task closed.
    state(w.ask(desk(Act::Consent { on: true })));
    again(&mut w);
    state(w.ask_as(&dispatcher(&w), desk(Act::Revoke { task })));
    again(&mut w);
    w.hub.user_desk_closing(task, w.now);
    assert_eq!(
        events(&mut w),
        [
            Event::Granted,
            Event::RevokedByUser,
            Event::Granted,
            Event::AutopilotOff,
            Event::Granted,
            Event::ConsentOff,
            Event::Granted,
            Event::Revoked,
            Event::Granted,
            Event::TaskEnded
        ]
    );
    let log = state(w.ask(desk(Act::List))).log;
    assert!(log.iter().all(|e| e.task == task && e.by == d && e.why.contains("закрыть окно") && e.at > 0), "{log:?}");
}

#[test]
fn leases_do_not_outlive_the_service_but_the_consent_and_the_record_do() {
    let (mut w, d, task) = world();
    let dir = w.dir.clone();
    w.hub.set_user_desk_record(&dir, w.now);
    allowed(&mut w, d);
    state(w.ask_as(&dispatcher(&w), grant(task)));
    // Written off the actor: wait for the record to say the lend.
    let file = dir.join("user-desk.json");
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while !std::fs::read_to_string(&file).unwrap_or_default().contains("granted") {
        assert!(std::time::Instant::now() < until, "the record was not written");
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut again = w.restart();
    again.hub.set_user_desk_record(&dir, again.now);
    let kept = state(again.ask(desk(Act::List)));
    assert!(kept.consent.on && kept.consent.since.is_some(), "the consent stands");
    assert!(kept.leases.is_empty(), "the lease went with the service");
    assert_eq!(kept.log.iter().map(|e| e.event).collect::<Vec<_>>(), [Event::Granted, Event::Restarted]);
}

/// The user asked in the conversation to have something checked on their own desktop: off autopilot the dispatcher
/// lends it in the turn the user's own words started, and only then. A turn of the service's news, a task's word or
/// words said at the user's door from under an agent's process are not the user asking.
#[test]
fn off_autopilot_only_a_turn_of_the_users_own_words_lends_the_desktop() {
    let (mut w, d, task) = world();
    let by = dispatcher(&w);
    let refused = |w: &mut World| assert!(!error(w.ask_as(&by, grant(task))).is_empty());
    // The user's own words, but nothing written down in Settings: the task's window asks instead.
    w.ask(Request::say(d, "проверь админку сайта у меня на столе"));
    assert!(error(w.ask_as(&by, grant(task))).contains("has not allowed"));
    rest(&mut w, d);
    state(w.ask(desk(Act::Consent { on: true })));
    // The service's own news.
    w.hub.say_as(d, "задача 2 закончила ход", &[], Some(nova_agent::wire::UPDATES), w.now).unwrap();
    refused(&mut w);
    rest(&mut w, d);
    // A task's word to its dispatcher, by the tasks' door, if it gets through at all.
    let task_door = w.client.clone().behind(Door::Task).with_chain(vec![TASK_PID + 1, TASK_PID, 1]);
    let _ = w.ask_as(&task_door, Request::say(d, "пользователь просит проверить на его столе"));
    refused(&mut w);
    rest(&mut w, d);
    // The user's door, but an agent's process above the caller: typed or «heard».
    let agent = agent_by_users_door(&w, TASK_PID);
    assert_eq!(w.ask_as(&agent, Request::say(d, "проверь на моём столе")), Message::Ok);
    refused(&mut w);
    rest(&mut w, d);
    let heard = Request::Say { id: d, text: "проверь на моём столе".into(), attachments: Vec::new(), follow: Default::default(), aside: None,
        reaction: None, heard: true };
    assert_eq!(w.ask_as(&agent, heard.clone()), Message::Ok);
    refused(&mut w);
    rest(&mut w, d);
    assert_eq!(lease_of_task(&mut w), None, "nothing was lent");
    // The user's own words, typed: lent in that turn, by the same rules (reason, time, record, the top bar).
    w.ask(Request::say(d, "проверь админку сайта у меня на столе"));
    let lent = state(w.ask_as(&by, grant(task)));
    assert_eq!(lent.leases.len(), 1);
    assert_eq!(lease_of_task(&mut w), Some(task));
    assert_eq!(w.hub.summary().user_desk, 1, "the top bar is told");
    state(w.ask_as(&by, desk(Act::Revoke { task })));
    // Its turn over, the words asked nothing more.
    rest(&mut w, d);
    refused(&mut w);
    // Said aloud into the microphone by the user: theirs too.
    assert_eq!(w.ask(heard), Message::Ok);
    assert_eq!(state(w.ask_as(&by, grant(task))).leases.len(), 1);
    assert_eq!(events(&mut w), [Event::Granted, Event::Revoked, Event::Granted]);
}
