// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Sudo без пароля» on the «Агенты» page: the same switch as
//! Settings → Помощник's «Полный доступ к системе» ([`nova_root::full`]),
//! so tasks that repeat with nobody there run with no password asked. Looked at when the page opens;
//! a change goes through `nova-sudo` on a thread of its own (the dialog
//! asks for the password once) and comes back through the window's wake.

use crate::words::chat as w;
use crate::BrainApp;
use nova_agent::Waker;
use std::sync::mpsc::{channel, Receiver, Sender};

/// Full access as the page knows it.
pub struct FullAccess {
    pub on: bool,
    /// A change waits for the password.
    pub pending: bool,
    /// Why the last change did not happen, for the user.
    pub why: Option<String>,
    done: (Sender<Turned>, Receiver<Turned>),
}

/// What a change came to: full access as it is now, and the error, if any.
struct Turned {
    on: bool,
    why: Option<String>,
}

impl Default for FullAccess {
    fn default() -> Self {
        FullAccess { on: false, pending: false, why: None, done: channel() }
    }
}

impl FullAccess {
    /// One look at the flag (a stat of a file in `/etc`).
    pub fn look(&mut self) {
        if !self.pending {
            self.on = nova_root::full::on();
        }
    }

    /// Turn it `on` or off; nothing while a change waits or when it is so.
    pub fn turn(&mut self, on: bool, wake: &Waker) {
        if self.pending || self.on == on {
            return;
        }
        let user = std::env::var("USER").unwrap_or_default();
        let (tx, wake) = (self.done.0.clone(), wake.clone());
        let spawned = nova_jobs::spawn("nova-brain-sudo", wake, move || {
            let why = nova_root::full::switch(on, &user, &nova_launch::sibling(nova_root::SUDO)).err();
            let _ = tx.send(Turned { on: nova_root::full::on(), why });
        });
        match spawned {
            Ok(_) => (self.pending, self.why) = (true, None),
            Err(err) => tracing::error!(%err, "cannot turn full access"),
        }
    }

    /// Take a change that ended; true when there was one.
    fn take(&mut self) -> bool {
        let Ok(turned) = self.done.1.try_recv() else { return false };
        self.apply(turned);
        true
    }

    fn apply(&mut self, turned: Turned) {
        let was = self.on;
        (self.on, self.pending) = (turned.on, false);
        // What the flag says wins: an error after the flag changed is not news.
        self.why = turned.why.filter(|_| was == turned.on);
    }

    /// The line under the switch.
    pub fn said(&self) -> String {
        match (&self.why, self.pending, self.on) {
            (_, true, _) => w::full_access_waits().into(),
            (Some(why), _, _) => w::not_changed(why),
            (None, _, true) => w::full_access_on().into(),
            (None, _, false) => w::full_access_off().into(),
        }
    }
}

impl BrainApp {
    pub fn turn_full_access(&mut self, on: bool) {
        let wake = self.wake.clone();
        self.full_access.turn(on, &wake);
    }

    pub(crate) fn take_full_access(&mut self) -> bool {
        self.full_access.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_wins_over_the_error_and_a_refusal_is_said() {
        let mut access = FullAccess { pending: true, ..Default::default() };
        assert!(access.said().contains("Ждёт пароль"));
        access.apply(Turned { on: false, why: Some("отказано".into()) });
        assert!(!access.pending);
        assert_eq!(access.said(), "Не изменено: отказано");
        access.apply(Turned { on: true, why: Some("odd".into()) });
        assert!(access.on && access.why.is_none(), "it changed: the error is not news");
        assert!(access.said().contains("без пароля"));
    }

    #[test]
    fn nothing_starts_while_a_change_waits_or_when_it_is_so() {
        let wake: Waker = std::sync::Arc::new(|| {});
        let mut access = FullAccess { pending: true, ..Default::default() };
        access.turn(true, &wake);
        assert!(access.done.1.try_recv().is_err());
        let mut access = FullAccess::default();
        access.turn(false, &wake);
        assert!(!access.pending, "already off");
    }
}
