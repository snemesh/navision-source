// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A wake at one set moment, drawn or not: the turn of the next copy of a
//! text not saved yet (`keep`). A frame's deadline (`App::redraw_at`) is no
//! use for it: a hidden window is not drawn. The thread sleeps until the
//! moment, wakes the window's loop once and ends; none runs while no moment
//! is set, so an editor with nothing to keep wakes nothing. Its sleep is
//! no job of the window's (`nova_jobs::Job`): a window waiting for its turn
//! to keep a text is at rest.

use nova_app::Waker;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Instant;

#[derive(Default)]
struct State {
    at: Option<Instant>,
    /// A thread sleeps until `at`.
    running: bool,
    /// The window is gone: the thread ends without waking it.
    gone: bool,
    /// The last thread, for a test to see it end.
    #[cfg(test)]
    thread: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    moved: Condvar,
}

pub(super) struct Alarm {
    shared: Arc<Shared>,
    wake: Waker,
}

impl Alarm {
    pub(super) fn new(wake: Waker) -> Self {
        Self { shared: Arc::default(), wake }
    }

    /// Wake the window at `at` (a moment passed: at once); None: not at all.
    /// The moment set last is the one.
    pub(super) fn set(&self, at: Option<Instant>) {
        let mut st = lock(&self.shared);
        if st.at == at {
            return;
        }
        st.at = at;
        if st.running {
            self.shared.moved.notify_one();
            return;
        }
        if at.is_none() {
            return;
        }
        st.running = true;
        drop(st);
        let (shared, wake) = (self.shared.clone(), self.wake.clone());
        let spawned = std::thread::Builder::new().name("nova-editor-alarm".into()).spawn(move || sleep(&shared, &wake));
        #[cfg(test)]
        let spawned = spawned.map(|t| lock(&self.shared).thread = Some(t));
        if let Err(err) = spawned {
            // The copy then waits for the window's next event or answer.
            tracing::warn!(%err, "no thread to wake the editor when a text is due to be kept");
            let mut st = lock(&self.shared);
            (st.running, st.at) = (false, None);
        }
    }

    /// Until the thread that runs, if any, has ended.
    #[cfg(test)]
    fn ended(&self) {
        let thread = lock(&self.shared).thread.take();
        if let Some(t) = thread {
            t.join().unwrap();
        }
    }
}

impl Drop for Alarm {
    fn drop(&mut self) {
        lock(&self.shared).gone = true;
        self.shared.moved.notify_one();
    }
}

fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sleep until the moment set, wake the window, end; the flag goes down
/// under the same lock that found nothing set, so a moment set after it
/// starts a thread.
fn sleep(shared: &Shared, wake: &Waker) {
    let mut st = lock(shared);
    loop {
        let at = match (st.gone, st.at) {
            (false, Some(at)) => at,
            _ => {
                st.running = false;
                return;
            }
        };
        let now = Instant::now();
        if now < at {
            st = shared.moved.wait_timeout(st, at - now).unwrap_or_else(|e| e.into_inner()).0;
            continue;
        }
        st.at = None;
        drop(st);
        wake();
        st = lock(shared);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    /// A long insurance only: the wake comes in milliseconds.
    const LIMIT: Duration = Duration::from_secs(60);

    fn counted() -> (Alarm, Receiver<Instant>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        (Alarm::new(Arc::new(move || {
            let _ = tx.lock().unwrap().send(Instant::now());
        })), rx)
    }

    #[test]
    fn wakes_once_at_its_moment_and_ends() {
        let (alarm, woke) = counted();
        alarm.set(None);
        assert!(!lock(&alarm.shared).running, "nothing set: no thread");
        let (t0, wait) = (Instant::now(), Duration::from_millis(40));
        alarm.set(Some(t0 + wait));
        assert!(woke.recv_timeout(LIMIT).unwrap() >= t0 + wait, "not before its moment");
        alarm.ended();
        assert!(woke.try_recv().is_err(), "once");
        assert!(!lock(&alarm.shared).running);
        // Set again, after the thread ended: a new one wakes.
        alarm.set(Some(Instant::now()));
        woke.recv_timeout(LIMIT).unwrap();
        alarm.ended();
    }

    #[test]
    fn the_moment_set_last_is_the_one() {
        let (alarm, woke) = counted();
        alarm.set(Some(Instant::now() + Duration::from_secs(3600)));
        alarm.set(Some(Instant::now()));
        woke.recv_timeout(LIMIT).unwrap();
        alarm.set(Some(Instant::now() + Duration::from_secs(3600)));
        alarm.set(None);
        alarm.ended();
        assert!(woke.try_recv().is_err(), "taken back: no wake");
    }

    #[test]
    fn a_window_gone_ends_its_thread() {
        let (alarm, woke) = counted();
        alarm.set(Some(Instant::now() + Duration::from_secs(3600)));
        let shared = alarm.shared.clone();
        drop(alarm);
        let thread = lock(&shared).thread.take();
        thread.unwrap().join().unwrap();
        assert!(woke.try_recv().is_err() && !lock(&shared).running);
    }
}
