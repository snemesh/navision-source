// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Telling the apps of the sessions put away and brought back, in the
//! order of the presses: one thread at a time sets their archives, so the
//! last press is what the app keeps (#2512). The thread starts with a
//! press while none is at it and ends when nothing is left to tell.

use super::hands::Hands;
use super::Done;
use nova_agent::Provider;
use std::collections::VecDeque;
use std::sync::{mpsc::Sender, Arc, Mutex, PoisonError};

/// Sessions of their providers, and the archive to set for them.
type Telling = (Vec<(Provider, String)>, bool);

/// The tellings not done yet, oldest first, and whether a thread is at them.
#[derive(Default)]
struct Queue {
    waiting: VecDeque<Telling>,
    busy: bool,
}

/// The apps' tellings of a window, one after another.
#[derive(Clone, Default)]
pub(crate) struct Teller(Arc<Mutex<Queue>>);

impl Teller {
    /// Set the apps' archive of `sessions` to `archived` after what was
    /// asked before, off the window's thread: each telling's answer goes
    /// to `tx`, and `wake` wakes the window.
    pub(crate) fn tell(&self, telling: Telling, hands: Arc<dyn Hands>, tx: Sender<Done>, wake: nova_agent::Waker) {
        {
            let mut q = self.queue();
            q.waiting.push_back(telling);
            if q.busy {
                // The thread at it takes this one after the earlier ones.
                return;
            }
            q.busy = true;
        }
        let me = self.clone();
        let woken = wake.clone();
        let spawned = nova_jobs::spawn("nova-brain-shelf", wake, move || {
            // A panic in the hands lets the next press start a thread again.
            let _idle = Idle(me.clone());
            while let Some((sessions, archived)) = me.next() {
                let failed = sessions.iter().filter_map(|(provider, id)| hands.archive(*provider, id, archived).err()).next();
                if let Some(err) = &failed {
                    tracing::warn!(%err, "brain: an app's archive of a session is not set");
                }
                let _ = tx.send(Done::Told(failed));
                woken();
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "brain: no thread for the sessions put away");
            // What waits is told with the next press.
            self.queue().busy = false;
        }
    }

    /// The oldest telling left; none, and the thread is done, when all are told.
    fn next(&self) -> Option<Telling> {
        let mut q = self.queue();
        let next = q.waiting.pop_front();
        q.busy = next.is_some();
        next
    }

    fn queue(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// No thread is at the tellings once the one that was panics; one that
/// ends well has said so itself ([`Teller::next`]), and a newer may be at them.
struct Idle(Teller);

impl Drop for Idle {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.queue().busy = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    /// Hands that write down what they were told, slowly when archiving.
    #[derive(Default)]
    struct Slow(Mutex<Vec<bool>>);

    impl Hands for Slow {
        fn archive(&self, _: Provider, _: &str, archived: bool) -> Result<(), String> {
            if archived {
                std::thread::sleep(std::time::Duration::from_millis(50)); // not a wait: a slow archive ends last when out of order
            }
            self.0.lock().unwrap().push(archived);
            Ok(())
        }
    }

    #[test]
    fn tellings_are_done_in_order_and_the_thread_ends() {
        let (teller, hands, (tx, rx)) = (Teller::default(), Arc::new(Slow::default()), channel());
        let (woke, woken) = channel();
        let wake: nova_agent::Waker = Arc::new(move || {
            let _ = woke.send(());
        });
        for archived in [true, false, true, false] {
            teller.tell((vec![(Provider::CLAUDE, "a".into())], archived), hands.clone(), tx.clone(), wake.clone());
        }
        nova_jobs::rest(&wake);
        assert_eq!(*hands.0.lock().unwrap(), [true, false, true, false], "as pressed");
        assert_eq!(rx.try_iter().count(), 4, "each telling answers");
        assert!(woken.try_iter().count() >= 4, "and wakes the window");
        assert!(!teller.queue().busy && teller.queue().waiting.is_empty(), "no thread is left at it");
    }
}
