// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The whole way out on this machine: a real cage (bubblewrap), the real
//! `nova-host` client under the tools' names first in its `PATH`, this
//! door with the real tools ([`super::run::Host`]) and a hub whose session
//! stands for the caged CLI, asking in «Спрашивать». The user's own
//! service and shim folder are not touched: the door, the links and the
//! hub are this test's. Ignored: it needs bubblewrap, systemd of the user
//! and `cargo build -p nova-host` first.
//! `cargo test -p nova-agentd live -- --ignored --nocapture`.

use super::*;
use crate::hub::world::World;
use nova_agent::{
    wire::{Item, Message, Request},
    Decision, Event,
};
use std::process::Command;

#[test]
#[ignore = "needs bubblewrap, systemd of the user and a built nova-host"]
fn the_tools_go_out_of_a_real_cage() {
    // target/debug/deps/this-test → target/debug.
    let debug = std::env::current_exe().unwrap().parent().and_then(Path::parent).unwrap().to_path_buf();
    let client = debug.join(nova_host::CLIENT);
    assert!(client.is_file(), "cargo build -p nova-host first");
    let place = crate::cage::place().expect("a cage on this machine");
    // In the temporary folder, which the cage sees (short: a socket's path is).
    let dir = std::env::temp_dir().join(format!("nova-host-live-{}", std::process::id()));
    let (shims, door_dir) = (dir.join("shims"), dir.join("host"));
    std::fs::create_dir_all(&shims).unwrap();
    std::fs::create_dir_all(&door_dir).unwrap();
    crate::cage::shims(&shims, &client);

    let (w, inbox) = World::detached(dir.join("state"));
    // This test's process stands for the session's caged CLI.
    w.fakes.lock().unwrap().pid = Some(std::process::id());
    let (hub, me, seen) = (w.inbox.clone(), w.client.clone(), w.seen_rx);
    std::thread::spawn(move || crate::actor::run(w.hub, inbox));
    let to_hub = hub.clone();
    let ask_hub = move |req: Request| {
        let (reply, answer) = mpsc::channel();
        to_hub.send(Msg::Request { client: me.clone(), req, reply }).unwrap();
        answer.recv_timeout(Duration::from_secs(5)).unwrap()
    };
    let cwd = std::env::temp_dir().to_string_lossy().into_owned();
    let Message::Created { id } = ask_hub(Request::Create { provider: nova_agent::Provider::CLAUDE, cwd, model: None, autonomy: nova_agent::Autonomy::Ask, profile: None, role: Default::default(), parent: None }) else { panic!() };
    ask_hub(Request::Attach { id, after: 0 });
    ask_hub(Request::say(id, "проверь двери"));
    let socket = door_dir.join(nova_host::SOCKET);
    let listener = UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || serve(listener, hub, Arc::new(run::Host::new())));

    // The user allows what the door asks about, as in «Помощник».
    let answering = std::thread::spawn(move || {
        let mut cards = Vec::new();
        while cards.len() < 2 {
            let Ok(line) = seen.recv_timeout(Duration::from_secs(20)) else { break };
            let Ok(Message::Entry { entry, .. }) = serde_json::from_str(&line) else { continue };
            if let Item::Agent { event: Event::Approval(a) } = entry.item {
                cards.push(a.tool.summary());
                assert_eq!(ask_hub(Request::Answer { id, approval: a.id, decision: Decision::Allow }), Message::Ok);
            }
        }
        cards
    });

    let script = "busctl --user list --no-pager | grep -c org.freedesktop; echo busctl=$?; \
                  systemd-run --user --wait --quiet true; echo systemd-run=$?; \
                  systemd-run --user --wait --quiet false; echo false=$?; \
                  loginctl list-sessions --no-pager --no-legend | wc -l; echo loginctl=$?; \
                  systemctl --user show -p Version; echo systemctl=$?";
    let prefix = place.cage(&place.home, std::slice::from_ref(&door_dir)).prefix();
    let path = std::env::join_paths(std::iter::once(shims.clone()).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()))).unwrap();
    let out = Command::new(&prefix[0])
        .args(&prefix[1..])
        .args(["/bin/sh", "-c", script])
        .envs(place.env())
        .env(nova_host::SOCKET_VAR, &socket)
        .env("PATH", path)
        .output()
        .unwrap();
    let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    println!("{stdout}\n{stderr}");
    let cards = answering.join().unwrap();
    println!("asked: {cards:?}");
    let _ = std::fs::remove_dir_all(&dir);
    for line in ["busctl=0", "systemd-run=0", "false=1", "loginctl=0", "systemctl=0"] {
        assert!(stdout.lines().any(|l| l == line), "{line}: {stdout}{stderr}");
    }
    assert_eq!(cards, ["$ systemd-run --user --wait --quiet true", "$ systemd-run --user --wait --quiet false"], "a look runs at once, a start asks");
}
