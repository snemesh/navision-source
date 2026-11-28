// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Stopping a formatter on the caller's word: the user pressed Esc, closed
//! the document, or asked again. A formatter that runs as a process waits
//! for its own end or for this, whichever comes first — no clock decides
//! for the user how long formatting a file may take.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// What a waiting formatter hears.
pub(crate) enum Heard {
    /// The process ended.
    Ended,
    /// The caller stopped it.
    Stopped,
}

/// A handle the caller keeps and the formatter listens to. Clones are the
/// same handle.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    stopped: bool,
    /// The formatter waiting now, if one is.
    waiting: Option<Sender<Heard>>,
}

impl Stop {
    /// Stop the formatting: a process running is ended, one about to run
    /// does not start.
    pub fn stop(&self) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        s.stopped = true;
        if let Some(tx) = s.waiting.take() {
            let _ = tx.send(Heard::Stopped);
        }
    }

    pub fn stopped(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).stopped
    }

    /// Tell `tx` when stopped; false when it is stopped already.
    pub(crate) fn listen(&self, tx: Sender<Heard>) -> bool {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.stopped {
            return false;
        }
        s.waiting = Some(tx);
        true
    }
}

impl std::fmt::Debug for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Stop").field(&self.stopped()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_reaches_the_waiting_formatter_and_one_that_comes_later() {
        let stop = Stop::default();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(stop.listen(tx));
        stop.clone().stop();
        assert!(matches!(rx.recv(), Ok(Heard::Stopped)));
        let (tx, _rx) = std::sync::mpsc::channel();
        assert!(!stop.listen(tx), "stopped before it began");
    }
}
