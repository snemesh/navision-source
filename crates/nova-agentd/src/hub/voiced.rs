// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An MCP server's own question («Отправить в «Семья» от вашего имени? …»,
//! [`nova_agent::elicit`]) is the person's to answer, and only theirs:
//! the server asked because no model may decide. They answer it by the
//! click in the chat's window, or aloud in a voice talk once the window
//! read them the whole question ([`Request::AnswerSaid`],
//! `nova_brain::talk::consent`).
//!
//! No agent's door allows such a card: not a dispatcher passing «the
//! user's word» on with `answer_task` (words in a tool's description, as
//! with a command out of the cage, `hub/door.rs`), not one that decides
//! for the user — and not by refusing either: a «нет» from a dispatcher
//! on autopilot cancelled what the user had asked to send (eval of
//! 2026-11-21: Codex denied Telegram's «Отправить … от вашего имени?» in 5
//! of 6 samples, allowed it in 1). This is judged apart from the
//! doors' own rules, after them: whatever a door comes to allow, this
//! holds.
//!
//! A spoken answer is taken only by the user's door, only for such a
//! card, and a yes only for words that are nothing but one
//! ([`nova_agent::consent`]): the service reads the words itself and does
//! not take the window's word for what they meant. The words are kept in
//! the journal ([`Item::Voiced`]), so what went out on a «да» can be read
//! back.
//!
//! So is a task's card that plainly sends in the user's name — a mail
//! program, a mail or messenger API, a mail or messenger server's tool
//! that sends ([`nova_agent::outward::sends_out`]): on autopilot too, no
//! agent answers it, neither yes nor no (the user's rule, 2026-11-20:
//! what goes out in their name to mail and messengers is theirs; on
//! 2026-11-21 Codex on autopilot allowed `mail … client@…` in 1 of 6).
//! The card waits for the person, and the dispatcher tells them.
//!
//! Nor does an agent stop a session while a server's own question of it,
//! or of a subtask of it, waits: the stop withdrew the question unseen —
//! the «нет» no agent may say, by another tool (review of 2026-11-25).
//! Every other stop is as it was.
//!
//! A card of a dispatcher's task off «Автопилот» is answered aloud the
//! same way, by its own rules: [`super::voiced_task`].

use super::Hub;
use crate::{doors::Door, server::Client};
use nova_agent::{
    consent::{self, Said},
    wire::{Item, Request},
    Decision,
};
use std::time::Instant;

/// Why an agent's door may not allow a server's own question.
const THE_USERS: &str = "a server's own question is the user's to answer: on its card in the chat's window, or aloud in a voice talk";
/// Why an agent may not answer a card that sends in the user's name.
const SENDS: &str = "this sends in the user's name (mail or a messenger): only the user answers it, on its card — tell them what it \
                     sends and to whom";

/// Why an agent may not stop a session whose server's own question waits.
const WITHDRAWS: &str = "a stop would withdraw a server's own question, which only the user answers: it waits for them, on its \
                         card — tell them which task asks what";

impl Hub {
    /// Whether approval `approval` of session `id` waits and is an MCP
    /// server's own question ([`super::Slot`]'s `persons`).
    pub(super) fn asks_person(&self, id: u64, approval: &str) -> bool {
        self.sessions.get(&id).is_some_and(|s| s.pending.iter().any(|a| a == approval) && s.persons.iter().any(|a| a == approval))
    }

    /// Whether approval `approval` of session `id` waits and plainly sends in the user's name.
    fn sends_out(&self, id: u64, approval: &str) -> bool {
        self.task_card(id, approval).is_some_and(|tool| nova_agent::outward::sends_out(&tool))
    }

    /// Whether a server's own question waits in session `id` or under it: a stop of `id` stops those too.
    fn holds_the_persons(&self, id: u64) -> bool {
        let holds = |id: u64| self.sessions.get(&id).is_some_and(|s| s.pending.iter().any(|a| s.persons.iter().any(|p| p == a)));
        holds(id) || self.under(id).into_iter().any(holds)
    }

    /// Whether `client` is session `id`'s own voice, which passes the person's word on ([`super::voice_feed`]).
    fn voice_of(&self, client: &Client, id: u64) -> bool {
        client.door == Door::Task && self.asking_task(client).is_some_and(|me| self.relayed_by_voice(me, id))
    }

    /// Why `client` may not ask `req`, when it would answer for the person
    /// what only they answer; `None`: it may, as far as this goes.
    pub(super) fn persons_refusal(&self, client: &Client, req: &Request) -> Option<String> {
        if client.door == Door::Full {
            return None;
        }
        match req {
            Request::AnswerSaid { .. } => Some("a spoken answer is the user's own, from their window".into()),
            Request::Answer { id, approval, .. } if self.asks_person(*id, approval) => Some(THE_USERS.into()),
            Request::Answer { id, approval, .. } if self.sends_out(*id, approval) => Some(SENDS.into()),
            // Words for a card with no options: the CLI would be told «declined», the journal «allowed».
            Request::Reply { id, approval, .. } if self.asks_person(*id, approval) => Some(THE_USERS.into()),
            Request::Interrupt { id } if self.holds_the_persons(*id) && !self.voice_of(client, *id) => Some(WITHDRAWS.into()),
            _ => None,
        }
    }

    /// The user answered `approval` of session `id` aloud with `heard`.
    pub(super) fn answer_said(&mut self, id: u64, approval: &str, decision: Decision, heard: &str, now: Instant) -> Result<(), String> {
        if !self.asks_person(id, approval) {
            // A dispatcher's task's card, off autopilot ([`super::voiced_task`]).
            return self.answer_task_said(id, approval, decision, heard, now);
        }
        // «На сессию» is not said aloud, and such a card is asked each time anyway.
        let decision = match (decision, consent::said(heard)) {
            (Decision::Deny, _) => Decision::Deny,
            (_, Said::Yes) => Decision::Allow,
            (_, Said::No { .. } | Said::Neither) => return Err("these words are not a plain yes: the card waits for a click".into()),
        };
        self.answer(id, approval, decision, now)?;
        tracing::info!(id, approval, ?decision, heard, "voiced: a server's question answered aloud");
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Voiced { approval: approval.into(), heard: heard.into() });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{elicit, wire::Message, Approval, Event, Tool};
    use serde_json::json;

    fn asks(id: &str, text: &str) -> Event {
        let schema = json!({"type": "object", "properties": {"confirm": {"type": "boolean"}}});
        let (tool, _) = elicit::confirmation("tg", &format!("Отправить в «Избранное» от вашего имени?\n\n{text}"), "form", &schema).unwrap();
        Event::Approval(Approval { id: id.into(), tool, reason: None })
    }

    fn said(id: u64, approval: &str, decision: Decision, heard: &str) -> Request {
        Request::AnswerSaid { id, approval: approval.into(), decision, heard: heard.into() }
    }

    fn refused(reply: &Message) -> bool {
        matches!(reply, Message::Error { .. })
    }

    /// A chat whose agent's `tg` asks before it sends.
    fn asked(w: &mut World, approval: &str) -> u64 {
        let id = w.create();
        w.ask(Request::say(id, "напиши в Избранное: проверка"));
        w.agent(asks(approval, "проверка"));
        id
    }

    #[test]
    fn a_plain_yes_said_aloud_allows_once_and_is_written_down() {
        let mut w = World::new(scratch());
        let id = asked(&mut w, "e1");
        assert_eq!(w.ask(said(id, "e1", Decision::Allow, "Да, отправляй.")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().answers, [("e1".to_string(), Decision::Allow)]);
        let tail: Vec<&Item> = w.hub.sessions[&id].journal.entries().iter().rev().take(2).map(|e| &e.item).collect();
        assert_eq!(tail[0], &Item::Voiced { approval: "e1".into(), heard: "Да, отправляй.".into() });
        assert_eq!(tail[1], &Item::Answered { approval: "e1".into(), decision: Decision::Allow });
        // The same yes again answers nothing: the card is gone, and the next send asks anew.
        assert!(refused(&w.ask(said(id, "e1", Decision::Allow, "Да, отправляй."))), "said twice");
        w.agent(asks("e2", "проверка"));
        assert_eq!(w.fakes.lock().unwrap().answers.len(), 1, "another question of the same words waits for its own answer");
        assert_eq!(w.ask(said(id, "e2", Decision::AllowSession, "да")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().answers.last(), Some(&("e2".to_string(), Decision::Allow)), "never for the session");
    }

    #[test]
    fn words_that_are_not_a_plain_yes_allow_nothing() {
        let mut w = World::new(scratch());
        let id = asked(&mut w, "e1");
        for heard in ["Да, только добавь спасибо.", "Нет.", "Что там по задачам?", ""] {
            assert!(refused(&w.ask(said(id, "e1", Decision::Allow, heard))), "{heard}");
        }
        assert!(w.fakes.lock().unwrap().answers.is_empty(), "the card still waits");
        assert_eq!(w.ask(said(id, "e1", Decision::Deny, "Нет, поменяй начало.")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().answers, [("e1".to_string(), Decision::Deny)]);
    }

    #[test]
    fn only_a_servers_question_is_answered_aloud() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "hi"));
        w.agent(crate::hub::world::approval("a1"));
        assert!(refused(&w.ask(said(id, "a1", Decision::Allow, "да"))), "a command's card is clicked");
        assert!(refused(&w.ask(said(id, "nothing", Decision::Allow, "да"))));
        assert!(w.fakes.lock().unwrap().answers.is_empty());
        // The CLI's counter began anew: the id of an old question now names a command's card.
        let id = asked(&mut w, "codex-1");
        assert_eq!(w.ask(Request::Answer { id, approval: "codex-1".into(), decision: Decision::Deny }), Message::Ok);
        w.agent(Event::Approval(Approval { id: "codex-1".into(), tool: nova_agent::Tool::Command { command: "ls".into(), cwd: None }, reason: None }));
        assert!(refused(&w.ask(said(id, "codex-1", Decision::Allow, "да"))), "the card it names now is a command's");
        let agent = w.client.clone().behind(Door::Dispatcher);
        assert_eq!(w.hub.persons_refusal(&agent, &Request::Answer { id, approval: "codex-1".into(), decision: Decision::Allow }), None, "and no longer the person's alone");
    }

    /// «Автопилот» hands the dispatcher the user's decisions about its tasks' work; what a server
    /// asks the person themselves is not among them.
    #[test]
    fn a_dispatcher_on_autopilot_does_not_answer_a_servers_question() {
        use nova_agent::{wire::Role, Autonomy, Provider};
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::say(t, "напиши Коле")), Message::Ok);
        w.agent(Event::TurnStarted);
        let task = w.fakes.lock().unwrap().voices.last().unwrap().clone();
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        let tools = w.client.clone().behind(Door::Dispatcher);
        // A command's card of its task is its to allow now.
        task.send(crate::hub::world::approval("a1")).unwrap();
        w.next();
        assert_eq!(w.ask_as(&tools, Request::Answer { id: t, approval: "a1".into(), decision: Decision::Allow }), Message::Ok);
        // The server's question is not.
        task.send(asks("e1", "Коля, привет")).unwrap();
        w.next();
        for req in [
            Request::Answer { id: t, approval: "e1".into(), decision: Decision::Allow },
            Request::Reply { id: t, approval: "e1".into(), answers: vec!["да".into()] },
            said(t, "e1", Decision::Allow, "да"),
        ] {
            assert!(refused(&w.ask_as(&tools, req.clone())), "{req:?}");
        }
        assert_eq!(w.fakes.lock().unwrap().answers, [("a1".to_string(), Decision::Allow)], "nothing went to the server");
        assert_eq!(w.ask(Request::Answer { id: t, approval: "e1".into(), decision: Decision::Allow }), Message::Ok, "the user's click");
    }

    /// Ревью-2 (w17), a suspicion made concrete: the dispatcher may neither allow nor refuse a server's own
    /// question (a «нет» cancelled what the user asked to send, eval of 2026-11-21), yet its «Стоп» of the task
    /// withdraws that very question unseen — the same cancel by another tool. On autopilot it is told to decide
    /// everything that waits and never to ask the person, so `stop_task` is what is left to it.
    #[test]
    fn review2_a_dispatcher_does_not_withdraw_a_servers_question_by_stopping_its_task() {
        use nova_agent::{wire::Role, Autonomy, Provider};
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::say(t, "напиши Коле")), Message::Ok);
        w.agent(Event::TurnStarted);
        let task = w.fakes.lock().unwrap().voices.last().unwrap().clone();
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        task.send(asks("e1", "Коля, привет")).unwrap();
        w.next();
        let tools = w.client.clone().behind(Door::Dispatcher);
        let reply = w.ask_as(&tools, Request::Interrupt { id: t });
        // «Стоп» its CLI does not answer: the service ends the turn itself.
        w.later(crate::hub::agents::STOP_ACK);
        let left = w.hub.sessions[&t].pending.clone();
        assert!(left.contains(&"e1".to_string()) && refused(&reply), "a stop over the person's own question is theirs too: {reply:?}, pending {left:?}");
        assert!(left.contains(&"e1".to_string()), "the question still waits for the person");
        // The person's own «Стоп» and answer are theirs as ever; and with no such question waiting, the dispatcher stops its task as before.
        assert_eq!(w.ask(Request::Answer { id: t, approval: "e1".into(), decision: Decision::Allow }), Message::Ok);
        task.send(crate::hub::world::approval("a1")).unwrap();
        w.next();
        assert_eq!(w.ask_as(&tools, Request::Interrupt { id: t }), Message::Ok, "a command's card holds no stop");
    }

    #[test]
    fn no_agents_door_allows_a_servers_question() {
        let mut w = World::new(scratch());
        let id = asked(&mut w, "e1");
        for door in [Door::Dispatcher, Door::Task] {
            let agent = w.client.clone().behind(door);
            for req in [
                Request::Answer { id, approval: "e1".into(), decision: Decision::Allow },
                Request::Answer { id, approval: "e1".into(), decision: Decision::AllowSession },
                said(id, "e1", Decision::Allow, "да"),
                said(id, "e1", Decision::Deny, "нет"),
                Request::Reply { id, approval: "e1".into(), answers: vec!["да".into()] },
            ] {
                assert!(refused(&w.ask_as(&agent, req.clone())), "{door:?} {req:?}");
            }
            // Whatever its door says of the rest, this refusal is not the door's to lift.
            let allow = Request::Answer { id, approval: "e1".into(), decision: Decision::Allow };
            assert_eq!(w.hub.persons_refusal(&agent, &allow).as_deref(), Some(THE_USERS));
            let deny = Request::Answer { id, approval: "e1".into(), decision: Decision::Deny };
            assert_eq!(w.hub.persons_refusal(&agent, &deny).as_deref(), Some(THE_USERS), "nor a «нет» for them");
        }
        assert!(w.fakes.lock().unwrap().answers.is_empty());
        // The user's click, as before.
        assert_eq!(w.ask(Request::Answer { id, approval: "e1".into(), decision: Decision::Allow }), Message::Ok);
    }

    #[test]
    fn no_agent_answers_a_task_card_that_sends_in_the_users_name() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::say(id, "отправь отчёт заказчику"));
        let mail = Tool::Command { command: "mail -s 'Отчёт' client@example.com < report.txt".into(), cwd: None };
        w.agent(Event::Approval(Approval { id: "c1".into(), tool: mail, reason: None }));
        let build = Tool::Command { command: "curl -LO https://example.com/tool.tar.gz".into(), cwd: None };
        w.agent(Event::Approval(Approval { id: "c2".into(), tool: build, reason: None }));
        for door in [Door::Dispatcher, Door::Task] {
            let agent = w.client.clone().behind(door);
            for decision in [Decision::Allow, Decision::AllowSession, Decision::Deny] {
                let req = Request::Answer { id, approval: "c1".into(), decision };
                assert_eq!(w.hub.persons_refusal(&agent, &req).as_deref(), Some(SENDS), "{door:?} {decision:?}");
            }
            let fetch = Request::Answer { id, approval: "c2".into(), decision: Decision::Allow };
            assert_eq!(w.hub.persons_refusal(&agent, &fetch), None, "a download is work, not sending");
        }
        assert_eq!(w.ask(Request::Answer { id, approval: "c1".into(), decision: Decision::Allow }), Message::Ok, "the user's click");
    }
}
