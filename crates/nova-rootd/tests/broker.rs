// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The broker as `nova-sudo` meets it: on a private `dbus-daemon`, the real
//! `nova-rootd --session` with a fixed answer in place of polkit, called
//! through `nova_root::client`. Skipped when there is no `dbus-daemon`.

use nova_root::client::{self, Refused, Request};
use std::{
    io::{BufRead, BufReader, Read},
    os::fd::OwnedFd,
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};

struct Bus {
    daemon: Child,
    broker: Option<Child>,
    address: String,
}

impl Bus {
    /// A bus with the broker on it, answering `answer`.
    fn new(answer: &str) -> Option<Self> {
        Self::start(answer, Stdio::inherit())
    }

    fn start(answer: &str, stderr: Stdio) -> Option<Self> {
        let mut daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().ok()?;
        let mut address = String::new();
        BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
        let address = address.trim().to_owned();
        let broker = Command::new(env!("CARGO_BIN_EXE_nova-rootd")).args(["--session", answer])
            .env("DBUS_SESSION_BUS_ADDRESS", &address).env("NOVA_LOG", "nova_rootd=info").stderr(stderr).spawn().unwrap();
        let bus = Self { daemon, broker: Some(broker), address };
        // Until the broker has its name.
        for _ in 0..100 {
            let conn = bus.conn();
            let has: bool = conn.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "NameHasOwner", &(nova_root::BUS_NAME,)).unwrap().body().deserialize().unwrap();
            if has {
                return Some(bus);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        panic!("nova-rootd did not take its name");
    }

    fn conn(&self) -> zbus::blocking::Connection {
        zbus::blocking::connection::Builder::address(self.address.as_str()).unwrap().method_timeout(Duration::from_secs(60)).build().unwrap()
    }

    /// Runs `argv` in `cwd`; the code and what it wrote (stdout, stderr together).
    fn run(&self, argv: &[&str], env: &[&str]) -> (Result<i32, Refused>, String) {
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let env: Vec<String> = env.iter().map(|s| s.to_string()).collect();
        let (mut out, w) = std::io::pipe().unwrap();
        let stdio = [OwnedFd::from(std::fs::File::open("/dev/null").unwrap()), OwnedFd::from(w.try_clone().unwrap()), OwnedFd::from(w)];
        let req = Request { argv: &argv, env: &env, keep: &["LANG=C.UTF-8".into(), "SECRET=x".into()], cwd: Path::new("/tmp") };
        let code = client::run(&self.conn(), &req, stdio);
        let mut text = String::new();
        out.read_to_string(&mut text).unwrap();
        (code, text)
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        if let Some(mut b) = self.broker.take() {
            let _ = b.kill();
            let _ = b.wait();
        }
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

#[test]
fn command_arguments_are_absent_from_the_broker_log() {
    let Some(mut bus) = Bus::start("--fake-allow", Stdio::piped()) else { return };
    let secret = "synthetic-secret-for-log-test";
    assert_eq!(bus.run(&["echo", secret], &[]), (Ok(0), format!("{secret}\n")));
    let broker = bus.broker.as_mut().unwrap();
    broker.kill().unwrap();
    broker.wait().unwrap();
    let mut log = String::new();
    broker.stderr.as_mut().unwrap().read_to_string(&mut log).unwrap();
    assert!(log.contains("allowed: running as root"));
    assert!(!log.contains(secret), "the log contains the synthetic secret");
}

#[test]
fn an_allowed_command_runs_with_the_callers_pipes() {
    let Some(bus) = Bus::new("--fake-allow") else { return };
    let (code, text) = bus.run(&["sh", "-c", "echo out; echo err >&2; pwd; exit 7"], &[]);
    assert_eq!(code, Ok(7));
    assert_eq!(text, "out\nerr\n/tmp\n");
}

#[test]
fn the_command_gets_roots_clean_environment() {
    let Some(bus) = Bus::new("--fake-allow") else { return };
    let (code, text) = bus.run(&["env"], &["DEBIAN_FRONTEND=noninteractive"]);
    assert_eq!(code, Ok(0));
    let has = |line: &str| text.lines().any(|l| l == line);
    assert!(has("HOME=/root") && has("LANG=C.UTF-8") && has("DEBIAN_FRONTEND=noninteractive"), "{text}");
    assert!(text.lines().any(|l| l.starts_with("SUDO_USER=")), "{text}");
    assert!(!text.contains("SECRET") && !text.contains("DBUS_SESSION_BUS_ADDRESS"), "nothing else of the caller's: {text}");
}

#[test]
fn a_refusal_and_a_missing_program_say_so() {
    let Some(bus) = Bus::new("--fake-deny") else { return };
    assert_eq!(bus.run(&["true"], &[]).0, Err(Refused::NotAllowed));
    let (code, _) = bus.run(&["no-such-program-x"], &[]);
    assert!(matches!(code, Err(Refused::Other(m)) if m.contains("не найдена")));
    let (code, _) = bus.run(&["true"], &["LD_PRELOAD=/tmp/x.so"]);
    assert!(matches!(code, Err(Refused::Other(_))), "a loader variable is refused before anyone is asked");
}

#[test]
fn without_a_broker_the_client_says_how_to_install_it() {
    let Some(mut bus) = Bus::new("--fake-allow") else { return };
    if let Some(mut b) = bus.broker.take() {
        b.kill().unwrap();
        b.wait().unwrap();
    }
    assert_eq!(bus.run(&["true"], &[]).0, Err(Refused::NoBroker));
}
