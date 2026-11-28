// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! logind's word on the session's lock: its `Lock` and `Unlock` signals
//! (`loginctl lock-session`, `lock-sessions`, the lid or idle with
//! logind's or systemd's lock action, `xss-lock`-style tools all go through
//! them) and the `LockedHint` property the session sets back, as GNOME
//! Shell and KDE do (org.freedesktop.login1(5)).
//!
//!
//! And the lock before sleep, as GNOME Shell does it: a delay inhibitor on
//! `sleep` is held while the session runs, logind's `PrepareForSleep(true)`
//! asks the session to lock ([`LockSignal::Sleep`]), and the inhibitor is
//! let go once the session says the locked screen is shown
//! ([`SessionHint::ready_to_sleep`]) — so the machine never wakes showing
//! the desktop. logind waits for that no longer than its own
//! `InhibitDelayMaxSec` (5 s by default) and sleeps anyway: a session that
//! never answers delays the sleep by that much and no more, which is why
//! there is no timer here. After the wake the inhibitor is taken again.
//!
//! Three threads, all asleep on their channel or the bus until something
//! happens: two read signals off the system bus (the session's, the
//! manager's), the third writes the hint and holds the inhibitor, so the
//! caller never waits on D-Bus.

use std::sync::mpsc;
use zbus::{
    blocking::{Connection, Proxy},
    zvariant::OwnedObjectPath,
};

const BUS: &str = "org.freedesktop.login1";

/// What logind asks of the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockSignal {
    Lock,
    Unlock,
    /// The machine is about to sleep: lock, then say
    /// [`SessionHint::ready_to_sleep`].
    Sleep,
}

/// The session's side towards logind: tell it whether the screen is locked.
pub trait SessionHint: Send {
    fn set_locked_hint(&self, locked: bool);
    /// The answer to [`LockSignal::Sleep`]: the locked screen is shown (or
    /// nothing can lock it), the machine may sleep.
    fn ready_to_sleep(&self);
}

/// What the thread that writes to logind is told.
enum Tell {
    Hint(bool),
    /// The sleep need not wait for us any longer.
    Ready,
    /// The machine woke: the next sleep waits for the lock again.
    Awake,
}

/// Why logind should wait with the sleep, as `systemd-inhibit --list` shows it.
const WHY: &str = "NovaOS locks the screen before sleep";

/// This process's logind session: its signals go to the callback, its
/// hint goes out on a thread of its own. Dropping it stops the hint thread;
/// the signal thread ends with the bus connection.
pub struct Login1 {
    tell: mpsc::Sender<Tell>,
}

impl SessionHint for Login1 {
    fn set_locked_hint(&self, locked: bool) {
        // The thread is gone only with a broken bus: nothing to tell then.
        let _ = self.tell.send(Tell::Hint(locked));
    }

    fn ready_to_sleep(&self) {
        let _ = self.tell.send(Tell::Ready);
    }
}

/// A delay inhibitor on `sleep`: logind waits with the sleep while the
/// descriptor is open. `None` (logged): the sleep does not wait, the lock
/// is still asked for.
fn inhibit(manager: &Proxy<'static>) -> Option<zbus::zvariant::OwnedFd> {
    match manager.call("Inhibit", &("sleep", "NovaOS", WHY, "delay")) {
        Ok(fd) => Some(fd),
        Err(err) => {
            eprintln!("logind: no delay of the sleep for the lock: {err}");
            None
        }
    }
}

impl Login1 {
    /// The session of this process on the system bus.
    pub fn watch(on: impl FnMut(LockSignal) + Send + 'static) -> Result<Self, String> {
        let bus = Connection::system().map_err(|e| format!("system bus: {e}"))?;
        Self::watch_on(bus, on)
    }

    /// The session of this process on `bus` (a test's private bus).
    pub(crate) fn watch_on(bus: Connection, on: impl FnMut(LockSignal) + Send + 'static) -> Result<Self, String> {
        let manager = Proxy::new_owned(bus.clone(), BUS.to_owned(), "/org/freedesktop/login1".to_owned(), "org.freedesktop.login1.Manager".to_owned())
            .map_err(|e| e.to_string())?;
        let path: OwnedObjectPath = manager.call("GetSessionByPID", &(std::process::id())).map_err(|e| format!("our logind session: {e}"))?;
        let session = Proxy::new_owned(bus, BUS.to_owned(), path, "org.freedesktop.login1.Session".to_owned()).map_err(|e| e.to_string())?;
        let signals = session.receive_all_signals().map_err(|e| format!("logind's signals: {e}"))?;
        let sleeps = manager.receive_signal("PrepareForSleep").map_err(|e| format!("logind's sleep signal: {e}"))?;
        let (tell, told) = mpsc::channel::<Tell>();
        let on = std::sync::Arc::new(std::sync::Mutex::new(on));
        let heard = on.clone();
        std::thread::Builder::new()
            .name("logind-lock".into())
            .spawn(move || {
                for msg in signals {
                    if let Some(signal) = msg.header().member().and_then(|m| signal_of(m.as_str())) {
                        (heard.lock().unwrap_or_else(|e| e.into_inner()))(signal);
                    }
                }
            })
            .map_err(|e| format!("logind's signal thread: {e}"))?;
        let woke = tell.clone();
        std::thread::Builder::new()
            .name("logind-sleep".into())
            .spawn(move || {
                for msg in sleeps {
                    match msg.body().deserialize::<bool>() {
                        Ok(true) => (on.lock().unwrap_or_else(|e| e.into_inner()))(LockSignal::Sleep),
                        Ok(false) => drop(woke.send(Tell::Awake)),
                        Err(err) => eprintln!("logind: PrepareForSleep: {err}"),
                    }
                }
            })
            .map_err(|e| format!("logind's sleep thread: {e}"))?;
        std::thread::Builder::new()
            .name("logind-hint".into())
            .spawn(move || {
                let mut waits = inhibit(&manager);
                while let Ok(what) = told.recv() {
                    match what {
                        Tell::Hint(mut locked) => {
                            // Only the latest of a burst matters.
                            let mut next = None;
                            while let Ok(later) = told.try_recv() {
                                match later {
                                    Tell::Hint(l) => locked = l,
                                    other => {
                                        next = Some(other);
                                        break;
                                    }
                                }
                            }
                            if let Err(err) = session.call::<_, _, ()>("SetLockedHint", &(locked)) {
                                eprintln!("logind: SetLockedHint({locked}): {err}");
                            }
                            match next {
                                Some(Tell::Ready) => waits = None,
                                Some(Tell::Awake) if waits.is_none() => waits = inhibit(&manager),
                                _ => {}
                            }
                        }
                        // Closing the descriptor lets the sleep go on.
                        Tell::Ready => waits = None,
                        Tell::Awake if waits.is_none() => waits = inhibit(&manager),
                        Tell::Awake => {}
                    }
                }
            })
            .map_err(|e| format!("logind's hint thread: {e}"))?;
        Ok(Self { tell })
    }
}

/// The signal a member name is, if it is one of the lock's.
fn signal_of(member: &str) -> Option<LockSignal> {
    match member {
        "Lock" => Some(LockSignal::Lock),
        "Unlock" => Some(LockSignal::Unlock),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Command, Stdio},
        sync::mpsc::Sender,
        time::Duration,
    };
    use zbus::{blocking::connection::Builder, object_server::SignalEmitter};

    #[test]
    fn only_lock_and_unlock_are_ours() {
        assert_eq!(signal_of("Lock"), Some(LockSignal::Lock));
        assert_eq!(signal_of("Unlock"), Some(LockSignal::Unlock));
        assert_eq!(signal_of("PauseDevice"), None);
        assert_eq!(signal_of("PrepareForSleep"), None, "the manager's, not the session's: heard on its own path");
    }

    /// A private bus, gone with the test.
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
    }

    impl Drop for Bus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    const SESSION: &str = "/org/freedesktop/login1/session/_31";

    /// Tells `true` for each inhibitor taken and `false` once it is let go.
    struct Manager(Sender<bool>);

    #[zbus::interface(name = "org.freedesktop.login1.Manager")]
    impl Manager {
        #[zbus(name = "GetSessionByPID")]
        fn get_session_by_pid(&self, _pid: u32) -> OwnedObjectPath {
            OwnedObjectPath::try_from(SESSION).unwrap()
        }

        fn inhibit(&self, what: &str, _who: &str, _why: &str, mode: &str) -> zbus::fdo::Result<zbus::zvariant::OwnedFd> {
            assert_eq!((what, mode), ("sleep", "delay"));
            let (mut ours, theirs) = std::io::pipe().map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
            let (taken, gone) = (self.0.clone(), self.0.clone());
            let _ = taken.send(true);
            std::thread::spawn(move || {
                // The end of the pipe: the session closed its descriptor.
                let _ = std::io::Read::read(&mut ours, &mut [0u8; 1]);
                let _ = gone.send(false);
            });
            Ok(std::os::fd::OwnedFd::from(theirs).into())
        }

        #[zbus(signal)]
        async fn prepare_for_sleep(emitter: &SignalEmitter<'_>, start: bool) -> zbus::Result<()>;
    }

    struct Session(Sender<bool>);

    #[zbus::interface(name = "org.freedesktop.login1.Session")]
    impl Session {
        fn set_locked_hint(&self, locked: bool) {
            let _ = self.0.send(locked);
        }

        #[zbus(signal)]
        async fn lock(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

        #[zbus(signal)]
        async fn unlock(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
    }

    #[test]
    fn logind_locks_and_unlocks_and_hears_the_hint() {
        let Some(bus) = Bus::start() else {
            eprintln!("no dbus-daemon: skipped");
            return;
        };
        let (hints, hinted) = mpsc::channel();
        let (waits, waited) = mpsc::channel();
        let logind = Builder::address(bus.address.as_str())
            .unwrap()
            .serve_at("/org/freedesktop/login1", Manager(waits))
            .unwrap()
            .serve_at(SESSION, Session(hints))
            .unwrap()
            .name(BUS)
            .unwrap()
            .build()
            .unwrap();
        let (heard, signals) = mpsc::channel();
        let ours = Builder::address(bus.address.as_str()).unwrap().build().unwrap();
        let session = Login1::watch_on(ours, move |s| {
            let _ = heard.send(s);
        }).unwrap();

        let emitter = SignalEmitter::new(logind.inner(), SESSION).unwrap();
        let wait = Duration::from_secs(10);
        zbus::block_on(Session::lock(&emitter)).unwrap();
        assert_eq!(signals.recv_timeout(wait), Ok(LockSignal::Lock));
        session.set_locked_hint(true);
        assert_eq!(hinted.recv_timeout(wait), Ok(true));
        zbus::block_on(Session::unlock(&emitter)).unwrap();
        assert_eq!(signals.recv_timeout(wait), Ok(LockSignal::Unlock));
        session.set_locked_hint(false);
        assert_eq!(hinted.recv_timeout(wait), Ok(false));

        // The sleep waits for the lock: an inhibitor is held from the
        // start, let go when the session says the lock is shown, and taken
        // again after the wake.
        assert_eq!(waited.recv_timeout(wait), Ok(true), "the sleep waits for us from the start");
        let manager = SignalEmitter::new(logind.inner(), "/org/freedesktop/login1").unwrap();
        zbus::block_on(Manager::prepare_for_sleep(&manager, true)).unwrap();
        assert_eq!(signals.recv_timeout(wait), Ok(LockSignal::Sleep));
        assert!(waited.recv_timeout(Duration::from_millis(200)).is_err(), "held until the session is ready");
        session.set_locked_hint(true);
        session.ready_to_sleep();
        assert_eq!(hinted.recv_timeout(wait), Ok(true));
        assert_eq!(waited.recv_timeout(wait), Ok(false), "ready: the machine may sleep");
        zbus::block_on(Manager::prepare_for_sleep(&manager, false)).unwrap();
        assert_eq!(waited.recv_timeout(wait), Ok(true), "awake: the next sleep waits again");
        // Locked already when the next sleep comes: ready at once.
        zbus::block_on(Manager::prepare_for_sleep(&manager, true)).unwrap();
        assert_eq!(signals.recv_timeout(wait), Ok(LockSignal::Sleep));
        session.ready_to_sleep();
        assert_eq!(waited.recv_timeout(wait), Ok(false));
    }
}
