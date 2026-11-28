// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! When a card's «Разрешить» takes a press: a program's own question to
//! the person (an MCP server's yes or no, `tg` before it sends from their
//! account, [`crate::elicit`]) only once it has stood in the window for
//! [`READ_FIRST`].
//!
//! 2026-11-14 a press meant for something else landed on such a card 1.5 s
//! after the window opened on its chat (an agent's hands pressing a frame's
//! centre, #1506): a message went out nobody read. A person reads the
//! question — the chat and the exact text — before agreeing; a press that
//! comes sooner was aimed at what was there before. It does nothing, and the
//! card waits for the next press. Refusing is never held back.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// How long a program's question stands in the window before «Разрешить»
/// takes a press: the time to read a short message and its recipient. A
/// press sooner is dropped, not delayed: nothing waits on this, no timer
/// runs, and the person presses again once they have read it.
pub const READ_FIRST: Duration = Duration::from_secs(2);

/// Since when each waiting card has been shown in the window.
#[derive(Debug, Default)]
pub struct Armed {
    shown: HashMap<String, Instant>,
}

impl Armed {
    /// The cards that wait now (`pending`), as the window shows them at
    /// `now`: a new one is shown from now, one gone is forgotten.
    pub fn track<'a>(&mut self, pending: impl IntoIterator<Item = &'a String>, now: Instant) {
        let pending: Vec<&String> = pending.into_iter().collect();
        self.shown.retain(|a, _| pending.contains(&a));
        for a in pending {
            self.shown.entry(a.clone()).or_insert(now);
        }
    }

    /// Another session is shown: its cards are shown from now.
    pub fn clear(&mut self) {
        self.shown.clear();
    }

    /// Whether a press at `now` may allow card `approval`.
    pub fn ready(&self, approval: &str, now: Instant) -> bool {
        self.shown.get(approval).is_some_and(|at| now.saturating_duration_since(*at) >= READ_FIRST)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_press_before_the_question_could_be_read_does_nothing() {
        let t = Instant::now();
        let mut a = Armed::default();
        a.track([&"e1".to_string()], t);
        assert!(!a.ready("e1", t + Duration::from_millis(1500)), "#1506: 1.5 s after it came");
        assert!(a.ready("e1", t + READ_FIRST));
        // Shown anew when the window shows the chat again: read again.
        a.clear();
        a.track([&"e1".to_string()], t + Duration::from_secs(10));
        assert!(!a.ready("e1", t + Duration::from_secs(11)));
        // Still waiting, it keeps the moment it came.
        a.track([&"e1".to_string(), &"e2".to_string()], t + Duration::from_secs(20));
        assert!(a.ready("e1", t + Duration::from_secs(20)) && !a.ready("e2", t + Duration::from_secs(21)));
        a.track([&"e2".to_string()], t + Duration::from_secs(30));
        assert!(!a.ready("e1", t + Duration::from_secs(40)), "answered and gone: nothing to allow");
    }
}
