// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's task's question in words answered aloud, and what the
//! task did with an answer said aloud (#605).
//!
//! Task 594 ended its turn «Разрешаете опубликовать этот PR?» with the PR's
//! text; the user, by voice only, said «Да, конечно, разрешаю» three times
//! in the talk with dispatcher 195, and nothing reached the task: the
//! dispatcher may not pass the user's word on (`hub/autopilot/users_answer`),
//! and the window read a task's cards aloud, never its question in words.
//! Now the window reads that question too — the service's words
//! ([`Request::Asked`]), not the dispatcher's retelling — and the user's
//! answer goes by their own door, named by the
//! question's token ([`SessionInfo::asks_token`]): a question asked again,
//! answered meanwhile (by a click, a word in its chat, the dispatcher on
//! autopilot) or gone has another token or none, and the answer is refused.
//! A plain yes, or a no with whatever follows it, goes to the task as the
//! user's own message, the words as heard; anything else answers nothing.
//!
//! Not every question in words is one to answer aloud. Consent to send or
//! publish a text in the user's name (task 594's pull request) needs the
//! exact text and where it goes, read whole and versioned — and in an
//! answer's markdown neither is a field anyone can check: such a question
//! (and any asked over a fenced block, or kept from a turn before) waits
//! for its card or its chat ([`nova_agent::outward`]). A card carries the
//! text in its own fields, and the window reads them whole.
//!
//! Two stages are told, each when it is so: the answer is written (the
//! request's `Ok`: the task's journal has it, its agent is told or it waits
//! for its server), and the task took it ([`Message::VoicedTaken`]: its
//! agent went on with it), sent to the window that talks with the task's
//! dispatcher — itself or through its secretary ([`Hub::heard_through`]). A stage that did not come is not told.
//!
//! While the answer waits for its task — queued for its server, or the
//! task at work on it — the dispatcher's door tells that task nothing
//! ([`Hub::voiced_refusal`]): a word decided over the same question would
//! be a second answer. It ends when the task comes to rest ([`Hub::voiced_rested`],
//! on every way a turn ends: its CLI's end, «Стоп» the service carried
//! out, the CLI gone), never on the next unrelated turn; nor does any
//! other agent's door (a parent task to its subtask). «Стоп» over the
//! queue drops it with the message ([`Hub::voiced_dropped`]). The queue
//! keeps the mark with the message ([`Mark`]): after a restart of the
//! service the answer waits as it did, refusals and «взято» with it.
//!
//! The answer reaches the task's agent as the words said, under the
//! service's mark of their origin ([`nova_agent::aloud`]), kept in the
//! journal and the queue with the message: never as the same words
//! written.
//!
//! [`Request::Asked`]: nova_agent::wire::Request::Asked
//! [`SessionInfo::asks_token`]: nova_agent::wire::SessionInfo::asks_token

use super::Hub;
use nova_agent::{
    consent::{self, Said},
    wire::{Item, Message},
    Decision, Event,
};
use std::time::Instant;

/// Answers said aloud not yet taken that are remembered: one or two wait at
/// a time; an older one past this is not told as taken.
const UNTAKEN: usize = 16;

/// Answers said aloud whose task has not gone on with them yet, and the
/// tasks whose turn on such an answer has not ended.
#[derive(Default)]
pub(super) struct Untaken {
    given: Vec<Given>,
    on_it: Vec<u64>,
}

/// An answer said aloud that waits in the server's queue, as the queue keeps it ([`super::queue`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Mark {
    pub(super) approval: String,
    pub(super) dispatcher: u64,
}

struct Given {
    task: u64,
    approval: String,
    /// The dispatcher whose talk hears that the task took it.
    dispatcher: u64,
}

impl Untaken {
    fn give(&mut self, task: u64, approval: &str, dispatcher: u64) {
        self.given.retain(|g| g.task != task);
        self.on_it.retain(|t| *t != task);
        if self.given.len() >= UNTAKEN {
            self.given.remove(0);
        }
        if self.on_it.len() >= UNTAKEN {
            self.on_it.remove(0);
        }
        self.given.push(Given { task, approval: approval.into(), dispatcher });
        self.on_it.push(task);
    }

    fn take(&mut self, task: u64) -> Option<Given> {
        let at = self.given.iter().position(|g| g.task == task)?;
        Some(self.given.remove(at))
    }

    /// Task `task` is done with what was answered: nothing of it is told or kept.
    fn over(&mut self, task: u64) {
        self.given.retain(|g| g.task != task);
        self.on_it.retain(|t| *t != task);
    }
}

/// `text` as words, lower case: a question is found in the turn's text
/// whatever marks («**», «`») were around it.
fn plain(text: &str) -> String {
    let lower = text.to_lowercase();
    lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Why the question in words `question`, asked in a turn that said `said`,
/// is not one to answer aloud; `None`: it is.
fn not_aloud(question: &str, said: &str) -> Option<&'static str> {
    if !plain(said).contains(&plain(question.trim_end_matches('…'))) {
        // Kept from a turn before (its agent said something else since): what it asked about is there, not here.
        return Some("its question was asked in a turn before this one: it waits in its chat");
    }
    // Consent to a text in the user's name, or a question about something shown: where that text begins and ends,
    // and which version the question means, is the author's markdown, not a field the window reads whole.
    (nova_agent::outward::sends(question) || said.contains("```"))
        .then_some("its question asks consent to a text in words: that consent is given on a card with the text, or in its chat")
}

impl Hub {
    /// What session `id` asks the user in words, for the voice to read
    /// ([`nova_agent::wire::Request::Asked`]): from the very turn that
    /// asked, or nothing — a question kept from a turn before (its agent
    /// said something else since) has its text there, not here.
    pub(super) fn asked_aloud(&self, id: u64) -> Result<Message, String> {
        let slot = self.sessions.get(&id).ok_or_else(|| super::no_session(id))?;
        let (Some(question), Some(token)) = (slot.info.asks.clone(), slot.info.asks_token()) else {
            return Err("it asks nothing in words now".into());
        };
        if let Some(why) = not_aloud(&question, &slot.turn_said()) {
            return Err(why.into());
        }
        Ok(Message::Asked { id, token, question })
    }

    /// The user answered task `id`'s question in words, named `token`,
    /// aloud: `words` is the answer, `heard` all they said.
    pub(super) fn answer_asks_said(&mut self, id: u64, token: &str, decision: Decision, words: &str, heard: &str, now: Instant) -> Result<(), String> {
        let slot = self.sessions.get(&id).ok_or_else(|| super::no_session(id))?;
        if slot.info.asks_token().as_deref() != Some(token) {
            return Err("that question waits no more: answered, asked again or gone".into());
        }
        // The same rule as for reading it: the window's word that it was read does not stand for it.
        if let Some(why) = slot.info.asks.as_deref().and_then(|q| not_aloud(q, &slot.turn_said())) {
            return Err(why.into());
        }
        match (decision, consent::said(words)) {
            (Decision::Deny, _) | (_, Said::No { .. } | Said::Yes) => {}
            (_, Said::Neither) => return Err("these words are not a plain yes or a no: the question waits".into()),
        }
        tracing::info!(id, token, heard, "voiced: a task's question in words answered aloud");
        if let Some(slot) = self.sessions.get_mut(&id) {
            slot.record(Item::Voiced { approval: token.into(), heard: heard.into() });
            // Its origin, the service's alone: the agent hears the words after the mark, never as the same words written.
            slot.carried.aloud = Some(nova_agent::aloud::Aloud { question: token.into() });
        }
        // The user's own message, the words as they said them; its dispatcher hears of it.
        let sent = self.say_by_user(id, heard, &[], now);
        // Not taken: the origin is not left for the next message.
        if let (Err(_), Some(slot)) = (&sent, self.sessions.get_mut(&id)) {
            slot.carried.aloud = None;
        }
        sent
    }

    /// The answer said aloud to `approval` of task `id` is written: the
    /// window of `dispatcher`'s talk hears when the task takes it.
    pub(super) fn voiced_given(&mut self, id: u64, approval: &str, dispatcher: u64) {
        self.untaken.give(id, approval, dispatcher);
        // A question in words is answered by a message, which may wait for its server: the mark goes with it, and
        // comes back with it after a restart. (A card is answered only while its turn runs: nothing of it waits.)
        if nova_agent::asks::is_token(approval) {
            self.held.mark_voiced(id, Mark { approval: approval.into(), dispatcher });
        }
    }

    /// The queue read back after a restart: an answer said aloud that waits in it waits as it did —
    /// agents' doors tell its task nothing, and «взято» is told when it is taken.
    pub(super) fn voiced_revived(&mut self) {
        for (task, mark) in self.held.voiced_marks() {
            self.untaken.give(task, &mark.approval, mark.dispatcher);
        }
    }

    /// Session `id`'s waiting messages are dropped («Стоп» over the queue, the task closed): an answer
    /// said aloud among them will not be taken, and nothing of it holds.
    pub(super) fn voiced_dropped(&mut self, id: u64) {
        self.untaken.over(id);
    }

    /// Why an agent may not tell task `id` anything now, nor stop it: the user
    /// answered it aloud, and its turn on that answer runs — the
    /// dispatcher's word, decided over the same question, would be a second
    /// answer to it (on autopilot it may tell its tasks anything). `None`: it may.
    pub(super) fn voiced_refusal(&self, client: &crate::server::Client, req: &nova_agent::wire::Request) -> Option<String> {
        use nova_agent::wire::Request as R;
        // A word over it, or a stop that would undo it unheard (review 621): the user's own «Стоп» stays theirs.
        let (R::Say { id, .. } | R::Interrupt { id } | R::CancelResume { id }) = req else { return None };
        // Any agent's door: the dispatcher's, and a parent task's to its subtask at any depth.
        (client.door != crate::doors::Door::Full && self.untaken.on_it.contains(id))
            .then(|| "the user answered this task's question aloud just now: wait until its turn on their answer ends".into())
    }

    /// Session `id` came to rest, however its turn ended: an answer said
    /// aloud to it is over — unless it still waits for its server, then it
    /// is that answer's turn that is to come.
    pub(super) fn voiced_rested(&mut self, id: u64) {
        if self.sessions.get(&id).is_some_and(|s| s.held) {
            return;
        }
        self.untaken.over(id);
    }

    /// Session `id`'s agent told `event`: one that shows it went on, after
    /// an answer said aloud, is that answer taken.
    pub(super) fn voiced_heard(&mut self, id: u64, event: &Event) {
        let went_on = matches!(
            event,
            Event::TurnStarted | Event::Text { .. } | Event::Thinking { .. } | Event::ToolStarted { .. } | Event::ToolFinished { .. }
        );
        let Some(given) = went_on.then(|| self.untaken.take(id)).flatten() else { return };
        tracing::info!(id, approval = %given.approval, "voiced: the task took the answer said aloud");
        let taken = Message::VoicedTaken { id, approval: given.approval };
        // The window talks with the dispatcher itself, or through its secretary (#2079).
        if let Some(talk) = self.heard_through(given.dispatcher) {
            talk.push(&taken);
        }
    }
}

#[cfg(test)]
#[path = "voiced_asks_tests.rs"]
mod tests;
