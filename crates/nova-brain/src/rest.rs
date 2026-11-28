// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! For tests of the window and its model: wait until the window's threads
//! have answered every job they were given ([`nova_jobs`]), taking the
//! answers in as they come — an answer may give a thread another job.
//! Instead of looping until a deadline, which a loaded machine outlasts.

use crate::BrainApp;

impl BrainApp {
    /// Every job of the window's threads answered and taken in
    /// ([`BrainApp::pump`]); a job still at it after [`nova_jobs::PATIENCE`]
    /// fails the test. Not for the window's own loop: that is woken.
    pub fn rest(&mut self) {
        loop {
            nova_jobs::rest(&self.wake);
            // A job given while the answers are taken may answer before the
            // count is read: at rest only when nothing more came in.
            if !self.pump() && nova_jobs::in_flight(&self.wake) == 0 {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Autonomy, BrainApp, NewChat, Provider};

    #[test]
    fn a_window_at_rest_has_every_answer_it_asked_for() {
        let chat = NewChat { provider: Provider::CODEX, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        let mut a = BrainApp::new("/nonexistent/nova-brain-rest.sock".into(), chat, std::sync::Arc::new(|| {}));
        a.menu.set_loader(std::sync::Arc::new(|_| vec![crate::models::Model { id: "m".into(), ..Default::default() }]));
        let wake = a.wake.clone();
        a.menu.load(Provider::CODEX, &wake);
        a.rest();
        assert!(a.menu.models(Provider::CODEX).is_some(), "the models asked for are in");
        assert!(a.status.is_some(), "and the service's absence is told");
    }
}
