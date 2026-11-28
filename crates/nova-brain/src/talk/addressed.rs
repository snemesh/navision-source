// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Ответь “да” задаче 594» in a voice talk with a dispatcher (#605).
//!
//! The user talks by voice only, away from the screen. A task of the
//! dispatcher waits for their answer — a card, or a question in words —
//! and the dispatcher may not pass their word on: its model would decide
//! what they meant. So these words are read here, before the dispatcher
//! hears them, by the closed reading [`nova_agent::addressed`], and the
//! answer goes by the user's door to that task (`Do::AnswerTask`), named by
//! the card's id or the question's token; the service reads the words
//! again (`nova-agentd`'s `hub/voiced_task`).
//!
//! - **One phrase** answers when the words name exactly one waiting task,
//!   this talk read that very question to its end (and its exact text, when
//!   it asks consent to one) — the same token, so not asked again since —
//!   and the phrase began after that reading. A plain yes allows, a no
//!   refuses; anything else is not passed on, and the user is told so.
//! - **Read first** otherwise: a question not read in this talk (on
//!   autopilot nothing is read by itself), read before it changed, or read
//!   while the phrase began. The talk reads it now, the service's words,
//!   and the next phrase answers it ([`super::consent`]).
//! - **Which task**, said aloud, when the words fit several.
//! - Words that name no waiting task go to the dispatcher as ever.
//!
//! A server's own question of a task (the person's card) is not answered
//! by words that name the task: its yes is a plain yes to the card read
//! whole, as before. What the service did with the answer is told when it
//! is so: written ([`Talk::task_answer_told`]), then taken by the task
//! ([`Talk::task_took`]).

use super::{consent::Asked, task_asked::Task, Do, TaskRead, Talk};
use nova_agent::{
    addressed,
    consent::{said, Said},
    Decision,
};
use std::time::Instant;

/// Questions read to their end that are remembered: a dispatcher has a
/// few tasks waiting at a time.
const PRESENTED: usize = 16;

/// What the talk knows of its dispatcher's tasks' questions.
#[derive(Debug, Default)]
pub(super) struct Voiced {
    /// What may be answered aloud now, as the window last said.
    cards: Vec<TaskRead>,
    /// (task, card or token) read to their end in this talk.
    presented: Vec<(u64, String)>,
    /// Every task of the dispatcher that waits for the user (id, title), read aloud or not.
    waiting: Vec<(u64, String)>,
}

/// What the service did with an answer said aloud, as the user is told.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Told {
    /// Written: the task's journal has it.
    Written,
    /// The question it was said to waits no more: changed, answered, gone.
    Gone,
    /// Not written, for another reason (no service, words it did not take).
    NotWritten,
}

impl Voiced {
    /// The window says what waits now: a question no longer among it was
    /// answered, asked again or is gone, and its reading counts no more.
    pub(super) fn listed(&mut self, cards: &[TaskRead]) {
        self.cards = cards.to_vec();
        self.presented.retain(|(t, a)| cards.iter().any(|c| c.task == *t && c.approval == *a));
    }

    /// Question `approval` of task `task` was read to its end.
    pub(super) fn presented(&mut self, task: u64, approval: &str) {
        self.presented.retain(|(t, _)| *t != task);
        if self.presented.len() >= PRESENTED {
            self.presented.remove(0);
        }
        self.presented.push((task, approval.into()));
    }

    fn was_presented(&self, c: &TaskRead) -> bool {
        self.presented.iter().any(|(t, a)| *t == c.task && *a == c.approval)
    }

    /// The talk is over: nothing read in it counts in the next.
    pub(super) fn over(&mut self) {
        self.presented.clear();
    }
}

impl Talk {
    /// The phrase `phrase` passes an answer to a task by its name: what
    /// the talk does with it; `None`: it names no waiting task, and goes on
    /// its way. `over_question`: it began before a question was heard whole.
    pub(super) fn addressed(&mut self, phrase: &str, over_question: bool, now: Instant) -> Option<Vec<Do>> {
        let to = addressed::parse(phrase)?;
        let fits: Vec<TaskRead> = self.voiced.cards.iter().filter(|c| addressed::names(&to.name, c.task, &c.title)).cloned().collect();
        match &fits[..] {
            // A waiting task, its question not one to answer aloud (a command as root, several parts, a long text).
            [] => {
                let (id, title) = self.voiced.waiting.iter().find(|(id, title)| addressed::names(&to.name, *id, title))?.clone();
                tracing::info!(task = id, %phrase, "talk: a task named whose question is not answered aloud");
                let mut out = self.hush_told(now);
                self.say_whole(crate::words::talk::task_not_aloud(&crate::title::shown(&title)), &mut out);
                Some(out)
            }
            [one] => Some(self.answer_named(one, &to.answer, phrase, over_question, now)),
            many => {
                tracing::info!(%phrase, fits = many.len(), "talk: words name several waiting tasks");
                let mut out = self.hush_told(now);
                let list: Vec<String> = many.iter().map(|c| format!("{} «{}»", c.task, crate::title::shown(&c.title))).collect();
                self.say_whole(crate::words::talk::task_which(&list.join(", ")), &mut out);
                Some(out)
            }
        }
    }

    fn answer_named(&mut self, c: &TaskRead, answer: &str, phrase: &str, over_question: bool, now: Instant) -> Vec<Do> {
        let mut out = self.hush_told(now);
        if c.personal || over_question || !self.voiced.was_presented(c) {
            tracing::info!(task = c.task, approval = %c.approval, over_question, "talk: a task named, its question not just read: read now");
            self.task_given.insert((c.task, c.approval.clone()));
            self.asked = Some(Asked::task(Task { id: c.task, options: c.options.clone() }, &c.approval, &c.question));
            self.read_unread(&mut out);
            return out;
        }
        let words = match c.options.is_empty() {
            true => said(answer),
            false => match (nova_agent::consent::option(answer, &c.options), said(answer)) {
                (Some(_), _) => Said::Yes,
                (None, no @ Said::No { .. }) => no,
                (None, _) => Said::Neither,
            },
        };
        let decision = match words {
            Said::Yes => Decision::Allow,
            Said::No { .. } => Decision::Deny,
            Said::Neither => {
                tracing::info!(task = c.task, %phrase, "talk: words to a task by its name are neither a yes nor a no");
                self.say_whole(crate::words::talk::task_answer_unclear().to_string(), &mut out);
                return out;
            }
        };
        tracing::info!(task = c.task, approval = %c.approval, ?decision, %phrase, "talk: a task answered by its name");
        if self.asked.as_ref().is_some_and(|a| a.task.as_ref().is_some_and(|t| t.id == c.task)) {
            self.asked = None;
        }
        self.voiced.presented.retain(|(t, _)| *t != c.task);
        out.push(Do::AnswerTask { task: c.task, approval: c.approval.clone(), decision, heard: phrase.into() });
        out
    }

    /// Every task of the dispatcher that waits for the user now (id, title).
    pub fn tasks_waiting(&mut self, waiting: Vec<(u64, String)>) {
        self.voiced.waiting = waiting;
    }

    /// What the service did with the answer said aloud to task `title`.
    pub fn task_answer_told(&mut self, title: &str, told: Told) -> Vec<Do> {
        let mut out = Vec::new();
        if !self.on() {
            return out;
        }
        let title = crate::title::shown(title);
        let text = match told {
            Told::Written => crate::words::talk::task_answer_written(&title),
            Told::Gone => crate::words::talk::task_answer_refused(&title),
            Told::NotWritten => crate::words::talk::task_answer_not_written(&title),
        };
        self.say_whole(text, &mut out);
        out
    }

    /// Task `title` went on with the answer said aloud.
    pub fn task_took(&mut self, title: &str) -> Vec<Do> {
        let mut out = Vec::new();
        if self.on() {
            self.say_whole(crate::words::talk::task_answer_taken(&crate::title::shown(title)), &mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Heard as Mic, SpeechEnd, Spoke};
    use super::*;
    use crate::{Entry, Item};
    use std::time::Duration;

    const ASKS: &str = "Задача «Автономность Диспетчера» спрашивает: Разрешаете опубликовать этот PR? Текст: …";

    struct Scene {
        talk: Talk,
        at: Instant,
    }

    impl Scene {
        fn new() -> Self {
            let mut talk = Talk::default();
            talk.toggle(0);
            talk.observe(Some(7), &[Entry { seq: 1, at: 1, item: Item::user("как дела?") }]);
            Scene { talk, at: Instant::now() }
        }

        fn says(&mut self, phrase: &str) -> Vec<Do> {
            self.talk.heard(&Mic::Phrase(phrase.into()), true, self.at)
        }

        /// What the talk said in `out` is heard to its end.
        fn hear_out(&mut self, out: &[Do]) {
            for d in out {
                if let Do::Speak { ticket, .. } = d {
                    self.heard_whole(*ticket);
                }
            }
        }

        fn heard_whole(&mut self, ticket: u64) {
            self.talk.spoke(ticket, &Spoke::Started, self.at);
            self.at += Duration::from_secs(5);
            self.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), self.at);
            self.at += Duration::from_secs(3);
        }
    }

    fn asks(task: u64, token: &str, title: &str) -> TaskRead {
        TaskRead { task, approval: token.into(), question: ASKS.into(), title: title.into(), ..Default::default() }
    }

    fn reading(out: &[Do]) -> u64 {
        match out {
            [.., Do::Speak { ticket, text, more: false }] if text == ASKS => *ticket,
            other => panic!("the question is not read: {other:?}"),
        }
    }

    fn sent(out: &[Do]) -> bool {
        out.iter().any(|d| matches!(d, Do::Send(_)))
    }

    fn answer(out: &[Do]) -> Option<(u64, String, Decision)> {
        out.iter().find_map(|d| match d {
            Do::AnswerTask { task, approval, decision, .. } => Some((*task, approval.clone(), *decision)),
            _ => None,
        })
    }

    #[test]
    fn named_after_its_question_was_read_whole_one_phrase_answers_it() {
        let mut s = Scene::new();
        let cards = [asks(594, "asks:1", "Автономность Диспетчера: починка зависаний")];
        let ticket = reading(&s.talk.task_cards(&cards, true));
        s.heard_whole(ticket);
        // Something else a while later: the question stays read.
        s.at += super::super::consent::WINDOW;
        assert!(sent(&s.says("А что с CI?")));
        let out = s.says("Ответь «да» задаче 594.");
        assert_eq!(answer(&out), Some((594, "asks:1".into(), Decision::Allow)), "{out:?}");
        assert!(!sent(&out), "the dispatcher does not get it");
        assert!(answer(&s.says("Ответь да задаче 594")).is_none(), "once");
    }

    #[test]
    fn on_autopilot_a_named_question_is_read_first_and_the_next_yes_answers() {
        let mut s = Scene::new();
        let cards = [asks(594, "asks:1", "Автономность Диспетчера")];
        assert!(s.talk.task_cards(&cards, false).is_empty(), "on autopilot nothing is read by itself");
        let out = s.says("Ответь да задаче автономность диспетчера");
        assert!(answer(&out).is_none() && !sent(&out), "not read in this talk: read first {out:?}");
        s.heard_whole(reading(&out));
        assert_eq!(answer(&s.says("Да.")), Some((594, "asks:1".into(), Decision::Allow)));
    }

    #[test]
    fn a_question_asked_again_since_its_reading_is_read_again() {
        let mut s = Scene::new();
        let ticket = reading(&s.talk.task_cards(&[asks(594, "asks:1", "Сборка")], true));
        s.heard_whole(ticket);
        // The task asked again: another token.
        s.talk.task_cards(&[asks(594, "asks:2", "Сборка")], false);
        let out = s.says("Ответь да задаче 594");
        assert!(answer(&out).is_none(), "the yes was to the question before: {out:?}");
        s.heard_whole(reading(&out));
        assert_eq!(answer(&s.says("Ответь да задаче 594")), Some((594, "asks:2".into(), Decision::Allow)));
    }

    #[test]
    fn words_that_fit_several_ask_which_and_a_yes_with_more_is_not_passed_on() {
        let mut s = Scene::new();
        let cards = [asks(594, "asks:1", "Автономность Диспетчера"), asks(597, "asks:3", "Автономность модели")];
        let ticket = reading(&s.talk.task_cards(&cards, true));
        s.heard_whole(ticket);
        let out = s.says("Ответь да задаче автономность");
        assert!(answer(&out).is_none() && !sent(&out));
        assert!(out.iter().any(|d| matches!(d, Do::Speak { text, .. } if text.contains("594") && text.contains("597"))), "{out:?}");
        s.hear_out(&out);
        let out = s.says("Ответь задаче 594: да, только потом");
        assert!(answer(&out).is_none() && !sent(&out), "{out:?}");
        s.hear_out(&out);
        let out = s.says("Ответь задаче 594: нет");
        assert_eq!(answer(&out), Some((594, "asks:1".into(), Decision::Deny)), "{out:?}");
        assert!(sent(&s.says("Ответь да задаче 12")), "no such task waits: the dispatcher hears it");
    }

    #[test]
    fn a_waiting_task_whose_question_is_not_read_aloud_is_told_so_not_passed_on() {
        let mut s = Scene::new();
        s.talk.task_cards(&[], true);
        s.talk.tasks_waiting(vec![(12, "Сборка".into())]);
        let out = s.says("Ответь да задаче 12");
        assert!(answer(&out).is_none() && !sent(&out), "{out:?}");
        assert!(out.iter().any(|d| matches!(d, Do::Speak { text, .. } if text.contains("Сборка"))), "{out:?}");
    }

    #[test]
    fn a_servers_own_question_is_never_answered_by_naming_the_task() {
        let mut s = Scene::new();
        let card = TaskRead { personal: true, ..asks(594, "elicit-1", "Сборка") };
        let ticket = reading(&s.talk.task_cards(&[card], true));
        s.heard_whole(ticket);
        let out = s.says("Ответь да задаче 594");
        assert!(answer(&out).is_none(), "read again, its plain yes answers it: {out:?}");
    }
}
