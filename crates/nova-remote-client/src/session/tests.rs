// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
use super::*;
use nova_remote_protocol::hello::{Peer, Welcome};

fn attach() -> Attach {
    Attach { port: 60001, fingerprint: "fp".into(), token: "t1".into(), versions: (1, 1), build: String::new() }
}

fn welcome(ticket: &str) -> Event {
    Event::Answered(Answer::Welcome(Welcome { version: 1, session: "s".into(), ticket: ticket.into(), server: Peer::default() }))
}

fn live(now: Instant) -> Session {
    let mut s = Session::new();
    assert_eq!(s.on(Event::Connect, now), [Do::RunSsh]);
    let go = s.on(Event::Ssh(Ok(attach())), now);
    assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Token("t1".into()) }]);
    assert!(s.on(welcome("tk1"), now).is_empty());
    assert_eq!(s.state(), &State::Live { session: "s".into() });
    s
}

#[test]
fn a_dropped_link_comes_back_with_the_ticket() {
    let now = Instant::now();
    let mut s = live(now);
    assert_eq!(s.on(Event::Dropped("timeout".into()), now), [Do::WakeAt(now + FIRST_RETRY)]);
    let go = s.on(Event::Due, now + FIRST_RETRY);
    assert_eq!(go, [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Ticket("tk1".into()) }]);
    s.on(welcome("tk2"), now);
    assert_eq!(s.state(), &State::Live { session: "s".into() });
    s.on(Event::Dropped("again".into()), now);
    assert_eq!(s.on(Event::Due, now), [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Ticket("tk2".into()) }], "the newest ticket");
}

#[test]
fn retries_slow_down_but_never_stop() {
    let now = Instant::now();
    let mut s = live(now);
    s.on(Event::Dropped("x".into()), now);
    let mut waits = Vec::new();
    for _ in 0..8 {
        s.on(Event::Due, now);
        let [Do::WakeAt(at)] = s.on(Event::Dropped("x".into()), now)[..] else { panic!("waits again") };
        waits.push(at - now);
    }
    assert_eq!(waits[0], FIRST_RETRY * 2);
    assert!(waits.windows(2).all(|w| w[0] <= w[1]));
    assert_eq!(*waits.last().unwrap(), LAST_RETRY);
}

#[test]
fn an_unknown_ticket_starts_over_ssh() {
    let now = Instant::now();
    let mut s = live(now);
    s.on(Event::Dropped("server restarted".into()), now);
    s.on(Event::Due, now);
    assert_eq!(s.on(Event::Answered(Answer::Refused(Refusal::Auth)), now), [Do::RunSsh]);
    assert_eq!(s.state(), &State::Ssh);
}

#[test]
fn a_first_connection_that_fails_says_why_and_waits_for_the_person() {
    let now = Instant::now();
    let mut s = Session::new();
    s.on(Event::Connect, now);
    s.on(Event::Ssh(Err(Failed::NoServer("db".into()))), now);
    assert_eq!(s.state(), &State::Failed("На db нет сервера Remote Navision".into()));
    assert_eq!(s.on(Event::Due, now), [], "no retries of its own");
    assert_eq!(s.on(Event::Connect, now), [Do::RunSsh]);
    s.on(Event::Ssh(Ok(attach())), now);
    s.on(Event::Dropped("no route".into()), now);
    assert!(matches!(s.state(), State::Failed(why) if why.contains("no route")));
    s.on(Event::Connect, now);
    s.on(Event::Ssh(Ok(attach())), now);
    assert_eq!(s.on(Event::Answered(Answer::Refused(Refusal::Version(2, 3))), now), [Do::Close]);
    assert!(matches!(s.state(), State::Failed(why) if why.contains("2–3")));
}

#[test]
fn disconnecting_forgets_the_ticket_and_late_news_is_ignored() {
    let now = Instant::now();
    let mut s = live(now);
    assert_eq!(s.on(Event::Disconnect, now), [Do::Close]);
    assert_eq!(s.state(), &State::Idle);
    assert_eq!(s.on(Event::Dropped("closed".into()), now), []);
    assert_eq!(s.on(welcome("late"), now), []);
    assert_eq!(s.on(Event::Connect, now), [Do::RunSsh], "a new start goes over SSH again");
}

#[test]
fn a_new_ticket_is_the_one_to_come_back_with() {
    let now = Instant::now();
    let mut s = live(now);
    assert!(s.on(Event::Ticket("tk9".into()), now).is_empty());
    s.on(Event::Dropped("x".into()), now);
    assert_eq!(s.on(Event::Due, now), [Do::Connect { port: 60001, fingerprint: "fp".into(), auth: Auth::Ticket("tk9".into()) }]);
}

#[test]
fn a_session_taken_elsewhere_is_not_taken_back() {
    let now = Instant::now();
    let mut s = live(now);
    assert_eq!(s.on(Event::Left(Leave::TakenOver { by: "iPad".into() }), now), [Do::Close]);
    assert!(matches!(s.state(), State::Failed(why) if why.contains("iPad")));
    assert!(s.on(Event::Dropped("closed".into()), now).is_empty(), "no retry");
}

#[test]
fn a_server_restart_is_retried_as_a_drop() {
    let now = Instant::now();
    let mut s = live(now);
    assert!(s.on(Event::Left(Leave::Stopping), now).is_empty());
    assert_eq!(s.on(Event::Dropped("closed".into()), now), [Do::WakeAt(now + FIRST_RETRY)]);
}
