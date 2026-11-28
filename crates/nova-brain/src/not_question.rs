// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Это не вопрос» (#1612): the shown chat waits for the user's answer to
//! a question the service read off its answer's words
//! ([`SessionInfo::asks`](nova_agent::wire::SessionInfo::asks)); the user
//! sees the question found and may say it is none. The service takes the
//! mark back ([`Request::NotAQuestion`]) and the agent hears nothing.

use crate::io::Req;
use crate::BrainApp;
use nova_agent::wire::Request;

impl BrainApp {
    /// The question in words the shown chat waits for its user's answer to, if any.
    pub fn shown_asks(&self) -> Option<&str> {
        self.current_info().filter(|s| s.waits_for_user()).and_then(|s| s.asks.as_deref())
    }

    /// «Это не вопрос» for chat `id`: the list shows it at once, before the service's next.
    pub fn not_a_question(&mut self, id: u64) {
        let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) else { return };
        if s.asks.take().is_some() {
            self.ask(Req::Plain(Request::NotAQuestion { id }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{wire::State, Autonomy};

    #[test]
    fn the_question_found_is_shown_and_taken_back_by_the_users_word() {
        let chat = crate::NewChat { provider: nova_agent::Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        // Nothing here waits for the window's threads: the requests are tapped, never sent.
        let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake: crate::Waker = std::sync::Arc::new(move || {
            woke.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let mut a = BrainApp::new("/nonexistent/nova-brain-not-question.sock".into(), chat, wake);
        let asked = a.tap_requests();
        let mut s: crate::SessionInfo = serde_json::from_str(r#"{"id":7,"provider":"claude","cwd":"/","state":"idle"}"#).unwrap();
        s.asks = Some("Скажите что-то новое.".into());
        a.sessions = vec![s];
        assert_eq!(a.shown_asks(), None, "not shown: nothing to show");
        a.current = Some(7);
        assert_eq!(a.shown_asks(), Some("Скажите что-то новое."));
        a.sessions[0].state = State::Working;
        assert_eq!(a.shown_asks(), None, "at work it waits for nobody");
        a.sessions[0].state = State::Idle;
        a.not_a_question(7);
        assert_eq!(a.shown_asks(), None, "gone at once");
        a.not_a_question(7);
        let sent: Vec<Request> = asked.try_iter().filter_map(|(r, _)| match r {
            Req::Plain(r @ Request::NotAQuestion { .. }) => Some(r),
            _ => None,
        }).collect();
        assert_eq!(sent, [Request::NotAQuestion { id: 7 }], "asked once");
    }
}
