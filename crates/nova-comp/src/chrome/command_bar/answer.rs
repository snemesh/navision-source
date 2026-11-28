// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Nova answers in the command bar, read from its session's journal:
//! the reply as it streams in, the tools it runs, the permission it waits
//! for and whether the turn is over. Pure: the link to `nova-agentd`
//! ([`super::nova`]) feeds it entries.

use nova_agent::{
    wire::{Entry, Item},
    Approval, Event, Tool,
};

/// The reply kept at most, in bytes: the bar shows its start, Помощник the rest.
const MAX_TEXT: usize = 16 * 1024;
/// Tool calls kept, the latest.
const MAX_STEPS: usize = 8;

/// Where the answer is.
#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    /// The session is being made and told the question.
    Asking,
    /// The agent works on it.
    Working,
    /// The turn is over.
    Done,
    /// It stopped, and why.
    Failed(String),
}

/// One tool call: what it does and how it ended (`None`: still running).
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    id: String,
    pub tool: Tool,
    pub ok: Option<bool>,
}

/// Nova's answer so far.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub question: String,
    /// The session in `nova-agentd`, once made.
    pub session: Option<u64>,
    pub text: String,
    pub steps: Vec<Step>,
    /// A permission the agent waits for.
    pub approval: Option<Approval>,
    pub phase: Phase,
    /// The agent's message the text ends with: the next one starts a paragraph.
    message: Option<String>,
}

impl Answer {
    pub fn new(question: &str) -> Self {
        Self { question: question.into(), session: None, text: String::new(), steps: Vec::new(), approval: None, phase: Phase::Asking, message: None }
    }

    /// Take in one entry of the session's journal.
    pub fn take(&mut self, entry: &Entry) {
        let event = match &entry.item {
            Item::Agent { event } => event,
            Item::Answered { approval, .. } => {
                if self.approval.as_ref().is_some_and(|a| a.id == *approval) {
                    self.approval = None;
                }
                return;
            }
            // «Охрана»'s warnings are the chat's (Помощник shows them), not the bar's answer.
            // The quick voice's word is spoken in a talk, not the bar's answer.
            Item::User { .. } | Item::Guard { .. } | Item::Handoff { .. } | Item::Quick { .. } | Item::Unheard { .. }
            | Item::Autopilot { .. }
            | Item::Aside { .. }
            | Item::Voice { .. }
            | Item::Voiced { .. } => return,
        };
        match event {
            Event::TurnStarted => self.phase = Phase::Working,
            Event::Text { id, delta } => {
                self.phase = Phase::Working;
                if self.message.as_ref() != Some(id) {
                    if !self.text.is_empty() && self.text.len() + 2 <= MAX_TEXT {
                        self.text.push_str("\n\n");
                    }
                    self.message = Some(id.clone());
                }
                let room = MAX_TEXT.saturating_sub(self.text.len());
                let mut cut = delta.len().min(room);
                while !delta.is_char_boundary(cut) {
                    cut -= 1;
                }
                self.text.push_str(&delta[..cut]);
            }
            Event::ToolStarted { id, tool } => {
                self.steps.push(Step { id: id.clone(), tool: tool.clone(), ok: None });
                let over = self.steps.len().saturating_sub(MAX_STEPS);
                self.steps.drain(..over);
            }
            Event::ToolFinished { id, ok, .. } => {
                if let Some(step) = self.steps.iter_mut().rev().find(|s| s.id == *id) {
                    step.ok = Some(*ok);
                }
            }
            Event::Approval(a) => self.approval = Some(a.clone()),
            Event::TurnFinished { ok: true, .. } => self.phase = Phase::Done,
            Event::TurnFinished { ok: false, error } => self.phase = Phase::Failed(error.clone().unwrap_or_else(|| "Nova остановилась".into())),
            Event::Error(message) => self.phase = Phase::Failed(message.clone()),
            Event::Exited { .. } if self.phase != Phase::Done => self.phase = Phase::Failed("Nova завершила работу".into()),
            _ => {}
        }
    }
}

impl Answer {
    /// What the bar draws of it.
    pub fn steps_view(&self) -> Vec<nova_shell_ui::AnswerStep> {
        self.steps
            .iter()
            .map(|s| nova_shell_ui::AnswerStep { icon: tool_icon(&s.tool), summary: tool_line(&s.tool), ok: s.ok })
            .collect()
    }

    pub fn phase_view(&self) -> nova_shell_ui::AnswerPhase<'_> {
        match &self.phase {
            Phase::Asking => nova_shell_ui::AnswerPhase::Asking,
            Phase::Working => nova_shell_ui::AnswerPhase::Working,
            Phase::Done => nova_shell_ui::AnswerPhase::Done,
            Phase::Failed(why) => nova_shell_ui::AnswerPhase::Failed(why),
        }
    }

    /// What the permission Nova waits for would let her do.
    pub fn approval_line(&self) -> Option<String> {
        self.approval.as_ref().map(|a| match &a.tool {
            Tool::Command { command, .. } => command.clone(),
            tool => tool.summary(),
        })
    }
}

/// What a tool worked on: its glyph says what it did.
fn tool_line(tool: &Tool) -> String {
    match tool {
        Tool::Command { command, .. } => format!("$ {command}"),
        Tool::Edit { path, .. } | Tool::Read { path } => path.clone(),
        Tool::Search { query } | Tool::Web { query } => query.clone(),
        Tool::Other { name, .. } => name.clone(),
    }
}

/// A tool's glyph in the answer.
fn tool_icon(tool: &Tool) -> nova_paint::Icon {
    use nova_paint::Icon;
    match tool {
        Tool::Command { .. } => Icon::Terminal,
        Tool::Edit { .. } => Icon::Edit,
        Tool::Read { .. } => Icon::File,
        Tool::Search { .. } => Icon::Search,
        Tool::Web { .. } => Icon::Globe,
        Tool::Other { .. } => Icon::Spark,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::wire::Item;

    fn agent(seq: u64, event: Event) -> Entry {
        Entry { seq, at: 0, item: Item::Agent { event } }
    }

    #[test]
    fn the_reply_streams_in_and_the_turn_ends() {
        let mut a = Answer::new("Сколько места?");
        assert_eq!(a.phase, Phase::Asking);
        a.take(&Entry { seq: 1, at: 0, item: Item::user("Сколько места?") });
        a.take(&agent(2, Event::TurnStarted));
        assert_eq!(a.phase, Phase::Working);
        a.take(&agent(3, Event::Text { id: "m".into(), delta: "Свободно ".into() }));
        a.take(&agent(4, Event::Text { id: "m".into(), delta: "214 ГБ.".into() }));
        assert_eq!(a.text, "Свободно 214 ГБ.");
        a.take(&agent(5, Event::Text { id: "n".into(), delta: "Ещё что-то?".into() }));
        assert_eq!(a.text, "Свободно 214 ГБ.\n\nЕщё что-то?", "another message, another paragraph");
        a.take(&agent(5, Event::TurnFinished { ok: true, error: None }));
        assert_eq!(a.phase, Phase::Done);
    }

    #[test]
    fn tools_and_a_permission() {
        let mut a = Answer::new("Почисти логи");
        let tool = Tool::Command { command: "du -sh /var/log".into(), cwd: None };
        a.take(&agent(1, Event::ToolStarted { id: "t1".into(), tool: tool.clone() }));
        assert_eq!(a.steps_view()[0].ok, None);
        a.take(&agent(2, Event::ToolFinished { id: "t1".into(), ok: true, output: String::new() }));
        assert_eq!(a.steps_view()[0].ok, Some(true));
        let rm = Tool::Command { command: "rm -rf /var/log/old".into(), cwd: None };
        a.take(&agent(3, Event::Approval(Approval { id: "a1".into(), tool: rm, reason: None })));
        assert_eq!(a.approval_line().as_deref(), Some("rm -rf /var/log/old"));
        a.take(&Entry { seq: 4, at: 0, item: Item::Answered { approval: "a1".into(), decision: nova_agent::Decision::Allow } });
        assert!(a.approval.is_none(), "answered: it waits no more");
        for i in 0..20 {
            a.take(&agent(10 + i, Event::ToolStarted { id: format!("x{i}"), tool: tool.clone() }));
        }
        assert_eq!(a.steps.len(), MAX_STEPS, "only the latest are kept");
    }

    #[test]
    fn failures_say_why_and_the_text_is_bounded() {
        let mut a = Answer::new("?");
        a.take(&agent(1, Event::TurnFinished { ok: false, error: Some("лимит подписки".into()) }));
        assert_eq!(a.phase, Phase::Failed("лимит подписки".into()));
        let mut b = Answer::new("?");
        b.take(&agent(1, Event::Exited { code: Some(1) }));
        assert!(matches!(b.phase, Phase::Failed(_)), "the agent quit mid-turn");
        let mut c = Answer::new("?");
        c.take(&agent(1, Event::Text { id: "m".into(), delta: "я".repeat(MAX_TEXT) }));
        assert!(c.text.len() <= MAX_TEXT && c.text.is_char_boundary(c.text.len()));
    }
}
