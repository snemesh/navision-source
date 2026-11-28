// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The system locks the session too: logind's `Lock` (`loginctl
//! lock-session`, the lid, idle) brings up NovaOS's own lock screen, its
//! `Unlock` opens that screen, and logind hears back whether the screen is
//! locked (`LockedHint`), whoever locked it — as GNOME Shell does.
//! Everything on D-Bus happens on threads of `nova_auth::logind`, starting
//! with the connection; the compositor only hears what happened.

use crate::state::NovaState;
use nova_auth::logind::{Login1, LockSignal, SessionHint};
use smithay::reexports::calloop::channel;

/// What the logind threads tell the compositor.
enum Heard {
    /// Connected: the handle the hint goes out through.
    Ready(Login1),
    Signal(LockSignal),
}

/// The lock's link to logind, kept across unlocks.
#[derive(Default)]
pub struct Logind {
    session: Option<Box<dyn SessionHint>>,
    /// What logind was last told.
    hinted: Option<bool>,
    /// logind waits with the machine's sleep for the locked screen
    /// ([`LockSignal::Sleep`]) until [`Self::ready`].
    sleeping: bool,
}

impl Logind {
    /// Tell logind `locked` if that is news to it.
    fn hint(&mut self, locked: bool) {
        let Some(session) = &self.session else { return };
        if self.hinted != Some(locked) {
            session.set_locked_hint(locked);
            self.hinted = Some(locked);
        }
    }

    /// Whether a frame shown now matters to a sleep that waits for the lock.
    pub(super) fn sleep_waits(&self) -> bool {
        self.sleeping
    }

    /// The locked screen is shown, or nothing can lock it: a sleep that
    /// waited for it goes on. Said once per sleep.
    pub(super) fn ready(&mut self) {
        if std::mem::take(&mut self.sleeping) {
            if let Some(session) = &self.session {
                session.ready_to_sleep();
            }
        }
    }
}

impl NovaState {
    /// Listen to logind for the session (the monitors' session only).
    pub fn listen_logind(&mut self) {
        let (tx, rx) = channel::channel::<Heard>();
        let inserted = self.loop_handle.insert_source(rx, |event, _, state| {
            let channel::Event::Msg(heard) = event else { return };
            match heard {
                Heard::Ready(session) => {
                    state.lock.logind.session = Some(Box::new(session));
                    let locked = state.lock.hides_desktop();
                    state.lock.logind.hint(locked);
                }
                Heard::Signal(signal) => state.logind_signal(signal),
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "cannot hear logind: its Lock goes unheard");
            return;
        }
        let spawned = nova_panic::spawn("logind-connect", move || {
            let signals = tx.clone();
            match Login1::watch(move |s| drop(signals.send(Heard::Signal(s)))) {
                Ok(session) => drop(tx.send(Heard::Ready(session))),
                Err(err) => tracing::warn!(%err, "logind is not listened to: its Lock goes unheard"),
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to reach logind: its Lock goes unheard");
        }
    }

    fn logind_signal(&mut self, signal: LockSignal) {
        match signal {
            LockSignal::Lock => {
                tracing::info!("logind asks to lock the session");
                self.lock_own();
            }
            // Only NovaOS's own screen: a locker's lock is the locker's to end.
            LockSignal::Unlock if self.own_lock_shown() && !self.greeter_shown() => {
                tracing::info!("logind asks to unlock the session");
                self.unlock_own();
            }
            LockSignal::Unlock => tracing::info!("logind asks to unlock; the screen is not NovaOS's own lock, nothing to do"),
            LockSignal::Sleep => self.lock_before_sleep(),
        }
    }

    /// The machine is about to sleep and logind waits for the lock: it
    /// must not wake showing the desktop. Locked already (by anyone), or
    /// nothing could unlock (no `nova-auth`): ready at once. Else the sleep
    /// goes on when every output has shown a locked frame
    /// ([`NovaState::lock_frames_check`]); logind itself waits no longer
    /// than its `InhibitDelayMaxSec` (`nova_auth::logind`).
    fn lock_before_sleep(&mut self) {
        self.lock.logind.sleeping = true;
        if self.lock.hides_desktop() {
            tracing::info!("the machine is going to sleep: locked already");
            return self.lock.logind.ready();
        }
        tracing::info!("the machine is going to sleep: locking the session first");
        self.lock_own();
        if !self.lock.hides_desktop() {
            self.lock.logind.ready();
        }
    }

    /// The lock changed: logind hears whether it is locked now.
    pub(super) fn hint_logind(&mut self) {
        let locked = self.lock.hides_desktop();
        self.lock.logind.hint(locked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    struct Fake(Arc<Mutex<Vec<bool>>>);

    impl SessionHint for Fake {
        fn set_locked_hint(&self, locked: bool) {
            self.0.lock().unwrap().push(locked);
        }

        fn ready_to_sleep(&self) {
            // Told apart from the hints by where it falls among them.
            self.0.lock().unwrap().push(false);
        }
    }

    #[test]
    fn a_sleep_that_waits_hears_ready_once() {
        let mut l = Logind::default();
        let sent: Arc<Mutex<Vec<bool>>> = Arc::default();
        l.session = Some(Box::new(Fake(sent.clone())));
        l.ready();
        assert!(sent.lock().unwrap().is_empty(), "no sleep waits: nothing to say");
        l.sleeping = true;
        assert!(l.sleep_waits());
        l.ready();
        l.ready();
        assert_eq!(sent.lock().unwrap().len(), 1, "once per sleep");
        assert!(!l.sleep_waits());
    }

    #[test]
    fn logind_hears_each_change_once() {
        let mut l = Logind::default();
        l.hint(true);
        assert_eq!(l.hinted, None, "not connected: nothing told, nothing remembered");
        let sent: Arc<Mutex<Vec<bool>>> = Arc::default();
        l.session = Some(Box::new(Fake(sent.clone())));
        for locked in [true, true, false, false, true] {
            l.hint(locked);
        }
        assert_eq!(*sent.lock().unwrap(), [true, false, true]);
    }
}
