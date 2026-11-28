// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's «Автопилот» in the Помощник, as a model
//! ([`nova_agent::autopilot`]): the header's button turns it off at once,
//! and on only through a card that tells what is handed over ([`Asking`],
//! [`delegated`]); and how a line of its record reads in a transcript
//! ([`line()`]). The service keeps the switch and refuses it to agents; the
//! window only asks.

use crate::io::Req;
use crate::words::autopilot as w;
use crate::BrainApp;
use nova_agent::{
    autopilot::{Act, Did, Note},
    wire::{Request, Role},
    Autonomy, Decision,
};

/// The most characters of what a decision was about in a transcript's line.
const ABOUT: usize = 90;

/// The card that asks before the autopilot turns on.
#[derive(Debug, Clone, PartialEq)]
pub struct Asking {
    /// The dispatcher.
    pub id: u64,
    /// Where the card stands (under the button pressed).
    pub at: (f32, f32),
}

/// What is handed over, one line each, as the card lists it.
pub fn delegated() -> Vec<String> {
    [w::answers(), w::decides(), w::manages(), w::chats(), w::recorded()].map(String::from).to_vec()
}

/// A mode by the name the record gives it.
fn mode(mode: Autonomy) -> &'static str {
    match mode {
        Autonomy::Plan => w::mode_plan(),
        Autonomy::Ask => w::mode_ask(),
        Autonomy::AcceptEdits => w::mode_edits(),
        Autonomy::Reviewed => w::mode_reviewed(),
        Autonomy::Auto => w::mode_auto(),
    }
}

/// What `did` did, in a few words.
fn done(did: &Did) -> String {
    match &did.act {
        Act::Permission { decision: Decision::Deny, host: true } => w::denied_out().into(),
        Act::Permission { host: true, .. } => w::allowed_out().into(),
        Act::Permission { decision: Decision::Allow, .. } => w::allowed().into(),
        Act::Permission { decision: Decision::AllowSession, .. } => w::allowed_session().into(),
        Act::Permission { decision: Decision::Deny, .. } => w::denied().into(),
        Act::Answered { answers } => w::answered(&nova_agent::cut(&answers.join(" / "), ABOUT)),
        Act::Told { text } => w::answered(&nova_agent::cut(text.lines().next().unwrap_or_default(), ABOUT)),
        Act::Mode { mode: m } => w::mode(mode(*m)),
        Act::Stopped => w::stopped().into(),
        Act::Scheduled => w::scheduled().into(),
        Act::Archive { decision: Decision::Deny } => w::not_archived().into(),
        Act::Archive { .. } => w::archived().into(),
    }
}

/// A line of the record as a transcript shows it: the dispatcher's, or
/// that of the session it decided for.
pub fn line(note: &Note) -> String {
    let did = match note {
        Note::Turned { on: true } => return w::turned_on().into(),
        Note::Turned { on: false } => return w::turned_off().into(),
        Note::Did(did) => did,
    };
    let about = nova_agent::cut(did.about.lines().next().unwrap_or_default().trim(), ABOUT);
    let said = if about.is_empty() { done(did) } else { w::about(&done(did), &about) };
    // Its own ask to archive names the tasks in what it was about.
    if did.session == did.dispatcher {
        return format!("{} · {said}", w::name());
    }
    let who = match crate::title::shown(&did.title) {
        title if title.is_empty() => w::task(did.session),
        title => format!("«{}»", nova_agent::cut(&title, 40)),
    };
    w::line(&who, &said)
}

impl BrainApp {
    /// The card that asks before the autopilot turns on, if it is open.
    pub fn autopilot_asking(&self) -> Option<&Asking> {
        self.autopilot.as_ref()
    }

    /// The header's button of dispatcher `id`, pressed at `at`: on, it
    /// turns off at once; off, the card asks first.
    pub fn autopilot_press(&mut self, id: u64, at: (f32, f32)) {
        // Only a dispatcher has one, whichever it is: the system's or a project's.
        let dispatcher = |s: &&crate::SessionInfo| s.role == Role::Dispatcher;
        let Some(on) = self.sessions.iter().find(|s| s.id == id).filter(dispatcher).map(|s| s.autopilot) else { return };
        match on {
            true => self.set_autopilot(id, false),
            false => {
                self.projects.popup = None;
                self.autopilot = Some(Asking { id, at });
            }
        }
    }

    /// The card's «Включить».
    pub fn autopilot_confirm(&mut self) {
        if let Some(asking) = self.autopilot.take() {
            self.set_autopilot(asking.id, true);
        }
    }

    /// Esc, «Отмена», a press beside the card.
    pub fn autopilot_cancel(&mut self) {
        self.autopilot = None;
    }

    /// Ask the service. The button shows what the service's list says,
    /// never what was asked: a service that refuses (an agent's press, an
    /// older build) must not leave it lit while nothing decides — nor dark
    /// while the dispatcher still does.
    fn set_autopilot(&mut self, id: u64, on: bool) {
        self.ask(Req::Plain(Request::Autopilot { id, on }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_words::lang::{with, Lang};

    #[test]
    fn a_line_says_who_decided_what_and_about_what() {
        with(Lang::Ru, || {
            let did = |session, act, about: &str| Note::Did(Did::new(1, session, "тесты NovaOS", act, about));
            let allowed = did(5, Act::Permission { decision: Decision::Allow, host: false }, "$ cargo test\nвторая строка");
            assert_eq!(line(&allowed), "Автопилот · «Тесты NovaOS»: разрешил — $ cargo test");
            let out = did(5, Act::Permission { decision: Decision::AllowSession, host: true }, "systemctl restart x");
            assert_eq!(line(&out), "Автопилот · «Тесты NovaOS»: разрешил команду вне песочницы — systemctl restart x");
            assert_eq!(line(&did(5, Act::Answered { answers: vec!["PNG".into()] }, "Какой формат?")), "Автопилот · «Тесты NovaOS»: ответил «PNG» — Какой формат?");
            assert_eq!(line(&did(5, Act::Mode { mode: Autonomy::Auto }, "")), "Автопилот · «Тесты NovaOS»: режим — без вопросов");
            assert_eq!(line(&did(1, Act::Archive { decision: Decision::Allow }, "5 «тесты»")), "Автопилот · убрал в архив — 5 «тесты»");
            assert_eq!(line(&Note::Turned { on: true }), "Автопилот включён вами");
            assert_eq!(line(&Note::Turned { on: false }), "Автопилот выключен вами");
            let untitled = Note::Did(Did::new(1, 7, "", Act::Stopped, ""));
            assert_eq!(line(&untitled), "Автопилот · чат 7: остановил");
        });
        assert_eq!(delegated().len(), 5);
    }

    #[test]
    fn the_button_asks_the_service_and_shows_only_what_the_service_says() {
        let chat = crate::NewChat { provider: nova_agent::Provider::CLAUDE, model: None, autonomy: Autonomy::Ask, cwd: "/".into(), profile: None };
        // Nothing here waits for the window's threads: the requests are tapped, never sent.
        let woke = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wake: crate::Waker = std::sync::Arc::new(move || {
            woke.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
        let mut a = BrainApp::new("/nonexistent/nova-brain-autopilot.sock".into(), chat, wake);
        let asked = a.tap_requests();
        let mut d: crate::SessionInfo = serde_json::from_str(r#"{"id":12,"provider":"claude","cwd":"/","state":"idle","role":"dispatcher"}"#).unwrap();
        let mut c = d.clone();
        (c.id, c.role) = (13, Role::Chat);
        a.sessions = vec![d.clone(), c];
        let sent = |asked: &std::sync::mpsc::Receiver<crate::io::Asked>| -> Vec<Request> {
            asked.try_iter().filter_map(|(r, _)| match r {
                Req::Plain(r @ Request::Autopilot { .. }) => Some(r),
                _ => None,
            }).collect()
        };
        a.autopilot_press(13, (0.0, 0.0));
        assert!(a.autopilot_asking().is_none(), "a chat has none");
        a.autopilot_press(12, (5.0, 6.0));
        assert_eq!(a.autopilot_asking(), Some(&Asking { id: 12, at: (5.0, 6.0) }));
        assert!(sent(&asked).is_empty(), "the first press only asks the user");
        a.autopilot_cancel();
        a.autopilot_press(12, (5.0, 6.0));
        a.autopilot_confirm();
        assert_eq!(sent(&asked), [Request::Autopilot { id: 12, on: true }]);
        assert!(!a.sessions[0].autopilot && a.autopilot_asking().is_none(), "lit only when the service's list says so");
        d.autopilot = true;
        a.sessions[0] = d;
        a.autopilot_press(12, (0.0, 0.0));
        assert_eq!(sent(&asked), [Request::Autopilot { id: 12, on: false }], "on: one press turns it off");
        assert!(a.autopilot_asking().is_none());
    }
}
