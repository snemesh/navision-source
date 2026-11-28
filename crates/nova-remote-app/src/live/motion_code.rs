// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Audit 06, item 14: this client says its motion code in its hello, and
//! notices a server built from other motion code (an update of NovaOS the
//! Mac has not had): it logs it and keeps it, for whoever shows it. A
//! server that does not say (an older one) is no difference.

use super::testkit::*;
use super::*;
use nova_remote_protocol::hello::{Attach, Peer, Welcome, MOTION};

/// The window welcomed by a server that says `motion`.
fn welcomed_by(motion: &str) -> Live {
    let (mut live, _sent) = wired();
    let now = Instant::now();
    let attach = Attach { port: 1, fingerprint: "f".into(), token: "t".into(), versions: (1, 1), build: String::new() };
    live.session.on(Event::Connect, now);
    live.session.on(Event::Ssh(Ok(attach)), now);
    let server = Peer { motion: motion.into(), ..Peer::default() };
    let welcome = Welcome { version: 1, session: "s".into(), ticket: "t".into(), server };
    live.news(FromNet::Answered(nova_remote_protocol::Answer::Welcome(welcome)), None, now);
    live
}

#[test]
fn the_hello_says_this_builds_motion_code() {
    assert_eq!(crate::net::peer().motion, MOTION);
}

#[test]
fn a_server_of_the_same_motion_code_is_no_difference() {
    assert!(!welcomed_by(MOTION).motion_differs());
}

#[test]
fn a_server_of_other_motion_code_is_noticed() {
    let live = welcomed_by("0123456789abcdef");
    assert!(live.motion_differs(), "the server's NovaOS moves its parts with other code than this Remote Navision");
}

#[test]
fn an_older_server_that_says_nothing_is_no_difference() {
    assert!(!welcomed_by("").motion_differs());
}

#[test]
fn the_next_welcome_says_anew() {
    let mut live = welcomed_by("0123456789abcdef");
    let server = Peer { motion: MOTION.into(), ..Peer::default() };
    let welcome = Welcome { version: 1, session: "s".into(), ticket: "t2".into(), server };
    live.news(FromNet::Answered(nova_remote_protocol::Answer::Welcome(welcome)), None, Instant::now());
    assert!(!live.motion_differs(), "an updated server, or another one, says its own");
}
