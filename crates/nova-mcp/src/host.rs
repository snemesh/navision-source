// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How tools reach this desktop: the compositor's control socket — the
//! user's, or «Стол агента» while the agent works there ([`Target`]) — and
//! the user's home folder.
//!
//! Calls run in parallel, so the desktop a call acts on is taken once, when
//! it begins ([`begin`]), and kept for the whole call: a `desk_use` arriving
//! meanwhile does not send half of a call's requests to the other desktop.
//! Switching desktops ([`ToolSet::switches_desk`](crate::tools::ToolSet::switches_desk))
//! waits for the calls under way and holds back new ones until it is done,
//! so a click sent while `desk_open` starts the desk lands on the new desk.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

/// A compositor error as the model reads it.
pub fn nova(err: nova_ipc::Error) -> String {
    format!("NovaOS: {err}")
}

/// A tool call the agent may give up (`notifications/cancelled`, `crate::rpc`):
/// a call that waits on a connection for the user hangs it here, and giving
/// up shuts that connection, so the wait ends and NovaOS takes its question
/// down — a thread is not stopped from outside, a socket is.
#[derive(Debug, Default)]
pub struct Cancel {
    given_up: std::sync::atomic::AtomicBool,
    waits_on: Mutex<Option<std::os::unix::net::UnixStream>>,
}

impl Cancel {
    /// The agent gave the call up: the connection it waits on, if any, ends.
    pub fn cancel(&self) {
        self.given_up.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(stream) = self.waits_on.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    }

    pub fn cancelled(&self) -> bool {
        self.given_up.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The call waits on `stream` now: giving up ends it (at once, when
    /// the call was given up already).
    pub fn waits_on(&self, stream: std::os::unix::net::UnixStream) {
        *self.waits_on.lock().unwrap_or_else(|e| e.into_inner()) = Some(stream);
        if self.cancelled() {
            self.cancel();
        }
    }
}

thread_local! {
    /// The [`Cancel`] of the tool call this thread runs.
    static CANCEL: RefCell<Option<std::sync::Arc<Cancel>>> = const { RefCell::new(None) };
}

/// Run `f` as the call `cancel` gives up ([`cancel_of_call`] inside it).
pub fn with_cancel<R>(cancel: std::sync::Arc<Cancel>, f: impl FnOnce() -> R) -> R {
    let before = CANCEL.with(|c| c.borrow_mut().replace(cancel));
    let done = f();
    CANCEL.with(|c| *c.borrow_mut() = before);
    done
}

/// The [`Cancel`] of the call this thread runs, when it has one.
pub fn cancel_of_call() -> Option<std::sync::Arc<Cancel>> {
    CANCEL.with(|c| c.borrow().clone())
}

/// Which desktop the tools act on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Target {
    /// No explicit choice yet: desktop tools open the testing environment.
    #[default]
    Automatic,
    /// The user's own desktop, which the user lent (`desk_use("user")`:
    /// NovaOS asked them, `crate::tools::agent_desk`).
    User,
    /// The agent desk on this control socket.
    Agent(PathBuf),
    /// Stand `name` (a build under test, `crate::tools::stand`) on this
    /// control socket.
    Stand { name: String, socket: PathBuf },
}

impl Target {
    /// For the model: «the user's desktop», «your desktop», «the stand …».
    pub fn name(&self) -> String {
        match self {
            Target::Automatic => "the testing desktop (not opened yet)".into(),
            Target::User => "the user's desktop".into(),
            Target::Agent(_) => "your desktop («Стол агента»)".into(),
            Target::Stand { name, .. } => format!("the stand «{name}» (a build under test)"),
        }
    }
}

/// The desktop the tools act on and the gate of switching it: a switch
/// holds the gate for writing, every other call for reading.
pub struct Switch {
    gate: RwLock<()>,
    target: Mutex<Target>,
}

/// This process's switch: one `desk_use` and every tool set follows, none
/// of them knows.
static SWITCH: Switch = Switch::new();

thread_local! {
    /// The target of the call this thread runs, taken when it began.
    static CALL: RefCell<Option<Target>> = const { RefCell::new(None) };
    static TESTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A call under way: the gate it holds and the target it acts on. The
/// thread's target before it comes back when it ends.
pub struct Call<'a> {
    _gate: Gate<'a>,
    before: Option<Target>,
    before_testing: bool,
}

/// A guard is held for its unlock on drop, never read.
enum Gate<'a> {
    Read(#[allow(dead_code)] RwLockReadGuard<'a, ()>), // held, not read
    Write(#[allow(dead_code)] RwLockWriteGuard<'a, ()>), // held, not read
}

impl Switch {
    pub const fn new() -> Self {
        Self { gate: RwLock::new(()), target: Mutex::new(Target::Automatic) }
    }

    /// Begin a call on this thread: a switch (`switches`) waits for the
    /// calls under way, any other call for a switch under way; then the
    /// target is taken for the whole call.
    pub fn begin(&self, switches: bool) -> Call<'_> {
        self.begin_routed(switches, false)
    }

    pub fn begin_routed(&self, switches: bool, testing: bool) -> Call<'_> {
        let gate = if switches {
            Gate::Write(self.gate.write().unwrap_or_else(|e| e.into_inner()))
        } else {
            let read = self.gate.read().unwrap_or_else(|e| e.into_inner());
            if testing && self.current() == Target::Automatic {
                drop(read);
                Gate::Write(self.gate.write().unwrap_or_else(|e| e.into_inner()))
            } else { Gate::Read(read) }
        };
        let now = self.current();
        let before = CALL.with(|c| c.borrow_mut().replace(now));
        let before_testing = TESTING.with(|t| t.replace(testing));
        Call { _gate: gate, before, before_testing }
    }

    fn current(&self) -> Target {
        self.target.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The target of the call this thread runs, else the current one.
    pub fn target(&self) -> Target {
        CALL.with(|c| c.borrow().clone()).unwrap_or_else(|| self.current())
    }

    /// Point the calls that begin from now on at `target`; the call that
    /// switches acts on it too for the rest of it.
    pub fn set(&self, target: Target) {
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = target.clone();
        CALL.with(|c| {
            let mut c = c.borrow_mut();
            if c.is_some() {
                *c = Some(target);
            }
        });
    }
}

impl Default for Switch {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Call<'_> {
    fn drop(&mut self) {
        let before = self.before.take();
        CALL.with(|c| *c.borrow_mut() = before);
        TESTING.with(|t| t.set(self.before_testing));
    }
}

/// Begin a tool call on this thread ([`Switch::begin`]).
pub fn begin(switches: bool) -> Call<'static> {
    SWITCH.begin(switches)
}

/// A GUI call may open the testing desktop while holding the switch gate.
pub fn begin_routed(switches: bool, testing: bool) -> Call<'static> {
    SWITCH.begin_routed(switches, testing)
}

/// The desktop this call acts on.
pub fn target() -> Target {
    SWITCH.target()
}

pub fn set_target(target: Target) {
    SWITCH.set(target);
}

/// The compositor the tools act on ([`target`]): one connection per call,
/// so calls on different threads never wait on each other's replies.
pub fn connect() -> Result<nova_ipc::Client, String> {
    // Lazy: invalid arguments never start a desktop. Failure leaves the target
    // automatic; a test can never silently fall back to the user's compositor.
    if target() == Target::Automatic && TESTING.with(|t| t.get()) {
        crate::tools::agent_desk::open(None)?;
    }
    connect_on(&target())
}

/// The compositor of `target`: what a test session uses for its pictures,
/// on the desktop it started on whatever the calls act on later.
pub fn connect_on(target: &Target) -> Result<nova_ipc::Client, String> {
    match target {
        Target::Automatic | Target::User => connect_user(),
        Target::Agent(path) | Target::Stand { socket: path, .. } => connect_agent(path),
    }
}

/// The user's own compositor, whatever the target: the agent desk is
/// opened there; an explicit user choice reaches that same socket.
pub fn connect_user() -> Result<nova_ipc::Client, String> {
    nova_ipc::Client::connect().map_err(nova)
}

fn connect_agent(path: &Path) -> Result<nova_ipc::Client, String> {
    nova_ipc::Client::connect_to(path)
        .map_err(|e| format!("NovaOS: the agent desk does not answer ({e}): it was closed? desk_open starts it again"))
}

/// Tests of this process that hold a call open on [`SWITCH`] (the server's
/// slow calls) or switch it take this first: a switch waits for the calls
/// under way, and a call that begins behind a waiting switch waits too —
/// a fast call stuck behind another test's switch behind a slow call that
/// waits for that fast one (seen in CI 2026-11-03, `a_slow_call_does_not_hold_a_fast_one`).
#[cfg(test)]
pub(crate) fn one_test_on_the_switch() -> std::sync::MutexGuard<'static, ()> {
    static TESTS: Mutex<()> = Mutex::new(());
    TESTS.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        sync::{mpsc, Arc},
        thread,
        time::{Duration, Instant},
    };

    fn agent(name: &str) -> Target {
        Target::Agent(PathBuf::from(name))
    }

    #[test]
    fn a_call_keeps_the_target_it_began_with() {
        let switch = Arc::new(Switch::new());
        let call = switch.begin(false);
        // Another thread points the tools elsewhere (desk_status finding the desk closed).
        let other = switch.clone();
        thread::spawn(move || other.set(agent("/a"))).join().unwrap();
        assert_eq!(switch.target(), Target::Automatic, "this call goes on where it began");
        drop(call);
        assert_eq!(switch.target(), agent("/a"), "the next one acts on the new target");
        let _call = switch.begin(false);
        assert_eq!(switch.target(), agent("/a"));
    }

    #[test]
    fn calls_wait_for_a_switch_and_act_on_its_desk() {
        let switch: &'static Switch = Box::leak(Box::new(Switch::new()));
        let (opening, opened) = mpsc::channel();
        let open = thread::spawn(move || {
            let _call = switch.begin(true);
            opening.send(()).unwrap();
            // desk_open waits for the desk to answer…
            thread::sleep(Duration::from_millis(150));
            switch.set(agent("/desk"));
            assert_eq!(switch.target(), agent("/desk"), "the switching call acts on it too");
        });
        opened.recv().unwrap();
        let asked = Instant::now();
        let click = thread::spawn(move || {
            let _call = switch.begin(false);
            switch.target()
        });
        assert_eq!(click.join().unwrap(), agent("/desk"), "a click sent during desk_open lands on the new desk");
        assert!(asked.elapsed() >= Duration::from_millis(100), "it waited for the switch");
        open.join().unwrap();
    }

    #[test]
    fn a_switch_waits_for_the_calls_under_way() {
        let switch: &'static Switch = Box::leak(Box::new(Switch::new()));
        let (begun, wait) = mpsc::channel();
        let long = thread::spawn(move || {
            let _call = switch.begin(false);
            begun.send(()).unwrap();
            thread::sleep(Duration::from_millis(150));
            switch.target()
        });
        wait.recv().unwrap();
        let switched = thread::spawn(move || {
            let _call = switch.begin(true);
            switch.set(agent("/b"));
        });
        assert_eq!(long.join().unwrap(), Target::Automatic, "the call under way finished where it began");
        switched.join().unwrap();
        assert_eq!(switch.target(), agent("/b"));
    }

    #[test]
    fn giving_up_a_call_ends_its_wait_on_novaos() {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let cancel = std::sync::Arc::new(Cancel::default());
        let waiting = {
            let (cancel, ours) = (cancel.clone(), ours.try_clone().unwrap());
            thread::spawn(move || {
                cancel.waits_on(ours.try_clone().unwrap());
                let mut line = String::new();
                std::io::BufRead::read_line(&mut std::io::BufReader::new(ours), &mut line)
            })
        };
        // Whether the wait began before or after: either way it ends.
        cancel.cancel();
        assert_eq!(waiting.join().unwrap().unwrap(), 0, "the wait ends as a closed connection");
        assert!(cancel.cancelled());
        let late = Cancel::default();
        late.cancel();
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        late.waits_on(a.try_clone().unwrap());
        let mut buf = [0u8; 1];
        assert_eq!(std::io::Read::read(&mut &a, &mut buf).unwrap(), 0, "a wait begun after giving up ends at once");
        drop(theirs);
    }

    /// The one test that switches this process's target: every tool's
    /// connection follows it, and back.
    #[test]
    fn every_connection_follows_the_target() {
        let _alone = one_test_on_the_switch();
        let before = target();
        let dir = std::env::temp_dir().join(format!("nova-mcp-target-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("comp-agent.sock");
        let listener = nova_ipc::Listener::bind(&socket).unwrap();
        {
            let _call = begin(true);
            set_target(Target::Agent(socket.clone()));
        }
        let call = begin(false);
        assert!(connect().is_ok(), "the agent desk's socket answers");
        assert!(listener.accept().is_ok(), "and that is where the tool connected");
        drop(listener);
        let err = connect().err().expect("a closed desk does not answer");
        assert!(err.contains("desk_open"), "{err}");
        drop(call);
        set_target(Target::User);
        assert_eq!(target(), Target::User);
        // Back as it was: the other tests of the switch start where they expect (#2000).
        set_target(before);
        let _ = std::fs::remove_dir_all(dir);
    }
}
