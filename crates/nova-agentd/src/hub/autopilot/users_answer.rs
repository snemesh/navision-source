// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Off autopilot, what a session asks the user — its card (a permission,
//! a question with options), or its question in words
//! (`SessionInfo::asks`) — is the user's alone to answer: the
//! dispatcher's door refuses to answer it, to refuse it, or to tell such a
//! session anything, whatever the user said to the dispatcher.
//!
//! A word of the user's to the dispatcher is no answer to a card: the
//! service cannot tell which question it answers, or whether it answers
//! one at all, and taking any word for consent would let the dispatcher's
//! model decide what the user meant (#1782: dispatcher 195, its autopilot
//! just turned off, answered task 529's question «Да, как в макете» on its
//! own, its conversation still reading «Автопилот включён»). The user
//! answers on the card itself, bound to it by its id: a click in the task's
//! chat, or the card shown and read aloud in the dispatcher's. Whether the
//! autopilot is on is read when the request comes, not when the
//! dispatcher's turn began.
//!
//! On autopilot the user handed these decisions to it ([`super`]).

use super::Hub;
use crate::words::autopilot as say;
use nova_agent::wire::{Request, SessionInfo};

impl Hub {
    /// Why dispatcher `me` may not ask `req`: its autopilot is off and the
    /// request answers what a session asked the user. `None`: it may.
    pub(in crate::hub) fn users_answer_refusal(&self, me: &SessionInfo, req: &Request) -> Option<String> {
        use Request as R;
        if me.autopilot {
            return None;
        }
        let answers = match req {
            // Its own cards stay its door's to judge (its ask to archive is the user's there too).
            R::Answer { id, .. } | R::Reply { id, .. } => *id != me.id,
            // Any word to a session that waits for the user's answer takes it as answered (`Slot::answered`).
            R::Say { id, .. } => *id != me.id && self.sessions.get(id).is_some_and(|s| s.info.asks.is_some()),
            _ => false,
        };
        answers.then(|| say::users_answer().into())
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        doors::Door,
        hub::{door::REFUSED, world::{approval, World}},
        journal::tests::scratch,
    };
    use nova_agent::{
        wire::{Message, Request, Role},
        Autonomy, Decision, Event, Provider,
    };
    use std::sync::mpsc::Sender;

    fn refused(reply: &Message) -> bool {
        matches!(reply, Message::Error { message } if message.starts_with(REFUSED) && message.contains(crate::words::autopilot::users_answer()))
    }

    /// A dispatcher, and its task in a turn with that task's agent.
    fn world() -> (World, u64, u64, Sender<Event>) {
        let mut w = World::new(scratch());
        let dispatcher = Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None };
        let Message::Created { id: d } = w.ask(dispatcher) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::say(t, "собери и проверь")), Message::Ok);
        w.agent(Event::TurnStarted);
        let voice = w.fakes.lock().unwrap().voices.last().unwrap().clone();
        (w, d, t, voice)
    }

    fn says(w: &mut World, voice: &Sender<Event>, event: Event) {
        voice.send(event).unwrap();
        w.next();
    }

    fn answer(t: u64, card: &str, decision: Decision) -> Request {
        Request::Answer { id: t, approval: card.into(), decision }
    }

    /// Every way the dispatcher could answer card `card` of task `t`.
    fn every_answer(t: u64, card: &str) -> [Request; 4] {
        [
            answer(t, card, Decision::Allow),
            answer(t, card, Decision::AllowSession),
            answer(t, card, Decision::Deny),
            Request::Reply { id: t, approval: card.into(), answers: vec!["Да, как в макете".into()] },
        ]
    }

    #[test]
    fn off_no_word_of_the_users_to_the_dispatcher_answers_a_tasks_card() {
        let (mut w, d, t, voice) = world();
        let tools = w.client.clone().behind(Door::Dispatcher);
        says(&mut w, &voice, approval("a1"));
        // Something else, and then even a yes: neither is bound to the card.
        for said in ["проверь, правильно ли выбираются модели у подзадач", "да, разреши"] {
            assert_eq!(w.ask(Request::say(d, said)), Message::Ok);
            for req in every_answer(t, "a1") {
                assert!(refused(&w.ask_as(&tools, req.clone())), "after «{said}»: {req:?}");
            }
        }
        assert!(w.hub.sessions[&t].pending.contains(&"a1".to_string()), "the card still waits for the user");
        // The user's own answer, on the card, goes.
        assert_eq!(w.ask(answer(t, "a1", Decision::Allow)), Message::Ok);
    }

    #[test]
    fn turned_off_mid_turn_the_autopilots_old_word_decides_nothing() {
        let (mut w, d, t, voice) = world();
        let tools = w.client.clone().behind(Door::Dispatcher);
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        says(&mut w, &voice, approval("a1"));
        // On, it decides: the user handed it their decisions.
        assert_eq!(w.ask_as(&tools, answer(t, "a1", Decision::Allow)), Message::Ok);
        // Its turn began over «Автопилот включён» with the next card; the user turns it off, then says something else.
        says(&mut w, &voice, approval("a2"));
        assert_eq!(w.ask(Request::Autopilot { id: d, on: false }), Message::Ok);
        assert_eq!(w.ask(Request::say(d, "и ещё глянь CI")), Message::Ok);
        for req in every_answer(t, "a2") {
            assert!(refused(&w.ask_as(&tools, req.clone())), "the switch as it is now, not as its turn was told: {req:?}");
        }
        // Over a restart of the service too.
        let mut w = w.restart();
        for req in every_answer(t, "a2") {
            assert!(refused(&w.ask_as(&tools, req)));
        }
    }

    #[test]
    fn off_its_updates_say_who_answers_what_waits() {
        let (mut w, d, t, voice) = world();
        w.ask(Request::Attach { id: d, after: 0 });
        let told = |w: &World| w.fakes.lock().unwrap().said.iter().rfind(|s| s.contains(nova_agent::words::updates())).cloned().unwrap_or_default();
        says(&mut w, &voice, approval("a1"));
        w.later(crate::hub::updates::GAP);
        let said = told(&w);
        assert!(said.contains(&crate::words::tasks::task(t)), "told of the card: {said}");
        assert_eq!(said.lines().nth(1), Some(crate::words::autopilot::off_reminder()), "only the user answers it, ahead of the lines: {said}");
        assert!(!said.contains(crate::words::autopilot::reminder()));
    }

    #[test]
    fn off_a_tasks_question_in_words_is_the_users_to_answer_in_its_chat() {
        let (mut w, d, t, voice) = world();
        let tools = w.client.clone().behind(Door::Dispatcher);
        says(&mut w, &voice, Event::Text { id: "q".into(), delta: "Макет готов.\n\nВливать?".into() });
        says(&mut w, &voice, Event::TurnFinished { ok: true, error: None });
        assert!(w.hub.sessions[&t].info.asks.is_some(), "it waits for the user");
        assert_eq!(w.ask(Request::say(d, "что там с макетом?")), Message::Ok);
        assert!(refused(&w.ask_as(&tools, Request::say(t, "вливай"))), "an unrelated word passes nothing on");
        assert_eq!(w.ask(Request::say(d, "скажи ей вливать")), Message::Ok);
        assert!(refused(&w.ask_as(&tools, Request::say(t, "вливай"))), "nor a word the model reads as a yes");
        assert!(w.hub.sessions[&t].info.asks.is_some(), "still the user's");
        // The user answers in its chat; then the task asks nothing and hears the dispatcher as ever.
        assert_eq!(w.ask(Request::say(t, "вливай")), Message::Ok);
        assert!(w.hub.sessions[&t].info.asks.is_none());
        assert_eq!(w.ask_as(&tools, Request::say(t, "после вливания проверь CI")), Message::Ok);
    }
}
