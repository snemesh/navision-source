// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Saying an assistive client listens: `org.a11y.Status.IsEnabled` on the
//! session bus, which Orca sets too. Apps on AccessKit — NovaOS's own —
//! put their trees on the bus only while it is on, so the tools turn it on
//! when a window they are asked about has no tree yet, and back off
//! [`HOLD`] after their last call (or when this server ends), unless
//! someone else had it on.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zbus::blocking::Connection;

/// How long apps keep their trees after the last `ui_*` call.
pub const HOLD: Duration = Duration::from_secs(180);
/// How long a call waits for apps to register once it turned the setting on.
pub const SETTLE: Duration = Duration::from_millis(2000);

const DEST: &str = "org.a11y.Bus";
const PATH: &str = "/org/a11y/bus";
const STATUS: &str = "org.a11y.Status";

/// Where the setting lives: the session bus, a fake in tests.
pub trait Status: Send + 'static {
    fn enabled(&self) -> Result<bool, String>;
    fn set(&self, on: bool) -> Result<(), String>;
}

/// The session bus's `org.a11y.Status`.
pub struct Session(Connection);

impl Session {
    pub fn connect() -> Result<Self, String> {
        Connection::session().map(Self).map_err(|e| format!("no session bus: {e}"))
    }

    /// Session bus `address` (`None`: this server's own).
    pub fn connect_on(address: Option<&str>) -> Result<Self, String> {
        match address {
            None => Self::connect(),
            Some(a) => zbus::blocking::connection::Builder::address(a)
                .and_then(|b| b.build())
                .map(Self)
                .map_err(|e| format!("no session bus at {a}: {e}")),
        }
    }
}

impl Status for Session {
    fn enabled(&self) -> Result<bool, String> {
        let reply = self.0.call_method(Some(DEST), PATH, Some("org.freedesktop.DBus.Properties"), "Get", &(STATUS, "IsEnabled")).map_err(|e| e.to_string())?;
        let v: zbus::zvariant::OwnedValue = reply.body().deserialize().map_err(|e| e.to_string())?;
        bool::try_from(v).map_err(|e| e.to_string())
    }

    fn set(&self, on: bool) -> Result<(), String> {
        let value = zbus::zvariant::Value::from(on);
        self.0.call_method(Some(DEST), PATH, Some("org.freedesktop.DBus.Properties"), "Set", &(STATUS, "IsEnabled", value)).map(drop).map_err(|e| e.to_string())
    }
}

struct State<S> {
    status: S,
    /// This server turned it on, and turns it off again.
    ours: bool,
    /// When it did: apps register within [`SETTLE`] of it.
    since: Instant,
    last: Instant,
    /// A thread waits to turn it off.
    timer: bool,
}

/// The tools' hold on the setting.
pub struct Listen<S: Status> {
    state: Arc<Mutex<State<S>>>,
    hold: Duration,
}

impl<S: Status> Listen<S> {
    pub fn new(status: S, hold: Duration) -> Self {
        Self { state: Arc::new(Mutex::new(State { status, ours: false, since: Instant::now(), last: Instant::now(), timer: false })), hold }
    }

    /// A call needs trees: the hold is kept, and with `ask` (its window
    /// has none yet) apps are asked for them. While they may still be
    /// registering (within [`SETTLE`] of being asked, by this call or one
    /// running beside it), when to stop waiting for them.
    pub fn ensure(&self, ask: bool) -> Option<Instant> {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        st.last = now;
        let settling = |st: &State<S>| Some(st.since + SETTLE).filter(|&end| end > now);
        if st.ours {
            return settling(&st);
        }
        if !ask {
            return None;
        }
        match st.status.enabled() {
            Ok(true) | Err(_) => return None,
            Ok(false) => {}
        }
        if let Err(err) = st.status.set(true) {
            eprintln!("nova-mcp: cannot ask apps for their accessibility trees: {err}");
            return None;
        }
        st.ours = true;
        st.since = now;
        if !st.timer {
            st.timer = true;
            let (state, hold) = (self.state.clone(), self.hold);
            std::thread::spawn(move || release_after(&state, hold));
        }
        settling(&st)
    }

    /// Turn it off now, if it is ours.
    pub fn release(&self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if std::mem::take(&mut st.ours) {
            let _ = st.status.set(false);
        }
    }
}

impl<S: Status> Drop for Listen<S> {
    fn drop(&mut self) {
        self.release();
    }
}

/// Sleep until `hold` after the last call, then turn it off.
fn release_after<S: Status>(state: &Mutex<State<S>>, hold: Duration) {
    loop {
        let due = state.lock().unwrap_or_else(|e| e.into_inner()).last + hold;
        let now = Instant::now();
        if now < due {
            std::thread::sleep(due - now);
            continue;
        }
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if st.last + hold > Instant::now() {
            continue;
        }
        if std::mem::take(&mut st.ours) {
            let _ = st.status.set(false);
        }
        st.timer = false;
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Fake(Arc<Mutex<(bool, Vec<bool>)>>);

    impl Status for Fake {
        fn enabled(&self) -> Result<bool, String> {
            Ok(self.0.lock().unwrap().0)
        }
        fn set(&self, on: bool) -> Result<(), String> {
            let mut s = self.0.lock().unwrap();
            s.0 = on;
            s.1.push(on);
            Ok(())
        }
    }

    #[test]
    fn it_is_turned_on_once_and_off_after_the_hold() {
        let fake = Fake::default();
        let l = Listen::new(fake.clone(), Duration::from_millis(80));
        assert!(l.ensure(true).is_some(), "turned on: apps are settling");
        assert!(l.ensure(true).is_some(), "a call beside it waits for them too");
        std::thread::sleep(Duration::from_millis(50));
        l.ensure(true);
        std::thread::sleep(Duration::from_millis(50));
        assert!(fake.enabled().unwrap(), "not yet: the hold counts from the last call");
        std::thread::sleep(Duration::from_millis(120));
        assert!(!fake.enabled().unwrap(), "off after the hold");
        assert!(l.ensure(true).is_some(), "on again");
        drop(l);
        assert_eq!(fake.0.lock().unwrap().1, [true, false, true, false], "off when the server ends");
    }

    #[test]
    fn someone_elses_setting_is_left_alone() {
        let fake = Fake::default();
        fake.set(true).unwrap();
        let l = Listen::new(fake.clone(), Duration::from_millis(10));
        assert_eq!(l.ensure(true), None);
        let fresh = Fake::default();
        let l2 = Listen::new(fresh.clone(), Duration::from_millis(10));
        assert_eq!(l2.ensure(false), None, "a window with a tree asks nobody");
        assert!(!fresh.enabled().unwrap());
        drop(l);
        assert!(fake.enabled().unwrap(), "Orca turned it on: it stays on");
    }
}
