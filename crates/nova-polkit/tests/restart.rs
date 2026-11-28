// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent outlives a polkitd restart. On a private `dbus-daemon`, a
//! fake polkitd takes polkitd's name; the agent registers with it and
//! listens only to it. The fake leaves (the agent cancels its requests)
//! and a new one comes under a new unique name: the agent registers with
//! it again and takes its requests. Skipped when there is no `dbus-daemon`.

use nova_polkit::{
    agent::{Registration, Subject, AUTHORITY, PATH},
    driver::{self, Input},
    Outcome,
};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};
use zbus::{
    blocking::{connection::Builder, Connection},
    zvariant::{OwnedValue, Value},
};

const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AGENT_IFACE: &str = "org.freedesktop.PolicyKit1.AuthenticationAgent";
const WAIT: Duration = Duration::from_secs(5);

/// A bus of the test's own, gone with it.
struct Bus {
    daemon: Child,
    address: String,
}

impl Bus {
    fn start() -> Option<Self> {
        let mut daemon = Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().ok()?;
        let mut address = String::new();
        BufReader::new(daemon.stdout.take()?).read_line(&mut address).ok()?;
        Some(Self { daemon, address: address.trim().to_owned() })
    }

    fn connect(&self) -> Connection {
        Builder::address(self.address.as_str()).unwrap().build().unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// polkitd's Authority, as far as the agent uses it.
struct FakeAuthority(Sender<String>);

#[zbus::interface(name = "org.freedesktop.PolicyKit1.Authority")]
impl FakeAuthority {
    fn register_authentication_agent(&self, _subject: (String, HashMap<String, OwnedValue>), locale: String, path: String) {
        let _ = self.0.send(format!("register {locale} {path}"));
    }

    fn unregister_authentication_agent(&self, _subject: (String, HashMap<String, OwnedValue>), path: String) {
        let _ = self.0.send(format!("unregister {path}"));
    }
}

/// A polkitd: owns polkitd's name and tells `calls` what agents ask of it.
fn polkitd(bus: &Bus, calls: Sender<String>) -> Connection {
    Builder::address(bus.address.as_str()).unwrap().serve_at(AUTHORITY_PATH, FakeAuthority(calls)).unwrap().name(AUTHORITY).unwrap().build().unwrap()
}

/// `BeginAuthentication` from `from` to the agent, on a thread of its own:
/// it returns when the agent answers.
fn begin(from: &Connection, agent: &str, cookie: &str) -> std::thread::JoinHandle<zbus::Result<()>> {
    let (from, agent, cookie) = (from.clone(), agent.to_owned(), cookie.to_owned());
    std::thread::spawn(move || {
        let details: HashMap<&str, &str> = HashMap::new();
        let identities: Vec<(&str, HashMap<&str, Value>)> = vec![("unix-user", HashMap::from([("uid", Value::U32(1000))]))];
        from.call_method(Some(agent.as_str()), PATH, Some(AGENT_IFACE), "BeginAuthentication", &("act", "msg", "", details, cookie.as_str(), identities)).map(drop)
    })
}

/// The next request the agent's thread would get, answered with `outcome`.
fn answer(inputs: &Receiver<Input>, cookie: &str, outcome: Outcome) {
    match inputs.recv_timeout(WAIT) {
        Ok(Input::Begin(req, reply)) => {
            assert_eq!(req.cookie, cookie);
            reply.send_blocking(outcome).unwrap();
        }
        other => panic!("expected a request, got {other:?}"),
    }
}

#[test]
fn the_agent_registers_again_with_a_restarted_polkitd() {
    let Some(bus) = Bus::start() else {
        eprintln!("no dbus-daemon: skipped");
        return;
    };
    let (calls_tx, calls) = mpsc::channel();
    let first = polkitd(&bus, calls_tx.clone());

    let conn = bus.connect();
    let agent = conn.unique_name().unwrap().to_string();
    let (to_driver, inputs) = driver::channel();
    let mut registration = Registration::register(conn, Subject::Session("7".into()), "ru_RU.UTF-8", to_driver).unwrap();
    assert_eq!(calls.recv_timeout(WAIT).unwrap(), format!("register ru_RU.UTF-8 {PATH}"));

    // polkitd is listened to; another program is not.
    let call = begin(&first, &agent, "c1");
    answer(&inputs, "c1", Outcome::Allowed);
    assert!(call.join().unwrap().is_ok());
    let stranger = bus.connect();
    let refused = begin(&stranger, &agent, "x").join().unwrap();
    assert!(matches!(refused, Err(zbus::Error::MethodError(ref name, ..)) if name.as_str().ends_with("NotAuthorized")), "{refused:?}");

    // polkitd stops: its requests are cancelled.
    let old = first.unique_name().unwrap().to_string();
    first.close().unwrap();
    assert!(matches!(inputs.recv_timeout(WAIT), Ok(Input::PolkitGone)));

    // A new polkitd under a new name: the agent registers again and takes its requests.
    let second = polkitd(&bus, calls_tx);
    assert_ne!(second.unique_name().unwrap().as_str(), old);
    assert_eq!(calls.recv_timeout(WAIT).unwrap(), format!("register ru_RU.UTF-8 {PATH}"));
    let call = begin(&second, &agent, "c2");
    answer(&inputs, "c2", Outcome::Cancelled);
    let cancelled = call.join().unwrap();
    assert!(matches!(cancelled, Err(zbus::Error::MethodError(ref name, ..)) if name.as_str().ends_with("Cancelled")), "{cancelled:?}");
    let refused = begin(&stranger, &agent, "y").join().unwrap();
    assert!(refused.is_err(), "still nobody else");

    registration.unregister();
    assert_eq!(calls.recv_timeout(WAIT).unwrap(), format!("unregister {PATH}"));
}
