// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A question with options Nova asks in the command bar
//! ([`nova_agent::question`]): which question is shown, the options chosen
//! so far, where the keyboard is, and the answers once every question has
//! one. Pure: [`super::ask`] sends the answers ([`super::nova::reply`]).
//!
//! One choice answers its question at once; where several may be chosen,
//! they gather until «Ответить». Several questions come one after another,
//! and the answers go together after the last, as the agent takes them.

use nova_agent::{question, Approval};
use nova_shell_ui::{AskFocus, AskOption, AskView};

/// What a press on the question did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Done {
    /// Nothing to send yet.
    Not,
    /// Every question has its answer: one per question, in order.
    Answers(Vec<String>),
    /// «Отклонить»: the agent is told no.
    Deny,
}

/// The question Nova waits for an answer to.
#[derive(Debug, Clone, PartialEq)]
pub struct Questioning {
    /// The approval it came as.
    pub approval: String,
    questions: Vec<question::Question>,
    /// The question shown.
    at: usize,
    /// The options chosen, per question.
    picks: Vec<Vec<String>>,
    focus: AskFocus,
    /// The shown question's options as the bar draws them.
    options: Vec<AskOption>,
}

impl Questioning {
    /// The question `approval` asks; `None` when it is no question.
    pub fn of(approval: &Approval) -> Option<Self> {
        let questions = question::questions(&approval.tool);
        if questions.is_empty() {
            return None;
        }
        let picks = vec![Vec::new(); questions.len()];
        let mut q = Self { approval: approval.id.clone(), questions, at: 0, picks, focus: AskFocus::Option(0), options: Vec::new() };
        q.show();
        Some(q)
    }

    pub fn view(&self) -> AskView<'_> {
        let q = &self.questions[self.at];
        AskView { header: &q.header, text: &q.text, options: &self.options, multi: q.multi, at: self.at, of: self.questions.len(), focus: self.focus }
    }

    /// The question shown, as a line for the control socket.
    pub fn line(&self) -> String {
        let q = &self.questions[self.at];
        let options: Vec<&str> = q.options.iter().map(|o| o.label.as_str()).collect();
        format!("{} ({})", q.text, options.join(" / "))
    }

    fn show(&mut self) {
        let q = &self.questions[self.at];
        let picked = &self.picks[self.at];
        self.options = q.options.iter().map(|o| AskOption { label: o.label.clone(), description: o.description.clone(), picked: picked.contains(&o.label) }).collect();
    }

    /// Where the keyboard can be, in order: the options, «Ответить», «Отклонить».
    fn stops(&self) -> Vec<AskFocus> {
        let mut stops: Vec<AskFocus> = (0..self.options.len()).map(AskFocus::Option).collect();
        if self.questions[self.at].multi {
            stops.push(AskFocus::Reply);
        }
        stops.push(AskFocus::Deny);
        stops
    }

    /// The keyboard to the next stop (`by` 1) or the one before (`by` -1), round.
    pub fn step(&mut self, by: isize) {
        let stops = self.stops();
        let at = stops.iter().position(|s| *s == self.focus).unwrap_or(0) as isize;
        self.focus = stops[(at + by).rem_euclid(stops.len() as isize) as usize];
    }

    /// Enter: what the keyboard is on is pressed.
    pub fn press(&mut self) -> Done {
        match self.focus {
            AskFocus::Option(i) => self.pick(i),
            AskFocus::Reply => self.reply(),
            AskFocus::Deny => Done::Deny,
        }
    }

    /// Option `i` of the question shown: answers it, or is chosen or no
    /// longer when several may be.
    pub fn pick(&mut self, i: usize) -> Done {
        let Some(label) = self.options.get(i).map(|o| o.label.clone()) else { return Done::Not };
        self.focus = AskFocus::Option(i);
        let chosen = &mut self.picks[self.at];
        if !self.questions[self.at].multi {
            *chosen = vec![label];
            return self.next();
        }
        match chosen.iter().position(|c| *c == label) {
            Some(at) => drop(chosen.remove(at)),
            None => chosen.push(label),
        }
        self.show();
        Done::Not
    }

    /// «Ответить»: the options chosen answer the question shown, once there is one.
    pub fn reply(&mut self) -> Done {
        if self.picks[self.at].is_empty() {
            return Done::Not;
        }
        self.next()
    }

    /// The next question, or the answers after the last.
    fn next(&mut self) -> Done {
        if self.at + 1 < self.questions.len() {
            self.at += 1;
            self.focus = AskFocus::Option(0);
            self.show();
            return Done::Not;
        }
        Done::Answers(self.picks.iter().map(|p| p.join(", ")).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{Tool, QUESTION_TOOL};
    use serde_json::json;

    fn asked(questions: serde_json::Value) -> Questioning {
        let tool = Tool::Other { name: QUESTION_TOOL.into(), input: json!({ "questions": questions }) };
        Questioning::of(&Approval { id: "q1".into(), tool, reason: None }).expect("a question")
    }

    #[test]
    fn one_choice_answers_at_once() {
        let mut q = asked(json!([{"question": "Какой формат?", "header": "Формат", "options": [{"label": "PDF", "description": "для печати"}, {"label": "PNG"}]}]));
        let v = q.view();
        assert_eq!((v.text, v.header, v.options.len(), v.focus, v.of), ("Какой формат?", "Формат", 2, AskFocus::Option(0), 1));
        assert_eq!(q.line(), "Какой формат? (PDF / PNG)");
        q.step(1);
        assert_eq!(q.view().focus, AskFocus::Option(1));
        q.step(1);
        assert_eq!(q.view().focus, AskFocus::Deny, "no «Ответить» for one choice");
        q.step(1);
        assert_eq!(q.view().focus, AskFocus::Option(0), "round");
        q.step(-1);
        assert_eq!(q.press(), Done::Deny);
        assert_eq!(q.pick(1), Done::Answers(vec!["PNG".into()]));
    }

    #[test]
    fn several_choices_and_several_questions() {
        let mut q = asked(json!([
            {"question": "Куда положить?", "options": ["Рабочий стол", "Загрузки"], "multiSelect": true},
            {"question": "Какой формат?", "options": [{"label": "PDF"}, {"label": "PNG"}]}
        ]));
        assert_eq!(q.reply(), Done::Not, "nothing chosen yet");
        assert_eq!(q.pick(0), Done::Not);
        assert_eq!(q.pick(1), Done::Not);
        assert!(q.view().options.iter().all(|o| o.picked));
        assert_eq!(q.pick(0), Done::Not, "chosen no longer");
        assert!(!q.view().options[0].picked);
        q.pick(0);
        q.step(1);
        q.step(1);
        assert_eq!(q.view().focus, AskFocus::Reply);
        assert_eq!(q.press(), Done::Not, "on to the second question");
        let v = q.view();
        assert_eq!((v.text, v.at, v.of, v.focus, v.multi), ("Какой формат?", 1, 2, AskFocus::Option(0), false));
        assert_eq!(q.press(), Done::Answers(vec!["Загрузки, Рабочий стол".into(), "PDF".into()]));
    }

    #[test]
    fn a_permission_is_no_question() {
        let tool = Tool::Command { command: "ls".into(), cwd: None };
        assert!(Questioning::of(&Approval { id: "a".into(), tool, reason: None }).is_none());
    }
}
