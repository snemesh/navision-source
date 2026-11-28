// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Revoke and reduction cutoff (plan D-C, H3): an event of the registry feed is applied to the view, then the live
//! streams and unanswered challenges it touches end, and only then is its generation acknowledged to the authority.
//! A cut that failed stays owed: nothing later is acknowledged until it is done.
use super::feed::{Cut, Event, View};
use std::sync::{Arc, Mutex};

/// Ends the owner's live streams (Watch and any open exchange) of the registrations a cut names.
pub(crate) trait Streams {
    /// Returns after every stream the cut covers can release no further byte (the writer's gate, as
    /// `phone/authority.rs` does for the test door). An error leaves the cut owed.
    fn cut(&mut self, cut: &Cut) -> Result<(), CutFailed>;
}

/// Drops unanswered challenges the cut covers (implemented by `Admission`).
pub(crate) trait Forget {
    fn forget(&mut self, cut: &Cut);
}

/// Tells the root authority that every cutoff up to `generation` is done (the revoke's acknowledgement).
pub(crate) trait Acknowledge {
    fn done(&mut self, generation: u64);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CutFailed;

/// The feed's applier: the one writer of the view. What a cut owes lives in the view itself (`View::owed`), so
/// admission refuses the cut registrations until the `Streams` port confirms, even after a resync.
pub(crate) struct Cutoff {
    view: Arc<Mutex<View>>,
    /// Highest applied generation not acknowledged yet.
    unacknowledged: Option<u64>,
}

impl Cutoff {
    pub fn new(view: Arc<Mutex<View>>) -> Self { Self { view, unacknowledged: None } }

    /// Applies one event of the feed and settles what it owes. The view is updated first, so admission and the
    /// release guard refuse the cut registrations before any stream is touched.
    pub fn apply(&mut self, event: Event, challenges: &mut impl Forget, streams: &mut impl Streams, ack: &mut impl Acknowledge)
        -> Result<(), CutFailed> {
        let applied = {
            let Ok(mut view) = self.view.lock() else { return Err(CutFailed) };
            view.apply(event)
        };
        if let Some(generation) = applied.generation { self.unacknowledged = Some(generation); }
        self.settle(challenges, streams, ack)
    }

    /// Does what is owed (again, after a failure) and acknowledges once it is done.
    pub fn settle(&mut self, challenges: &mut impl Forget, streams: &mut impl Streams, ack: &mut impl Acknowledge) -> Result<(), CutFailed> {
        let owed = self.owed();
        if !owed.is_empty() {
            challenges.forget(&owed);
            // Outside the view's lock: the port waits for sends in progress, which hold that lock briefly.
            streams.cut(&owed)?;
            self.view.lock().map_err(|_| CutFailed)?.settled(&owed);
        }
        if let Some(generation) = self.unacknowledged.take() { ack.done(generation); }
        Ok(())
    }

    /// What is still owed (for the owner's log and the tests); a poisoned view owes everything.
    pub fn owed(&self) -> Cut { self.view.lock().map_or(Cut::All, |v| v.owed().clone()) }
}

#[cfg(test)]
#[path = "cutoff_tests.rs"]
mod tests;
