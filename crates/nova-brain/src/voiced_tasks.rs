// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the voice reads of a dispatcher's task asking in words, and what
//! it says the service did with an answer said aloud (#605).
//!
//! A task's question in words is read as the service gives it
//! (`Request::Asked`): the question, named by its token — never the
//! dispatcher's retelling. One that asks consent to send or publish a text
//! the service does not give: that consent is a card's (`nova_agent::outward`). It is
//! asked once per change of the task in the list (its `updated`), the
//! list's own news, never a timer.
//!
//! An answer said aloud to a task has two stages, each told when it is so:
//! the service wrote it (its reply to `AnswerSaid`), then the task took it
//! (`Message::VoicedTaken`, pushed on the talk's connection). A stage that
//! did not come is not told.

use crate::talk::{Do, TaskRead};
use crate::BrainApp;
use std::collections::HashMap;

/// A task's question in words as the service gives it to be read.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub token: String,
    pub question: String,
}

/// What the window knows of the talked-to dispatcher's tasks asking in words.
#[derive(Debug, Default)]
pub(crate) struct Words {
    /// Each such task's `updated` it was asked at, and what came.
    asked: HashMap<u64, (i64, Option<Asked>)>,
    /// Tasks answered aloud whose stages are still to be told: the card or
    /// token answered and the task's title, the latest few.
    given: Vec<(u64, String, String)>,
}

/// Answers said aloud whose stages are remembered: a server's own question
/// of a task is never told taken, and must not stay for ever.
const GIVEN: usize = 16;

/// What the service says when the question it was answered to waits no more
/// (`hub/voiced_asks`, `hub/voiced_task`): the user hears that, not a failure.
const GONE: [&str; 2] = ["waits no more", "no longer"];

impl Words {
    /// The tasks asking in words are `asking` (id, updated): those whose
    /// question is not asked for this change yet are returned, the rest forgotten.
    pub(crate) fn listed(&mut self, asking: &[(u64, i64)]) -> Vec<u64> {
        self.asked.retain(|id, _| asking.iter().any(|(a, _)| a == id));
        let mut new = Vec::new();
        for (id, updated) in asking {
            if self.asked.get(id).is_none_or(|(at, _)| at != updated) {
                self.asked.insert(*id, (*updated, None));
                new.push(*id);
            }
        }
        new
    }

    /// What task `id`, at `updated`, titled `title`, asks, to be read; `None`:
    /// not come yet, or nothing to read.
    pub(crate) fn read(&self, id: u64, updated: i64, title: &str) -> Option<TaskRead> {
        let (_, Some(a)) = self.asked.get(&id).filter(|(at, _)| *at == updated)? else { return None };
        let question = crate::words::talk::task_asks_words(title, &a.question);
        Some(TaskRead { task: id, approval: a.token.clone(), question, ..Default::default() })
    }

    /// Whether task `id`'s question in words is still `token`, as the window knows.
    pub(crate) fn waits(&self, id: u64, token: &str) -> bool {
        self.asked.get(&id).is_some_and(|(_, a)| a.as_ref().is_some_and(|a| a.token == token))
    }

    /// Card or token `approval` of task `title` (`id`) was answered aloud: its stages are to be told.
    pub(crate) fn given(&mut self, id: u64, approval: &str, title: String) {
        self.given.retain(|(t, a, _)| !(*t == id && a == approval));
        if self.given.len() >= GIVEN {
            self.given.remove(0);
        }
        self.given.push((id, approval.into(), title));
    }

    /// The title of task `id` answered aloud to `approval`, forgotten when `done`.
    fn title(&mut self, id: u64, approval: &str, done: bool) -> Option<String> {
        let at = self.given.iter().position(|(t, a, _)| *t == id && a == approval)?;
        Some(match done {
            true => self.given.remove(at).2,
            false => self.given[at].2.clone(),
        })
    }
}

impl BrainApp {
    /// What task `id` asks in words came (`None`: nothing now, or an older service).
    pub(crate) fn task_asked_words(&mut self, id: u64, asked: Option<Asked>) {
        let Some(entry) = self.task_cards.words.asked.get_mut(&id) else { return };
        entry.1 = asked;
        self.talk_task_cards();
    }

    /// The service wrote the answer said aloud to `approval` of task `id`, or why not.
    pub(crate) fn task_answered_aloud(&mut self, id: u64, approval: &str, error: Option<&str>) {
        let Some(title) = self.task_cards.words.title(id, approval, error.is_some()) else { return };
        let ok = error.is_none();
        tracing::info!(id, approval, ok, error, "talk: the service told what it did with the answer said aloud");
        let told = match error {
            None => crate::talk::Told::Written,
            Some(e) if GONE.iter().any(|g| e.contains(g)) => crate::talk::Told::Gone,
            Some(_) => crate::talk::Told::NotWritten,
        };
        let out = self.talk.state.task_answer_told(&title, told);
        self.run_talk(out);
    }

    /// Task `id` took the answer said aloud to `approval`: the effects to run.
    pub(crate) fn task_took_aloud(&mut self, id: u64, approval: &str) -> Vec<Do> {
        let Some(title) = self.task_cards.words.title(id, approval, true) else { return Vec::new() };
        tracing::info!(id, approval, "talk: the task took the answer said aloud");
        self.talk.state.task_took(&title)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(token: &str) -> Option<Asked> {
        Some(Asked { token: token.into(), question: "Перезапустить прогон?".into() })
    }

    #[test]
    fn a_question_is_asked_once_per_change_and_read_as_the_service_gave_it() {
        let mut w = Words::default();
        assert_eq!(w.listed(&[(9, 5)]), [9]);
        assert!(w.listed(&[(9, 5)]).is_empty(), "once per change");
        assert_eq!(w.read(9, 5, "Сборка"), None, "not come yet");
        w.asked.get_mut(&9).unwrap().1 = asked("asks:5");
        let read = w.read(9, 5, "Сборка").unwrap();
        assert_eq!(read.approval, "asks:5");
        assert!(read.question.ends_with("Перезапустить прогон?"), "{}", read.question);
        assert!(w.waits(9, "asks:5") && !w.waits(9, "asks:4"));
        assert_eq!(w.read(9, 6, "Сборка"), None, "the task changed: asked again first");
        assert_eq!(w.listed(&[(9, 6)]), [9]);
        assert!(w.listed(&[]).is_empty() && !w.waits(9, "asks:5"), "no longer asking: forgotten");
    }
}
