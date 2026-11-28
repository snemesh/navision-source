// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The message at the bottom of the window: what an operation did, why it
//! failed, or why a dead control does not work. One at a time; it goes
//! away by itself, and only then does the window draw again for it.

use std::time::{Duration, Instant};

/// How long a message stays: good news briefly, a failure long enough to read.
const OK: Duration = Duration::from_millis(2600);
const FAILED: Duration = Duration::from_millis(5000);

/// A message.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub text: String,
    /// A failure: drawn with a warning sign in red.
    pub failed: bool,
    /// Why a dead control does not work: drawn with a neutral sign.
    pub why: bool,
    pub until: Instant,
}

/// The message shown, if any.
#[derive(Debug, Default)]
pub struct Toasts {
    current: Option<Toast>,
}

impl Toasts {
    pub fn say(&mut self, text: impl Into<String>, now: Instant) {
        self.current = Some(Toast { text: text.into(), failed: false, why: false, until: now + OK });
    }

    /// Why a dead control does not work, long enough to read.
    pub fn why(&mut self, text: impl Into<String>, now: Instant) {
        self.current = Some(Toast { text: text.into(), failed: false, why: true, until: now + FAILED });
    }

    pub fn fail(&mut self, text: impl Into<String>, now: Instant) {
        self.current = Some(Toast { text: text.into(), failed: true, why: false, until: now + FAILED });
    }

    /// The message at `now`, if it has not gone yet.
    pub fn at(&self, now: Instant) -> Option<&Toast> {
        self.current.as_ref().filter(|t| t.until > now)
    }

    /// The last message, gone or not (it fades out after its time).
    pub fn last(&self) -> Option<&Toast> {
        self.current.as_ref()
    }

    /// When the window must draw again to take it away.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        self.at(now).map(|t| t.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_goes_by_itself_and_a_new_one_replaces_it() {
        let t0 = Instant::now();
        let mut t = Toasts::default();
        assert!(t.at(t0).is_none() && t.due(t0).is_none());
        t.say("Готово", t0);
        assert_eq!(t.due(t0), Some(t0 + OK));
        t.fail("Не удалось", t0);
        assert!(t.at(t0).unwrap().failed);
        assert!(t.at(t0 + FAILED).is_none(), "gone");
        assert!(t.last().is_some() && t.due(t0 + FAILED).is_none(), "nothing more to wake for");
        t.why("Системный", t0);
        assert!(t.at(t0).is_some_and(|t| t.why && !t.failed));
    }
}
