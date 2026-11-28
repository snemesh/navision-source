// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent's questions with options ([`nova_agent::question`]): they come
//! as an approval, and are answered with the options chosen, not
//! «Разрешить».
//!
//! One question with one choice is answered by its option's click. Several
//! questions, or one where several options may be chosen, gather the clicks
//! here until «Ответить». The user's own words go as the answer when the
//! draft is sent while a question waits: one line per question.

use crate::io::Req;
use crate::BrainApp;
pub use nova_agent::question::{questions, Choice, Question};
use nova_agent::{question, wire::Item, Approval, Event};
use std::collections::HashMap;

/// The window's side of the questions it shows.
#[derive(Default)]
pub struct Asking {
    /// Options chosen so far, per approval: one list per question.
    picks: HashMap<String, Vec<Vec<String>>>,
    /// Answers given here, shown on the card after.
    given: HashMap<String, Vec<String>>,
}

impl BrainApp {
    /// The question waiting for an answer, the earliest asked, and its questions.
    pub fn asking(&self) -> Option<(&Approval, Vec<Question>)> {
        let a = self.waiting()?;
        let qs = question::questions(&a.tool);
        (!qs.is_empty()).then_some((a, qs))
    }

    /// A click on option `label` of question `at` of approval `approval`.
    /// The only question with one choice is answered by it at once.
    pub fn pick(&mut self, approval: &str, at: usize, label: &str) {
        let Some(qs) = self.questions_of(approval) else { return };
        let Some(q) = qs.get(at) else { return };
        if qs.len() == 1 && !q.multi {
            return self.reply(approval, vec![label.to_string()]);
        }
        let picks = self.asking.picks.entry(approval.to_string()).or_insert_with(|| vec![Vec::new(); qs.len()]);
        let chosen = &mut picks[at];
        match chosen.iter().position(|c| c == label) {
            Some(i) => drop(chosen.remove(i)),
            None if q.multi => chosen.push(label.to_string()),
            None => *chosen = vec![label.to_string()],
        }
    }

    /// Whether option `label` of question `at` is chosen.
    pub fn picked(&self, approval: &str, at: usize, label: &str) -> bool {
        self.asking.picks.get(approval).and_then(|p| p.get(at)).is_some_and(|c| c.iter().any(|l| l == label))
    }

    /// «Ответить»: the options chosen, when every question has one.
    pub fn reply_picked(&mut self, approval: &str) {
        let Some(picks) = self.asking.picks.get(approval) else { return };
        if picks.iter().any(Vec::is_empty) {
            return;
        }
        let answers = picks.iter().map(|c| c.join(", ")).collect();
        self.reply(approval, answers);
    }

    /// Whether «Ответить» has what it needs.
    pub fn can_reply(&self, approval: &str) -> bool {
        self.asking.picks.get(approval).is_some_and(|p| !p.is_empty() && p.iter().all(|c| !c.is_empty()))
    }

    /// Answer the question `approval` with `answers`, one per question.
    pub fn reply(&mut self, approval: &str, answers: Vec<String>) {
        let Some(id) = self.current else { return };
        if self.pending.remove(approval) {
            self.note_answered(approval);
            self.asking.picks.remove(approval);
            self.asking.given.insert(approval.to_string(), answers.clone());
            self.ask(Req::Reply { id, approval: approval.into(), answers });
        }
    }

    /// The answers given here to `approval`.
    pub fn given(&self, approval: &str) -> Option<&[String]> {
        self.asking.given.get(approval).map(Vec::as_slice)
    }

    /// The draft sent while a question waits is the user's own answer: its
    /// lines, one per question. True when it was taken so.
    pub(crate) fn reply_with_draft(&mut self) -> bool {
        if self.composer.draft.is_blank() || !self.composer.attachments.is_empty() {
            return false;
        }
        let Some((a, _)) = self.asking() else { return false };
        let id = a.id.clone();
        let text = self.composer.draft.take();
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let asked = self.questions_of(&id).map_or(1, |q| q.len().max(1));
        self.reply(&id, by_question(&lines, asked));
        true
    }

    fn questions_of(&self, approval: &str) -> Option<Vec<Question>> {
        self.transcript.iter().find_map(|e| match &e.item {
            Item::Agent { event: Event::Approval(a) } if a.id == approval && self.pending.contains(&a.id) => Some(question::questions(&a.tool)),
            _ => None,
        })
    }
}

/// The draft's `lines` as the answers of `asked` questions, one a line: the
/// lines past the last question belong to its answer, not dropped (the CLI
/// takes as many answers as it asked).
fn by_question(lines: &[&str], asked: usize) -> Vec<String> {
    let mut answers: Vec<String> = lines.iter().take(asked.saturating_sub(1)).map(|l| l.to_string()).collect();
    let rest = lines.iter().skip(answers.len()).copied().collect::<Vec<_>>().join("\n");
    if !rest.is_empty() {
        answers.push(rest);
    }
    answers
}

#[cfg(test)]
mod tests {
    use crate::tests::app;
    use nova_agent::{wire::{Entry, Item}, Approval, Event, Tool, QUESTION_TOOL};
    use serde_json::json;

    fn asked(a: &mut crate::BrainApp, id: &str, input: serde_json::Value) {
        a.transcript.push(Entry { seq: 1, at: 0, item: Item::Agent { event: Event::Approval(Approval { id: id.into(), tool: Tool::Other { name: QUESTION_TOOL.into(), input }, reason: None }) } });
        a.pending.insert(id.into());
    }

    #[test]
    fn one_question_is_answered_by_its_option() {
        let mut a = app();
        asked(&mut a, "q1", json!({"questions": [{"question": "Какой формат?", "options": [{"label": "PDF"}, {"label": "PNG"}]}]}));
        assert_eq!(a.asking().map(|(ap, qs)| (ap.id.clone(), qs.len())), Some(("q1".into(), 1)));
        a.pick("q1", 0, "PNG");
        assert!(!a.pending.contains("q1"));
        assert_eq!(a.given("q1"), Some(&["PNG".to_string()][..]));
        assert!(a.asking().is_none());
    }

    #[test]
    fn several_questions_gather_their_options_until_reply() {
        let mut a = app();
        asked(&mut a, "q2", json!({"questions": [
            {"question": "Формат?", "options": ["PDF", "PNG"]},
            {"question": "Куда?", "options": ["Стол", "Загрузки"], "multiSelect": true}
        ]}));
        a.pick("q2", 0, "PDF");
        a.pick("q2", 0, "PNG");
        assert!(a.picked("q2", 0, "PNG") && !a.picked("q2", 0, "PDF"), "one choice replaces the other");
        assert!(!a.can_reply("q2"));
        a.reply_picked("q2");
        assert!(a.pending.contains("q2"), "not before every question has an answer");
        a.pick("q2", 1, "Стол");
        a.pick("q2", 1, "Загрузки");
        assert!(a.can_reply("q2"));
        a.reply_picked("q2");
        assert_eq!(a.given("q2"), Some(&["PNG".to_string(), "Стол, Загрузки".to_string()][..]));
    }

    #[test]
    fn the_draft_sent_while_a_question_waits_is_its_answer() {
        let mut a = app();
        asked(&mut a, "q3", json!({"questions": [{"question": "Как назвать?", "options": ["отчёт"]}]}));
        a.composer.draft.paste("годовой отчёт");
        a.send();
        assert_eq!(a.given("q3"), Some(&["годовой отчёт".to_string()][..]));
        assert!(a.composer.draft.is_blank());
    }

    #[test]
    fn enter_does_not_allow_a_question_without_its_answer() {
        let mut a = app();
        asked(&mut a, "q4", json!({"questions": [{"question": "Формат?", "options": ["PDF"]}]}));
        let layout = crate::Lines::plain("");
        a.key(crate::Key::Enter, crate::Mods::default(), &layout);
        assert!(a.pending.contains("q4"), "⏎ over a blank draft");
        a.key(crate::Key::Escape, crate::Mods::default(), &layout);
        assert!(!a.pending.contains("q4"), "Esc declines it as any approval");
    }

    /// Ревью-2: ответ своими словами в несколько строк на один вопрос
    /// доходит до агента целиком, а не одной первой строкой.
    #[test]
    fn review2_a_multi_line_answer_to_one_question_reaches_the_agent_whole() {
        let mut a = app();
        let input = json!({"questions": [{"question": "Как назвать?", "options": ["отчёт"]}]});
        asked(&mut a, "q5", input.clone());
        a.composer.draft.paste("Отчёт за год\nс разбивкой по месяцам");
        a.send();
        let given = a.given("q5").expect("answered").to_vec();
        let sent = nova_agent::question::answered(&input, &given);
        let answer = sent["answers"]["Как назвать?"].as_str().unwrap_or_default().to_string();
        assert!(answer.contains("по месяцам"), "the agent gets only {answer:?}");
    }
}
