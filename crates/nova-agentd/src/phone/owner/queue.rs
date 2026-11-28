// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The bounded hand-off of an admitted intent to the Hub's actor (P5, review 582 gate contract): `try_send` is the
//! effect under the gate, so it never blocks and never re-enters the gate. A full queue is an answer (`Full`, the
//! item back), not a wait under the lock; the caller refuses the request as busy or retries later with the same
//! token, which the gate checks again. The gate orders only the ENQUEUE: the actor's turn still runs
//! `guard::release` (session and project incarnation) before it applies the intent.
use super::gate::{Gate, Release};
use std::sync::mpsc::{SyncSender, TrySendError};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Offer<T> {
    /// The binding was cut since the release: nothing was queued.
    Refused,
    /// No room now: nothing was queued, here is the item back.
    Full(T),
    /// The actor is gone.
    Closed,
}

pub(crate) fn offer<T>(gate: &Gate, release: &Release, queue: &SyncSender<T>, item: T) -> Result<(), Offer<T>> {
    let mut item = Some(item);
    match gate.send(release, || queue.try_send(item.take().expect("one offer"))) {
        Err(_) => Err(Offer::Refused),
        Ok(Ok(())) => Ok(()),
        Ok(Err(TrySendError::Full(back))) => Err(Offer::Full(back)),
        Ok(Err(TrySendError::Disconnected(_))) => Err(Offer::Closed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phone::owner::{feed::{tests::{binding, snapshot}, Change, Event, View}, ports::Registry};
    use std::sync::{mpsc::sync_channel, Arc, Mutex};

    #[test]
    fn a_full_queue_is_an_answer_and_a_revoke_before_the_retry_queues_nothing() {
        let view = Arc::new(Mutex::new(View::default()));
        view.lock().unwrap().apply(snapshot(1, &[1, 2], &[]));
        let gate = Gate::new(view.clone());
        let release = Release::new(binding(1), view.entry(&binding(1)).unwrap().revision);
        let (queue, actor) = sync_channel(2);
        assert_eq!(offer(&gate, &release, &queue, 1), Ok(()));
        assert_eq!(offer(&gate, &release, &queue, 2), Ok(()));
        assert_eq!(offer(&gate, &release, &queue, 3), Err(Offer::Full(3)), "full: the item back, the gate not held");
        // The revoke lands between the overflow and the retry, while the queue has room again.
        view.lock().unwrap().apply(Event::Update { generation: 2, change: Change::Tombstone(binding(1)) });
        assert_eq!(actor.recv().unwrap(), 1);
        assert_eq!(offer(&gate, &release, &queue, 3), Err(Offer::Refused), "the same token is checked again");
        assert_eq!(actor.try_recv(), Ok(2));
        assert!(actor.try_recv().is_err(), "nothing of the revoked binding was queued after the revoke");
        drop(actor);
        let other = Release::new(binding(2), view.entry(&binding(2)).unwrap().revision);
        assert_eq!(offer(&gate, &other, &queue, 9), Err(Offer::Closed));
    }

    #[test]
    fn a_full_queue_does_not_hold_the_gate_against_a_revoke() {
        // The overflow returns at once; a revoke from another thread is never stuck behind a waiting producer.
        let view = Arc::new(Mutex::new(View::default()));
        view.lock().unwrap().apply(snapshot(1, &[1], &[]));
        let gate = Gate::new(view.clone());
        let release = Release::new(binding(1), view.entry(&binding(1)).unwrap().revision);
        let (queue, _actor) = sync_channel(0);
        let (met, full) = std::sync::mpsc::channel();
        let producer = { let gate = gate.clone(); std::thread::spawn(move || {
            let mut n = 0;
            while let Err(Offer::Full(_)) = offer(&gate, &release, &queue, ()) { n += 1; let _ = met.send(()); std::thread::yield_now(); }
            n
        }) };
        full.recv().unwrap();
        view.lock().unwrap().apply(Event::Update { generation: 2, change: Change::Tombstone(binding(1)) });
        assert!(producer.join().unwrap() > 0, "it met the full queue, then the revoke ended it");
    }
}
