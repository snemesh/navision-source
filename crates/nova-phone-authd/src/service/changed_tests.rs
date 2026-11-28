// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The service against a private `dbus-daemon`: `Changed` follows every feed update, also one an `Offer` makes by
//! sweeping a decision window that closed meanwhile (#2801). Skipped (printed) without `dbus-daemon`.
use super::*;
use nova_phone::trust::{encode, key_id, Body, Declaration, Role, CONFIRM_SECONDS};
use nova_phone_authd::{testing::*, Activation, Limits};
use std::{io::{BufRead, BufReader}, process::{Command, Stdio}, sync::mpsc, time::Duration};

/// A guard against a hang, not a deadline of the behaviour: the signal comes in milliseconds.
const HANG: Duration = Duration::from_secs(30);
/// How long the decision window has left when the service starts: long enough for it to start, short for the test.
const LEFT: u64 = 2;

/// A registry at `path` with a pairing whose decision key is awaited until `LEFT` seconds from now.
fn awaiting_decision(path: &std::path::Path) {
    let then = SystemClock.now() + LEFT - CONFIRM_SECONDS;
    let clock = At::default();
    clock.0.set(then);
    let (key, mut registry) = nova_phone_authd::init(path, clock).unwrap();
    let computer = key_id(Role::Root, &key.public());
    let body = Body::Declaration(Declaration { computer, generation: 1, application: 1, transport: [2; 32], response: [3; 32] });
    registry.declare(&encode(&key.sign(body).unwrap()).unwrap()).unwrap();
    let mut a = Pairings::new(key, registry, Kernel, Limits::default(), then);
    let (offer, pending, mut attempt, _, _) = asked_with_reveal_at(&mut a, true, then);
    let receipt = a.decide(&offer, &pending.digest(), true, then).unwrap();
    let signed = confirmations(&attempt.receipt(&receipt).unwrap().clone());
    a.confirm(&signed[0], then).unwrap();
    assert_eq!(a.confirm(&signed[1], then), Ok(Activation::Active), "active, the decision key awaited");
}

#[test]
fn an_offer_that_closed_a_decision_window_announces_the_update() {
    let Ok(mut daemon) = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn()
        else { eprintln!("skipped: no dbus-daemon"); return };
    let mut address = String::new();
    BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
    let scratch = Scratch::new();
    let path = scratch.path("phone");
    awaiting_decision(&path);
    let (key, registry) = nova_phone_authd::open(&path, SystemClock).unwrap();
    let core = Pairings::new(key, registry, Kernel, Limits::default(), SystemClock.now());
    let before = core.registry().snapshot().generation;
    let (events, _heard) = mpsc::channel();
    // SAFETY: geteuid has no preconditions.
    let owner = unsafe { libc::geteuid() };
    let phone = Phone::new(core, Arc::new(ask::Fixed(true)), owner, Arc::new(Load::default()), events);
    let address = address.trim();
    let _served = zbus::blocking::connection::Builder::address(address).unwrap().name(bus::NAME).unwrap().serve_at(bus::PATH, phone).unwrap()
        .build().unwrap();
    let client = zbus::blocking::connection::Builder::address(address).unwrap().build().unwrap();
    let proxy = zbus::blocking::Proxy::new(&client, bus::NAME, bus::PATH, bus::INTERFACE).unwrap();
    let changes = proxy.receive_signal("Changed").unwrap();
    let (heard, changed) = mpsc::channel();
    std::thread::spawn(move || {
        for m in changes { let _ = heard.send(m.body().deserialize::<u64>().unwrap()); }
    });
    // Past the window's end: the next call's sweep closes it.
    std::thread::sleep(Duration::from_secs(LEFT + 1)); // not a wait: staging, the result is waited for below
    let _: Vec<u8> = proxy.call("Offer", &(vec!["alpha".to_string()], true, true)).unwrap();
    let got = changed.recv_timeout(HANG);
    let _ = daemon.kill();
    let _ = daemon.wait();
    assert!(matches!(got, Ok(g) if g > before), "the Offer made a feed update after {before}; Changed: {got:?}");
}
