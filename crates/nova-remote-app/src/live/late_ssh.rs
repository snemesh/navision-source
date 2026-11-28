// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The answer of an `ssh` the person cancelled (Esc, then another server)
//! is late news: only the last run's answer is taken (#2346).

use super::*;
use std::sync::Mutex;

fn attach(token: &str) -> Attach {
    Attach { port: 1, fingerprint: format!("fp-{token}"), token: token.into(), versions: (1, 1), build: String::new() }
}

/// A window whose `ssh` runs are told to `runs` and never answer by
/// themselves (`direct` keeps a test from starting a real `ssh`).
fn mac() -> (Live, Arc<Mutex<Vec<u64>>>) {
    let runs = Arc::new(Mutex::new(Vec::new()));
    let told = runs.clone();
    let mut live = Live::new(Arc::new(move |wake: Wake| {
        if let Wake::Ssh(_, _, run) = wake {
            told.lock().unwrap().push(run);
        }
    }));
    live.direct = Some((attach("direct"), "127.0.0.1".into()));
    (live, runs)
}

#[test]
fn a_cancelled_ssh_answer_is_not_taken_for_the_next_servers() {
    let now = Instant::now();
    let (mut live, runs) = mac();
    live.connect(Server::new("a", "deploy@host-a", 22).unwrap(), now);
    live.disconnect(now); // Esc
    live.connect(Server::new("b", "deploy@host-b", 22).unwrap(), now);
    assert_eq!(live.state(), &State::Ssh, "the harness: SSH to B runs");
    let [to_a, to_b] = runs.lock().unwrap()[..] else { panic!("the harness: two runs of ssh") };
    // A's ssh ends now, late.
    live.ssh(Ok(attach("a")), "host-a".into(), to_a, now);
    assert_eq!(live.state(), &State::Ssh, "A's answer was taken while B's SSH runs: the window connects to A showing B");
    assert_ne!(live.host, "host-a", "A's address is not B's");
    // A's late failure is not B's either.
    live.ssh(Err(Failed::NoSsh("gone".into())), "host-a".into(), to_a, now);
    assert_eq!(live.state(), &State::Ssh, "A's failure was shown for B");
    // B's own answer is taken.
    live.ssh(Ok(attach("b")), "host-b".into(), to_b, now);
    assert_eq!(live.state(), &State::Connecting);
    assert_eq!(live.host, "host-b");
}

#[test]
fn the_same_server_pressed_again_takes_only_its_last_run() {
    let now = Instant::now();
    let (mut live, runs) = mac();
    let server = Server::new("a", "deploy@host-a", 22).unwrap();
    live.connect(server.clone(), now);
    live.disconnect(now);
    live.connect(server, now);
    let [first, second] = runs.lock().unwrap()[..] else { panic!("the harness: two runs of ssh") };
    live.ssh(Ok(attach("old")), "host-a".into(), first, now);
    assert_eq!(live.state(), &State::Ssh, "the cancelled run's one-time token was used");
    live.ssh(Ok(attach("new")), "host-a".into(), second, now);
    assert_eq!(live.state(), &State::Connecting);
}
