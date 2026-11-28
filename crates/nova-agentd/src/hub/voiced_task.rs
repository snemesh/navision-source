// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's task's card answered aloud (#1782). Off «Автопилот» the
//! dispatcher may not answer its tasks' cards (`hub/users_answer`): the
//! user does, on the card itself. The window shows a waiting task's card
//! in the dispatcher's chat and, in a voice talk with that dispatcher,
//! reads it aloud; the user's next phrase answers that very card, by the
//! user's own door, named by the task's id and the card's.
//!
//! As with a server's own question ([`super::voiced`]) the service reads
//! the words itself and does not take the window's word for what they
//! meant:
//!
//! - a permission is allowed once (never «до конца задачи») only by words
//!   that are nothing but a yes ([`consent::said`]);
//! - a question with one set of options is answered only by words that
//!   are nothing but one option's label ([`consent::option`]);
//! - a refusal is anyone's: a no declines either.
//!
//! A task's question in words is answered aloud the same way, by its
//! token ([`super::voiced_asks`]).
//!
//! The user may also name the task: «Ответь “да” задаче 594»
//! ([`nova_agent::addressed`], #605). Then the words must name this very
//! task, and its answer is what they say to it. On autopilot the dispatcher
//! decides what its tasks ask and the window reads nothing by itself: a
//! question is read there only when the user named its task, and their
//! word to it is theirs, in any mode. Who answers first answers: the card
//! leaves `pending`, the question its token, and the second is refused —
//! one answer reaches the task. The words are kept in the task's journal
//! ([`Item::Voiced`]).

use super::Hub;
use nova_agent::{
    addressed,
    consent::{self, Said},
    question,
    wire::{Item, Role},
    Decision, Event, Tool,
};
use std::time::Instant;

/// How far up a task's parents are looked for its dispatcher: a chain is
/// short, the bound keeps a loop of bad data finite.
const ABOVE: usize = 8;

impl Hub {
    /// The dispatcher session `id` is a task of, at any depth.
    fn dispatcher_above(&self, id: u64) -> Option<&super::Slot> {
        let mut at = self.sessions.get(&id)?.info.parent;
        for _ in 0..ABOVE {
            let slot = self.sessions.get(&at?)?;
            if slot.info.role == Role::Dispatcher {
                return Some(slot);
            }
            at = slot.info.parent;
        }
        None
    }

    /// The card `approval` of session `id` as the user may answer it aloud:
    /// it waits, it is the agent's own (not a command out of the cage, not
    /// an ask to archive), and its journal has it.
    pub(super) fn task_card(&self, id: u64, approval: &str) -> Option<Tool> {
        if self.host.contains_key(approval) || nova_agent::archive_ask::is(approval) {
            return None;
        }
        let slot = self.sessions.get(&id).filter(|s| s.pending.iter().any(|a| a == approval))?;
        slot.journal.entries().iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::Approval(a) } if a.id == approval => Some(a.tool.clone()),
            _ => None,
        })
    }

    /// The user answered card `approval` of task `id` aloud with `heard`
    /// (`decision`: what their window took it for).
    pub(super) fn answer_task_said(&mut self, id: u64, approval: &str, decision: Decision, heard: &str, now: Instant) -> Result<(), String> {
        let Some(dispatcher) = self.dispatcher_above(id).map(|d| d.info.id) else {
            return Err("only a server's own question, or a dispatcher's task's, is answered aloud".into());
        };
        let to = addressed::parse(heard);
        let title = self.sessions.get(&id).map(|s| s.info.title.clone()).unwrap_or_default();
        if to.as_ref().is_some_and(|a| !addressed::names(&a.name, id, &title)) {
            return Err("these words name another task".into());
        }
        let words = to.as_ref().map_or(heard, |a| a.answer.as_str());
        if nova_agent::asks::is_token(approval) {
            self.answer_asks_said(id, approval, decision, words, heard, now)?;
            self.voiced_given(id, approval, dispatcher);
            return Ok(());
        }
        let Some(tool) = self.task_card(id, approval) else {
            return Err("that card waits no more, or it is answered on its card".into());
        };
        // Closed by default: only a kind known to send nothing out ([`nova_agent::outward::voiced`]).
        nova_agent::outward::voiced(&tool)?;
        let refused = decision == Decision::Deny || matches!(consent::said(words), Said::No { .. });
        let asked = question::questions(&tool);
        match &asked[..] {
            _ if refused => self.answer(id, approval, Decision::Deny, now)?,
            [] => match consent::said(words) {
                // «До конца задачи» is not said aloud: a yes allows this once.
                Said::Yes => self.answer(id, approval, Decision::Allow, now)?,
                _ => return Err("these words are not a plain yes: the card waits for a click".into()),
            },
            [one] if !one.multi => {
                let labels: Vec<String> = one.options.iter().map(|c| c.label.clone()).collect();
                let Some(label) = consent::option(words, &labels) else {
                    return Err("these words are not one of the options: the card waits for a click".into());
                };
                // The user's choice, passed on as it is.
                self.reply(id, approval, vec![label.to_string()], now)?;
            }
            _ => return Err("a question of several parts is answered on its card".into()),
        }
        tracing::info!(id, approval, refused, heard, "voiced: a dispatcher's task's card answered aloud");
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Voiced { approval: approval.into(), heard: heard.into() });
        }
        self.voiced_given(id, approval, dispatcher);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::{doors::Door, hub::world::World, journal::tests::scratch};
    use nova_agent::{
        wire::{Item, Message, Request, Role},
        Approval, Autonomy, Decision, Event, Provider, Tool, QUESTION_TOOL,
    };
    use std::sync::mpsc::Sender;

    /// A dispatcher off autopilot and its task in a turn, with that task's agent.
    fn world() -> (World, u64, u64, Sender<Event>) {
        let mut w = World::new(scratch());
        let Message::Created { id: d } = w.ask(Request::Dispatcher { provider: None, model: None, autonomy: Some(Autonomy::Auto), project: None }) else { panic!() };
        let cwd = std::env::temp_dir().to_string_lossy().into_owned();
        let create = Request::Create { provider: Provider::CLAUDE, cwd, model: None, autonomy: Autonomy::Ask, profile: None, role: Role::Chat, parent: Some(d) };
        let Message::Created { id: t } = w.ask(create) else { panic!() };
        assert_eq!(w.ask(Request::say(t, "собери и проверь")), Message::Ok);
        w.agent(Event::TurnStarted);
        let task = w.fakes.lock().unwrap().voices.last().unwrap().clone();
        (w, d, t, task)
    }

    fn card(w: &mut World, task: &Sender<Event>, id: &str, tool: Tool) {
        task.send(Event::Approval(Approval { id: id.into(), tool, reason: None })).unwrap();
        w.next();
    }

    fn command() -> Tool {
        Tool::Edit { path: "/p/src/lib.rs".into(), diff: None, files: Vec::new() }
    }

    fn question() -> Tool {
        let input = serde_json::json!({"questions": [{"question": "Как делаем?", "options": [{"label": "Как в макете"}, {"label": "Проще"}]}]});
        Tool::Other { name: QUESTION_TOOL.into(), input }
    }

    fn said(id: u64, approval: &str, heard: &str) -> Request {
        Request::AnswerSaid { id, approval: approval.into(), decision: Decision::Allow, heard: heard.into() }
    }

    fn voiced(w: &World, t: u64) -> Vec<String> {
        w.hub.sessions[&t].journal.entries().iter().filter_map(|e| match &e.item {
            Item::Voiced { heard, .. } => Some(heard.clone()),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_plain_yes_allows_the_tasks_card_once_and_is_written_down() {
        let (mut w, _, t, task) = world();
        card(&mut w, &task, "a1", command());
        for heard in ["Да, только потом", "Что там?", ""] {
            assert!(matches!(w.ask(said(t, "a1", heard)), Message::Error { .. }), "{heard}");
        }
        assert!(w.fakes.lock().unwrap().answers.is_empty(), "the card still waits");
        assert_eq!(w.ask(Request::AnswerSaid { id: t, approval: "a1".into(), decision: Decision::AllowSession, heard: "Да.".into() }), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().answers, [("a1".to_string(), Decision::Allow)], "once, never to the task's end");
        assert_eq!(voiced(&w, t), ["Да."]);
        assert!(matches!(w.ask(said(t, "a1", "Да.")), Message::Error { .. }), "said twice: the card is gone");
    }

    #[test]
    fn a_question_is_answered_by_an_options_label_and_a_no_declines() {
        let (mut w, _, t, task) = world();
        card(&mut w, &task, "q1", question());
        for heard in ["Да", "Как в макете или проще", "Сделай как в макете и отправь"] {
            assert!(matches!(w.ask(said(t, "q1", heard)), Message::Error { .. }), "{heard}");
        }
        assert_eq!(w.ask(said(t, "q1", "Давай как в макете.")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().replies, [("q1".to_string(), vec!["Как в макете".to_string()])], "the choice as it is");
        card(&mut w, &task, "q2", question());
        assert_eq!(w.ask(said(t, "q2", "Нет, подожди.")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().answers, [("q2".to_string(), Decision::Deny)]);
    }

    #[test]
    fn by_an_agents_door_nothing_is_answered_aloud_and_the_users_word_is_theirs_on_autopilot_too() {
        let (mut w, d, t, task) = world();
        card(&mut w, &task, "a1", command());
        let agent = w.client.clone().behind(Door::Dispatcher);
        assert!(matches!(w.ask_as(&agent, said(t, "a1", "Да")), Message::Error { .. }), "the dispatcher's door");
        assert!(w.fakes.lock().unwrap().answers.is_empty());
        // On autopilot the window reads a card only when the user names its task (#605): their yes then is theirs.
        assert_eq!(w.ask(Request::Autopilot { id: d, on: true }), Message::Ok);
        assert_eq!(w.ask(said(t, "a1", "Да")), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().answers, [("a1".to_string(), Decision::Allow)]);
        // A chat of no dispatcher answers its card by the click.
        let chat = w.create();
        w.ask(Request::say(chat, "hi"));
        w.agent(crate::hub::world::approval("c1"));
        assert!(matches!(w.ask(said(chat, "c1", "Да")), Message::Error { .. }));
    }
}
