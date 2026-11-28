// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A dispatcher's task's card read aloud in a voice talk with that
//! dispatcher, off «Автопилот» (#1782). The dispatcher may not answer its
//! tasks' cards then (`nova-agentd`'s `hub/users_answer`), and in a talk
//! the user may not be looking at the window: the conversation reads the
//! card itself — which task, what it asks, its options — and the user's
//! next phrase answers that very card, as a server's own question is
//! answered ([`super::consent`]): the same reading, the same rules.
//!
//! - A permission takes a plain yes ([`nova_agent::consent::said`]); a
//!   question with options takes only an option's label
//!   ([`nova_agent::consent::option`]); a no refuses either.
//! - A «да» begun over the reading does not count: it has the card read
//!   again.
//! - The answer goes by the user's door to the task, named by its id and
//!   the card's ([`Do::AnswerTask`]); the service judges the words again
//!   and keeps them in the task's journal (`hub/voiced_task`).
//!
//! The window tells which cards may be read ([`TaskRead`]): on autopilot
//! there are none. One card is asked aloud at a time; each card is taken
//! once, so a card the user talked past is the window's, not read again
//! and again. A card answered by the click, or no longer waiting, is
//! forgotten when the window says so.

use super::{consent::Asked, Do, Talk};

/// The task a card read aloud belongs to.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Task {
    pub(super) id: u64,
    /// The labels a question's answer is said by; empty: a yes or a no.
    pub(super) options: Vec<String>,
}

/// A card of a dispatcher's task that may be read aloud now, or its
/// question in words (`approval` is then its token, #605).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TaskRead {
    pub task: u64,
    pub approval: String,
    /// What is read: which task, what it asks, its options.
    pub question: String,
    pub options: Vec<String>,
    /// The task's title, as words that name it are matched to it
    /// ([`nova_agent::addressed::names`]).
    pub title: String,
    /// A server's own question of the task's (an MCP server asks the person): its
    /// answer is a yes to the card read whole, never words that name the task.
    pub personal: bool,
}

impl Talk {
    /// The cards of the talked-to dispatcher's tasks that may be read aloud
    /// now, in order: a task's card read before and no longer among them is
    /// forgotten; the first not taken yet is read when no other question
    /// is asked aloud — when `announce` (off autopilot; on it the
    /// dispatcher decides, and a card is read when the user names its task,
    /// [`super::addressed`]).
    pub fn task_cards(&mut self, cards: &[TaskRead], announce: bool) -> Vec<Do> {
        let mut out = Vec::new();
        if !self.on() {
            return out;
        }
        self.voiced.listed(cards);
        let gone = self.asked.as_ref().and_then(|a| a.task.as_ref().map(|t| (t.id, a.approval()))).is_some_and(|(id, approval)| {
            !cards.iter().any(|c| c.task == id && c.approval == approval)
        });
        if gone {
            tracing::info!("talk: the task's card read aloud waits no more");
            self.asked = None;
        }
        self.task_given.retain(|(id, approval)| cards.iter().any(|c| c.task == *id && c.approval == *approval));
        if self.asked.is_none() && announce {
            if let Some(c) = cards.iter().find(|c| !self.task_given.contains(&(c.task, c.approval.clone()))) {
                tracing::info!(task = c.task, approval = %c.approval, "talk: a task's card is read aloud");
                self.task_given.insert((c.task, c.approval.clone()));
                self.asked = Some(Asked::task(Task { id: c.task, options: c.options.clone() }, &c.approval, &c.question));
            }
        }
        if self.may_announce() {
            self.read_unread(&mut out);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Heard as Mic, SpeechEnd, Spoke};
    use super::*;
    use crate::{Entry, Event, Item};
    use nova_agent::Decision;
    use std::time::{Duration, Instant};

    const ASKS: &str = "Задача «Сборка» просит разрешения: $ cargo test. Разрешить?";

    struct Scene {
        talk: Talk,
        at: Instant,
    }

    impl Scene {
        fn new() -> Self {
            let mut talk = Talk::default();
            talk.toggle(0);
            // The dispatcher's journal, followed from the talk's start.
            talk.observe(Some(7), &[Entry { seq: 1, at: 1, item: Item::user("как дела?") }]);
            Scene { talk, at: Instant::now() }
        }

        fn says(&mut self, phrase: &str) -> Vec<Do> {
            self.talk.heard(&Mic::Phrase(phrase.into()), true, self.at)
        }

        fn heard_whole(&mut self, ticket: u64) {
            self.talk.spoke(ticket, &Spoke::Started, self.at);
            self.at += Duration::from_secs(5);
            self.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), self.at);
            self.at += Duration::from_secs(3);
        }
    }

    fn card(approval: &str, question: &str, options: &[&str]) -> TaskRead {
        TaskRead { task: 9, approval: approval.into(), question: question.into(), options: options.iter().map(|o| o.to_string()).collect(), title: "Сборка".into(), personal: false }
    }

    fn reading(out: &[Do], question: &str) -> u64 {
        match out {
            [.., Do::Speak { ticket, text, more: false }] if text == question => *ticket,
            other => panic!("the card is not read: {other:?}"),
        }
    }

    fn answered(approval: &str, decision: Decision, heard: &str) -> Vec<Do> {
        vec![Do::AnswerTask { task: 9, approval: approval.into(), decision, heard: heard.into() }]
    }

    #[test]
    fn a_yes_after_the_whole_card_answers_that_task_once() {
        let mut s = Scene::new();
        let cards = [card("a1", ASKS, &[])];
        let ticket = reading(&s.talk.task_cards(&cards, true), ASKS);
        assert!(s.talk.task_cards(&cards, true).is_empty(), "read once");
        s.heard_whole(ticket);
        assert_eq!(s.says("Да, разрешаю."), answered("a1", Decision::Allow, "Да, разрешаю."));
        assert_eq!(s.says("Да.").last(), Some(&Do::Send("Да.".into())), "nothing is left to answer: the dispatcher hears it");
        assert!(s.talk.task_cards(&cards, true).is_empty(), "a card taken is not read again");
    }

    #[test]
    fn a_yes_begun_over_the_reading_does_not_count() {
        let mut s = Scene::new();
        let ticket = reading(&s.talk.task_cards(&[card("a1", ASKS, &[])], true), ASKS);
        s.talk.spoke(ticket, &Spoke::Started, s.at);
        s.at += Duration::from_secs(5);
        assert!(s.talk.heard(&Mic::Voice(true), true, s.at).is_empty());
        s.at += Duration::from_millis(500);
        s.talk.spoke(ticket, &Spoke::Ended(SpeechEnd::Done), s.at);
        s.at += Duration::from_millis(500);
        let out = s.says("Да.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerTask { .. } | Do::Send(_))), "begun over the card: {out:?}");
        s.heard_whole(reading(&out, ASKS));
        assert_eq!(s.says("Да."), answered("a1", Decision::Allow, "Да."), "begun after the card read again, it answers");
    }

    #[test]
    fn a_question_takes_an_options_label_not_a_yes() {
        let mut s = Scene::new();
        let q = "Задача «Макет» спрашивает: как делаем? Варианты: Как в макете; Проще.";
        let ticket = reading(&s.talk.task_cards(&[card("q1", q, &["Как в макете", "Проще"])], true), q);
        s.heard_whole(ticket);
        let out = s.says("Да.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerTask { .. })), "a yes chooses no option: {out:?}");
        assert_eq!(s.says("Давай проще."), answered("q1", Decision::Allow, "Давай проще."));
    }

    #[test]
    fn the_dispatchers_turn_ending_does_not_forget_a_tasks_card_but_its_answer_by_click_does() {
        let mut s = Scene::new();
        let cards = [card("a1", ASKS, &[]), card("a2", "Задача «Сборка» просит разрешения: $ git push. Разрешить?", &[])];
        let ticket = reading(&s.talk.task_cards(&cards, true), ASKS);
        s.heard_whole(ticket);
        let log = [Entry { seq: 5, at: 1, item: Item::Agent { event: Event::TurnFinished { ok: true, error: None } } }];
        s.talk.observe(Some(7), &log);
        assert_eq!(s.says("Нет."), answered("a1", Decision::Deny, "Нет."), "the dispatcher's journal is not the task's");
        // The next card is read once the first is gone from the window's.
        let next = s.talk.task_cards(&cards[1..], true);
        assert!(matches!(&next[..], [.., Do::Speak { text, .. }] if text.contains("git push")), "{next:?}");
        assert!(s.talk.task_cards(&[], true).is_empty(), "answered by the click: forgotten");
        let out = s.says("Да.");
        assert!(!out.iter().any(|d| matches!(d, Do::AnswerTask { .. })), "nothing waits to be answered aloud: {out:?}");
    }
}
