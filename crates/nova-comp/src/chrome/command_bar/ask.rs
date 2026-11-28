// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! «Спросить Nova» in the command bar (docs/shell/command-bar.md): once something is
//! typed, the last row asks Nova about it (Tab goes there); Enter on it
//! sends the question to `nova-agentd` ([`super::nova`]) and the bar shows
//! her answer as it streams in ([`super::answer`]). While she answers, Enter
//! opens the conversation in Помощник — or, while she waits for a
//! permission, gives or refuses it: the keyboard starts on «Отклонить», so
//! an Enter meant for Помощник never gives it (← → Tab choose). A question
//! with options shows them instead ([`super::question`]): ↑ ↓ ← → Tab
//! move, Enter or the option's number answers. Esc closes the bar and the
//! conversation goes on in the service.

use crate::frame::clock::Redraw;
use super::{answer::Answer, nova, question::{Done, Questioning}, NovaState};
use nova_agent::{Autonomy, Decision};
use nova_shell_ui::{AnswerStep, AnswerView, CommandFace, CommandRow, NovaAction};
use smithay::reexports::calloop::channel;

/// A question asked from the bar, and what the bar draws of the answer.
pub struct Asked {
    /// Its number: what the link hears about another question is stale.
    ask: u64,
    answer: Answer,
    steps: Vec<AnswerStep>,
    approval: Option<String>,
    /// The permission's button the keyboard is on: 0 «Разрешить», 1 «Отклонить».
    focus: usize,
    /// The permission is a question with options.
    question: Option<Questioning>,
}

/// Where the keyboard starts on a permission: «Отклонить».
const DENY: usize = 1;
const ALLOW: usize = 0;

impl Asked {
    pub fn view(&self) -> AnswerView<'_> {
        let command = self.answer.approval.as_ref().is_some_and(|a| matches!(a.tool, nova_agent::Tool::Command { .. }));
        AnswerView { text: &self.answer.text, steps: &self.steps, approval: self.approval.as_deref(), command, focus: self.focus, phase: self.answer.phase_view(), question: self.question.as_ref().map(Questioning::view) }
    }

    /// For the control socket: the reply, how it goes, the permission, the session.
    pub fn info(&self) -> nova_ipc::CommandAnswerInfo {
        let phase = match self.answer.phase_view() {
            nova_shell_ui::AnswerPhase::Asking => "asking".to_owned(),
            nova_shell_ui::AnswerPhase::Working => "working".to_owned(),
            nova_shell_ui::AnswerPhase::Done => "done".to_owned(),
            nova_shell_ui::AnswerPhase::Failed(why) => format!("failed: {why}"),
        };
        nova_ipc::CommandAnswerInfo { text: self.answer.text.clone(), phase, approval: self.question.as_ref().map(Questioning::line).or_else(|| self.approval.clone()), session: self.answer.session }
    }

    fn refresh(&mut self) {
        self.steps = self.answer.steps_view();
        let line = self.answer.approval_line();
        if line != self.approval {
            self.focus = DENY;
        }
        self.approval = line;
        let waits = self.answer.approval.as_ref();
        if waits.map(|a| &a.id) != self.question.as_ref().map(|q| &q.approval) {
            self.question = waits.and_then(Questioning::of);
        }
    }
}

/// The row that asks Nova about `query`.
pub fn nova_row(query: &str) -> CommandRow {
    CommandRow { title: format!("Спросить Nova «{query}»"), tag: String::new(), face: CommandFace::Nova }
}

/// A key of the bar while Nova answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerKey {
    Enter,
    Escape,
    /// ← and →: «Отклонить» and «Разрешить», as they stand.
    Left,
    Right,
    /// Tab: the other one.
    Switch,
    /// ↑ and ↓: the option before and after, in a question.
    Up,
    Down,
    /// A digit: that option of a question, from 1.
    Digit(usize),
}

impl NovaState {
    /// Where what Nova's link hears comes in, made once.
    fn heard_sender(&mut self) -> Option<channel::Sender<nova::Heard>> {
        if let Some(sender) = &self.shell.command().heard {
            return Some(sender.clone());
        }
        let (sender, heard) = channel::channel();
        let inserted = self.loop_handle.insert_source(heard, |event, _, state| {
            if let channel::Event::Msg(heard) = event {
                state.nova_heard(heard);
            }
        });
        if let Err(err) = inserted {
            tracing::warn!(error = %err.error, "the command bar cannot hear Nova");
            return None;
        }
        self.shell.command_mut().heard = Some(sender.clone());
        Some(sender)
    }

    /// What a new chat runs on, from Settings → Помощник, in the home folder.
    fn bar_chat(&self) -> nova::Chat {
        let provider = self.assistant_provider();
        let model = self.settings.role_models().chats.get(provider).map(String::from);
        let autonomy = if self.settings.autonomy() == 1 { Autonomy::Auto } else { Autonomy::Ask };
        let cwd = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        nova::Chat { provider, model, autonomy, cwd }
    }

    /// Enter on the Nova row: the question goes to Nova, the bar shows her answer.
    pub(super) fn ask_nova(&mut self) {
        let Some(question) = self.shell.command().open.as_ref().map(|o| o.field.text().trim().to_owned()).filter(|q| !q.is_empty()) else { return };
        let chat = self.bar_chat();
        let heard = self.heard_sender();
        let bar = self.shell.command_mut();
        bar.asks += 1;
        let ask = bar.asks;
        if let Some(open) = bar.open.as_mut() {
            open.asked = Some(Asked { ask, answer: Answer::new(&question), steps: Vec::new(), approval: None, focus: DENY, question: None });
            open.live.resized();
        }
        match heard {
            Some(heard) => nova::ask(ask, question, chat, heard),
            None => self.nova_heard(nova::Heard { ask, what: nova::What::Failed("нет связи с циклом событий".into()) }),
        }
        self.frame.redraw(Redraw::CommandBar);
    }

    /// Nova's link heard something about question `heard.ask`.
    fn nova_heard(&mut self, heard: nova::Heard) {
        let Some(open) = self.shell.command_mut().open.as_mut().filter(|o| o.asked.as_ref().is_some_and(|a| a.ask == heard.ask)) else { return };
        // The answer grows: the shape follows from where it was drawn.
        open.live.resized();
        let Some(asked) = open.asked.as_mut() else { return };
        match heard.what {
            nova::What::Session(id) => asked.answer.session = Some(id),
            nova::What::Entry(entry) => asked.answer.take(&entry),
            nova::What::Failed(why) => asked.answer.phase = super::answer::Phase::Failed(why),
        }
        asked.refresh();
        self.frame.redraw(Redraw::CommandBar);
    }

    /// Nova is answering: is the bar showing it?
    pub(super) fn nova_answering(&self) -> bool {
        self.shell.command().open.as_ref().is_some_and(|o| o.asked.is_some())
    }

    /// A key while Nova answers.
    pub(super) fn answer_key(&mut self, key: AnswerKey) {
        let Some(asked) = self.shell.command_mut().open.as_mut().and_then(|o| o.asked.as_mut()) else { return };
        if let (Some(q), false) = (asked.question.as_mut(), key == AnswerKey::Escape) {
            let done = match key {
                AnswerKey::Up | AnswerKey::Left => {
                    q.step(-1);
                    Done::Not
                }
                AnswerKey::Down | AnswerKey::Right | AnswerKey::Switch => {
                    q.step(1);
                    Done::Not
                }
                AnswerKey::Digit(n) => q.pick(n.wrapping_sub(1)),
                _ => q.press(),
            };
            return self.question_done(done);
        }
        match key {
            AnswerKey::Escape => self.close_command_bar(),
            AnswerKey::Up | AnswerKey::Down | AnswerKey::Digit(_) => {}
            AnswerKey::Left | AnswerKey::Right | AnswerKey::Switch if asked.approval.is_some() => {
                asked.focus = match key {
                    AnswerKey::Left => DENY,
                    AnswerKey::Right => ALLOW,
                    _ => 1 - asked.focus.min(1),
                };
                self.frame.redraw(Redraw::CommandBar);
            }
            AnswerKey::Left | AnswerKey::Right | AnswerKey::Switch => {}
            AnswerKey::Enter if asked.approval.is_some() => {
                let action = if asked.focus == ALLOW { NovaAction::Allow } else { NovaAction::Deny };
                self.nova_action(action);
            }
            AnswerKey::Enter => self.nova_action(NovaAction::Open),
        }
    }

    /// A button of the answer, or the key that presses it.
    pub(super) fn nova_action(&mut self, action: NovaAction) {
        let Some(asked) = self.shell.command_mut().open.as_mut().and_then(|o| o.asked.as_mut()) else { return };
        match action {
            NovaAction::Pick(i) => {
                let done = asked.question.as_mut().map_or(Done::Not, |q| q.pick(i));
                self.question_done(done);
            }
            NovaAction::Reply => {
                let done = asked.question.as_mut().map_or(Done::Not, Questioning::reply);
                self.question_done(done);
            }
            // A question is answered with its options, not «Разрешить».
            NovaAction::Allow if asked.question.is_some() => {}
            NovaAction::Allow | NovaAction::Deny => {
                let (Some(session), Some(approval)) = (asked.answer.session, asked.answer.approval.take()) else { return };
                let decision = if action == NovaAction::Allow { Decision::Allow } else { Decision::Deny };
                nova::answer(session, approval.id, decision);
                asked.refresh();
                self.frame.redraw(Redraw::CommandBar);
            }
            NovaAction::Open => {
                // The conversation in the window; before there is one, the question asked there.
                let args = match asked.answer.session {
                    Some(id) => vec!["--session".to_owned(), id.to_string()],
                    None => vec!["--ask".to_owned(), asked.answer.question.clone()],
                };
                self.launch_command_bar();
                self.open_brain(&args);
            }
        }
    }

    /// What a press on Nova's question did: the answers go to her, or her
    /// question is refused; either way it waits no more.
    fn question_done(&mut self, done: Done) {
        let Some(open) = self.shell.command_mut().open.as_mut() else { return };
        // A question answered gives way to the next, or to her reply.
        open.live.resized();
        let Some(asked) = open.asked.as_mut() else { return };
        let session = asked.answer.session;
        match done {
            Done::Not => {}
            Done::Deny => {
                if let (Some(id), Some(a)) = (session, asked.answer.approval.take()) {
                    nova::answer(id, a.id, Decision::Deny);
                }
            }
            Done::Answers(answers) => {
                if let (Some(id), Some(a)) = (session, asked.answer.approval.take()) {
                    nova::reply(id, a.id, answers);
                }
            }
        }
        asked.refresh();
        self.frame.redraw(Redraw::CommandBar);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{
        wire::{Entry, Item},
        Approval, Event, Tool,
    };

    fn asked() -> Asked {
        Asked { ask: 1, answer: Answer::new("поставь docker"), steps: Vec::new(), approval: None, focus: DENY, question: None }
    }

    fn take(a: &mut Asked, event: Event) {
        a.answer.take(&Entry { seq: 1, at: 0, item: Item::Agent { event } });
        a.refresh();
    }

    #[test]
    fn the_row_asks_about_what_was_typed() {
        let row = nova_row("тер");
        assert_eq!((row.title.as_str(), row.face), ("Спросить Nova «тер»", CommandFace::Nova));
    }

    #[test]
    fn the_view_follows_the_answer_and_its_permission() {
        let mut a = asked();
        assert_eq!(a.info().phase, "asking");
        take(&mut a, Event::Text { id: "m".into(), delta: "Поставлю docker.io.".into() });
        let tool = Tool::Command { command: "sudo apt install -y docker.io".into(), cwd: None };
        a.focus = ALLOW;
        take(&mut a, Event::Approval(Approval { id: "a1".into(), tool, reason: None }));
        let v = a.view();
        assert_eq!((v.text, v.approval, v.command, v.focus), ("Поставлю docker.io.", Some("sudo apt install -y docker.io"), true, DENY), "a new permission: the keyboard on «Отклонить»");
        assert_eq!(a.info().approval.as_deref(), Some("sudo apt install -y docker.io"));
        a.answer.approval = None;
        a.refresh();
        assert_eq!(a.view().approval, None);
        take(&mut a, Event::TurnFinished { ok: false, error: Some("лимит".into()) });
        assert_eq!(a.info().phase, "failed: лимит");
    }

    #[test]
    fn a_question_shows_its_options_in_the_permission_s_place() {
        let mut a = asked();
        let input = serde_json::json!({"questions": [{"question": "Какой формат?", "options": [{"label": "PDF"}, {"label": "PNG"}]}]});
        take(&mut a, Event::Approval(Approval { id: "q1".into(), tool: Tool::Other { name: nova_agent::QUESTION_TOOL.into(), input }, reason: None }));
        let q = a.view().question.expect("the question");
        assert_eq!((q.text, q.options.len()), ("Какой формат?", 2));
        assert_eq!(a.info().approval.as_deref(), Some("Какой формат? (PDF / PNG)"));
        a.question.as_mut().unwrap().step(1);
        a.refresh();
        assert_eq!(a.view().question.unwrap().focus, nova_shell_ui::AskFocus::Option(1), "the same question keeps its place");
        a.answer.approval = None;
        a.refresh();
        assert!(a.view().question.is_none(), "answered: it waits no more");
        take(&mut a, Event::Approval(Approval { id: "a2".into(), tool: Tool::Command { command: "ls".into(), cwd: None }, reason: None }));
        assert!(a.view().question.is_none() && a.view().approval == Some("ls"), "a permission is no question");
    }
}
