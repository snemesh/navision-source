// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Answers to what an agent asked: a decision on its approval
//! ([`Hub::answer`]), and the options chosen for a question with options
//! ([`nova_agent::question`]), which is answered with them, not «Разрешить».
//!
//! The CLI gets the answers as its own dialog gives them; the journal marks
//! the approval answered (allowed: the agent goes on), so older windows close
//! its card as for any answer. A command out of the cage is no question.

use super::{host, no_session, Hub};
use nova_agent::{wire::Item, Decision};

impl Hub {
    pub(super) fn answer(&mut self, id: u64, approval: &str, decision: Decision, now: std::time::Instant) -> Result<(), String> {
        self.answer_by(id, approval, decision, false, now)
    }

    /// [`Hub::answer`]; `by_dispatcher`: the dispatcher answered its own ask
    /// to archive (on autopilot), not the person.
    pub(super) fn answer_by(&mut self, id: u64, approval: &str, decision: Decision, by_dispatcher: bool, now: std::time::Instant) -> Result<(), String> {
        // A dispatcher's ask to archive is the service's question too ([`archive_ask`]).
        if self.asks_archive(id, approval) {
            self.answer_archive(id, approval, decision, by_dispatcher, now);
            return Ok(());
        }
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if !slot.pending.iter().any(|a| a == approval) {
            return Err("this request was already answered".into());
        }
        // A command out of the cage is the service's question, not the CLI's.
        match self.host.remove(approval) {
            Some(waiting) => host::answer(slot, waiting, decision),
            None => {
                if let Some(agent) = &slot.agent {
                    agent.answer(approval, decision).map_err(|e| e.to_string())?;
                }
                slot.asked.answered(approval, decision);
            }
        }
        slot.record(Item::Answered { approval: approval.into(), decision });
        self.unpended(id, approval, now);
        Ok(())
    }

    pub(super) fn reply(&mut self, id: u64, approval: &str, answers: Vec<String>, now: std::time::Instant) -> Result<(), String> {
        let slot = self.sessions.get_mut(&id).ok_or_else(|| no_session(id))?;
        if !slot.pending.iter().any(|a| a == approval) {
            return Err("this request was already answered".into());
        }
        if self.host.contains_key(approval) {
            return Err("this request is a command, not a question: answer it allow or deny".into());
        }
        if answers.iter().all(|a| a.trim().is_empty()) {
            return Err("an answer is needed: the option chosen or the user's own words".into());
        }
        if let Some(agent) = &slot.agent {
            agent.reply(approval, &answers).map_err(|e| e.to_string())?;
        }
        slot.asked.answered(approval, Decision::Deny);
        slot.record(Item::Answered { approval: approval.into(), decision: Decision::Allow });
        self.unpended(id, approval, now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::world::World;
    use crate::journal::tests::scratch;
    use nova_agent::{
        wire::{Item, Message, Request},
        Approval, Decision, Event, Tool, QUESTION_TOOL,
    };

    #[test]
    fn a_question_gets_its_answers_once() {
        let mut w = World::new(scratch());
        let id = w.create();
        w.ask(Request::Attach { id, after: 0 });
        assert_eq!(w.ask(Request::say(id, "сделай отчёт")), Message::Ok);
        let input = serde_json::json!({"questions": [{"question": "Какой формат?", "options": [{"label": "PDF"}, {"label": "PNG"}]}]});
        w.agent(Event::Approval(Approval { id: "q1".into(), tool: Tool::Other { name: QUESTION_TOOL.into(), input }, reason: None }));
        let reply = |answers: &[&str]| Request::Reply { id, approval: "q1".into(), answers: answers.iter().map(|a| a.to_string()).collect() };
        assert!(matches!(w.ask(reply(&[" "])), Message::Error { .. }), "an empty answer");
        assert_eq!(w.ask(reply(&["PNG"])), Message::Ok);
        assert_eq!(w.fakes.lock().unwrap().replies, vec![("q1".to_string(), vec!["PNG".to_string()])]);
        let seen = w.seen();
        assert!(seen.iter().any(|e| e.item == Item::Answered { approval: "q1".into(), decision: Decision::Allow }), "{seen:?}");
        assert!(matches!(w.ask(reply(&["PDF"])), Message::Error { .. }), "answered once");
    }
}
