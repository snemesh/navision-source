// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `nova-hold`, which holds the session's socket and keeps the compositor
//! running, driven by a fake compositor: a shell script that does what a
//! plan file says on each run (crash, ask for a restart, quit) and writes
//! down what it was handed.

use std::{
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU32, Ordering},
};

const RESTART: &str = "75";

/// Run N records its arguments in `args.N`, the socket it was handed in
/// `fd.N`, and then does line N of `plan`: `exit CODE`, or `sleep SECS`
/// followed by a crash.
const FAKE: &str = r#"#!/bin/sh
dir=$(dirname "$0")
n=$(($(cat "$dir/runs" 2>/dev/null || echo 0) + 1))
echo "$n" >"$dir/runs"
printf '%s\n' "$@" >"$dir/args.$n"
[ ! -e "$dir/wayland-nova.alive" ] || echo "$n" >>"$dir/alive"
fd=${NOVA_WAYLAND_FD:-none}
kind=none
[ "$fd" = none ] || kind=$(readlink "/proc/$$/fd/$fd" | cut -d: -f1)
echo "$fd $kind ${NOVA_HOLD_PID:-none}" >"$dir/fd.$n"
echo "fake compositor run $n"
set -- $(sed -n "${n}p" "$dir/plan")
case "$1" in
    exit) exit "$2" ;;
    sleep) sleep "$2"; echo "thread 'main' panicked"; exit 134 ;;
    *) exit 99 ;;
esac
"#;

struct Fake {
    dir: PathBuf,
}

impl Fake {
    fn new(plan: &[&str]) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("nova-hold-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fake-comp"), FAKE).unwrap();
        std::fs::write(dir.join("plan"), plan.join("\n") + "\n").unwrap();
        Self { dir }
    }

    fn command(&self, env: &[(&str, &str)]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_nova-hold"));
        cmd.arg(self.dir.join("nova-comp.log"))
            .arg(RESTART)
            .args(["sh", self.dir.join("fake-comp").to_str().unwrap(), "--spawn", "nova-term --restore", "--restart-exit", RESTART])
            .env_remove("NOVA_CRASH_LIMIT")
            .env_remove("NOVA_CRASH_WINDOW")
            .env_remove("NOVA_RESTART_LIMIT")
            // The socket and the session's mark go into the fake's folder, never the real session's.
            .env("XDG_RUNTIME_DIR", &self.dir)
            .env_remove("NOVA_WAYLAND_SOCKET");
        for (k, v) in env {
            cmd.env(k, v);
        }
        cmd
    }

    fn run(&self, env: &[(&str, &str)]) -> Output {
        self.command(env).output().unwrap()
    }

    fn runs(&self) -> u32 {
        std::fs::read_to_string(self.dir.join("runs")).map_or(0, |s| s.trim().parse().unwrap())
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn a_crash_starts_the_compositor_again_with_the_same_arguments() {
    let fake = Fake::new(&["exit 134", "exit 0"]);
    let out = fake.run(&[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(fake.runs(), 2);
    assert_eq!(fake.read("args.2"), fake.read("args.1"));
    assert!(fake.read("args.2").contains("\nnova-term --restore\n"), "terminals reopen: {}", fake.read("args.2"));
    assert!(fake.read("nova-comp.crash.log").contains("fake compositor run 1"), "the crashed run's log is kept");
    assert!(fake.read("nova-comp.log").contains("fake compositor run 2"));
    assert!(stderr(&out).contains("crashed (code 134)"), "{}", stderr(&out));
}

#[test]
fn crash_loop_gives_up() {
    let fake = Fake::new(&["exit 134"; 5]);
    let out = fake.run(&[]);
    assert_eq!(out.status.code(), Some(134), "the crash is reported");
    assert_eq!(fake.runs(), 3, "3 crashes within 60 s");
    let err = stderr(&out);
    assert!(err.contains("crashed 3 times within 60 s"), "{err}");
    assert!(err.contains("fake compositor run 3"), "the log's tail is shown: {err}");
}

#[test]
fn old_crashes_leave_the_window() {
    // Runs 1 and 2 crash 3 s apart, more than the 2 s window: still one at a time.
    let fake = Fake::new(&["exit 134", "sleep 2", "exit 0"]);
    let out = fake.run(&[("NOVA_CRASH_LIMIT", "2"), ("NOVA_CRASH_WINDOW", "2")]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(fake.runs(), 3);
}

#[test]
fn restart_code_and_deliberate_stops() {
    // «Перезапустить NovaOS» never counts as a crash.
    let fake = Fake::new(&["exit 75", "exit 75", "exit 75", "exit 0"]);
    let out = fake.run(&[("NOVA_CRASH_LIMIT", "1")]);
    assert_eq!((out.status.code(), fake.runs()), (Some(0), 4), "{}", stderr(&out));
    assert!(fake.read("nova-comp.crash.log").is_empty());

    for code in [143, 130, 129] {
        let fake = Fake::new(&[&format!("exit {code}"), "exit 0"]);
        let out = fake.run(&[]);
        assert_eq!((out.status.code(), fake.runs()), (Some(code), 1), "signal exit {code} is a stop");
    }

    // An error exit (main returned Err) is a crash too, as is SIGKILL (OOM).
    for code in [1, 137] {
        let fake = Fake::new(&[&format!("exit {code}"), "exit 0"]);
        let out = fake.run(&[]);
        assert_eq!((out.status.code(), fake.runs()), (Some(0), 2), "exit {code} restarts");
    }
}

#[test]
fn a_build_that_restarts_as_soon_as_it_starts_is_given_up() {
    let fake = Fake::new(&["exit 75"; 12]);
    let out = fake.run(&[("NOVA_RESTART_LIMIT", "3")]);
    assert_eq!((out.status.code(), fake.runs()), (Some(75), 4), "three restarts, then no more: {}", stderr(&out));
    assert!(stderr(&out).contains("more than 3 times within 60 s"), "{}", stderr(&out));
}

#[test]
fn the_sessions_mark_lasts_through_crashes_and_goes_with_a_stop() {
    let fake = Fake::new(&["exit 134", "exit 75", "exit 0"]);
    let out = fake.run(&[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr(&out));
    assert_eq!(fake.read("alive"), "1\n2\n3\n", "there for every run");
    assert!(!fake.dir.join("wayland-nova.alive").exists(), "gone after a stop");

    // Given up on crashes: kept for the spare build nova-session starts.
    let fake = Fake::new(&["exit 134"; 3]);
    fake.run(&[]);
    assert!(fake.dir.join("wayland-nova.alive").exists());
}

#[test]
fn every_run_is_handed_the_same_socket_which_takes_clients_between_runs() {
    let fake = Fake::new(&["sleep 2", "exit 0"]);
    let mut holder = fake.command(&[]).spawn().unwrap();
    let socket = fake.dir.join("wayland-nova");
    while !socket.exists() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    // The fake never accepts: the client waits in the kernel's queue, as a
    // reconnecting app does while the next compositor starts.
    assert!(UnixStream::connect(&socket).is_ok());
    let status = holder.wait().unwrap();
    assert_eq!(status.code(), Some(0));
    let (one, two) = (fake.read("fd.1"), fake.read("fd.2"));
    let pid = holder.id().to_string();
    for run in [&one, &two] {
        let words: Vec<&str> = run.split_whitespace().collect();
        assert_eq!(words.get(1), Some(&"socket"), "a socket descriptor is inherited: {run}");
        assert_eq!(words.get(2), Some(&pid.as_str()), "named with the holder's pid: {run}");
    }
    assert_eq!(one, two, "the same descriptor every run");
    assert!(!socket.exists() && !fake.dir.join("wayland-nova.lock").exists(), "the socket goes with the session");
}

#[test]
fn usage() {
    let out = Command::new(env!("CARGO_BIN_EXE_nova-hold")).args(["log", "75"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}
