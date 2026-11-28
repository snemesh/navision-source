// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Допуск на мой стол» on the Dispatcher's page ([`nova_agent::user_desk`]):
//! the user's consent for a Dispatcher on autopilot to lend their own
//! desktop to its tasks, read from and written to `nova-agentd` by the
//! user's own door (the service refuses it to anything under an agent),
//! with what is lent now and the latest lends and their ends.

use super::{worker, Answer, Kind, Page, Work};
use nova_agent::{
    user_desk::{Act, State},
    wire::{Message, Request},
};
use nova_settings::dispatcher::DeskView;

/// Lines of the record the page shows: the latest, the rest stays in the service.
const SHOWN: usize = 8;

impl Page {
    /// Ask the service for the consent and the record.
    pub(super) fn desk_load(&mut self) {
        self.job(Kind::UserDesk, Work::Agent(Request::UserDesk { act: Act::List }));
    }

    /// The switch: the user turns the consent on or off.
    pub(super) fn desk_consent(&mut self, on: bool) {
        self.job(Kind::UserDesk, Work::Agent(Request::UserDesk { act: Act::Consent { on } }));
    }

    /// The service answered: its state, or nothing to show (an older one, or down).
    pub(super) fn desk_received(&mut self, result: Result<Answer, String>) {
        self.desk = match result {
            Ok(Answer::Agent(message, _)) => match *message {
                Message::UserDesk { state } => Some(*state),
                _ => None,
            },
            Ok(_) => self.desk.take(),
            Err(error) => {
                // Turning the switch failed: the page says why; an older service simply has no row.
                if !error.contains("unknown variant") {
                    self.draft_mut().error = error;
                }
                self.desk.take()
            }
        };
    }

    pub(super) fn desk_view(&self) -> DeskView {
        let Some(state) = &self.desk else { return DeskView::default() };
        view(state, &|ms| clock(ms))
    }
}

/// What the page shows of `state`, times said by `at`.
fn view(state: &State, at: &dyn Fn(i64) -> String) -> DeskView {
    let leases = state.leases.iter().map(|l| format!("Задача {} — до {}: {}", l.task, at(l.until), l.why)).collect();
    let log = state.log.iter().rev().take(SHOWN).map(|e| {
        let title = if e.title.is_empty() { format!("задача {}", e.task) } else { format!("«{}»", e.title) };
        format!("{} · {title} · {} · {}", at(e.at), e.event.words(), e.why)
    }).collect();
    DeskView { shown: true, on: state.consent.on, since: state.consent.since.map(at).unwrap_or_default(), leases, log }
}

/// Unix ms on the wall clock: «25.11 21:40».
fn clock(ms: i64) -> String {
    nova_time::local_ms(ms).map(|t| t.strftime("%d.%m %H:%M").to_string()).unwrap_or_default()
}

/// A reply about the consent is the page's, whichever scope asked.
pub(super) fn is_desk(reply: &worker::Reply) -> bool {
    matches!(reply.kind, Kind::UserDesk)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::user_desk::{Consent, Event, Lease, LogEntry};

    #[test]
    fn the_page_says_the_consent_what_is_lent_and_the_latest_first() {
        let entry = |at, event| LogEntry { at, event, task: 5, title: "Плавность".into(), by: 1, why: "закрыть окно".into(), until: 9 };
        let state = State {
            consent: Consent { on: true, since: Some(1) },
            leases: vec![Lease { task: 5, by: 1, why: "закрыть окно".into(), until: 9, since: 1 }],
            log: vec![entry(1, Event::Granted), entry(2, Event::RevokedByUser)],
        };
        let v = view(&state, &|ms| format!("t{ms}"));
        assert!(v.shown && v.on && v.since == "t1");
        assert_eq!(v.leases, ["Задача 5 — до t9: закрыть окно"]);
        assert_eq!(v.log[0], "t2 · «Плавность» · забран вами · закрыть окно", "newest first");
        assert_eq!(v.log.len(), 2);
        let off = view(&State::default(), &|_| String::new());
        assert!(off.shown && !off.on && off.since.is_empty());
    }

    #[test]
    fn the_switch_asks_the_service_and_its_answer_is_shown() {
        let mut page = Page::default();
        page.take_jobs();
        page.desk_consent(true);
        let jobs = page.take_jobs();
        assert!(matches!(&jobs[0].work, Work::Agent(Request::UserDesk { act: Act::Consent { on: true } })));
        let state = State { consent: Consent { on: true, since: Some(0) }, ..Default::default() };
        page.desk_received(Ok(Answer::Agent(Box::new(Message::UserDesk { state: Box::new(state) }), vec![])));
        assert!(page.desk_view().on);
        page.desk_received(Err("only the user may change the consent".into()));
        assert!(page.desk_view().on, "a refusal keeps what was shown");
        assert!(page.draft().error.contains("only the user"));
        let mut old = Page::default();
        old.desk_received(Err("bad request: unknown variant `user_desk`".into()));
        assert!(!old.desk_view().shown, "an older service: no row");
    }
}
