// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A second quick phrase in a turn, on what the dispatcher has really
//! started: its first tool. At the person's words nobody knows its plan —
//! the first tool comes 6 s later on average and its answer 3 s after that
//! (Codex dispatcher, 186 turns of 13.11), and it says nothing before its
//! tools however it is told. Once a tool has started, what it does is a
//! fact: the quick voice may say in its own words that it is under way,
//! filling the silence with what is true. Asked once a turn, only while the
//! turn has said nothing; the window says it only while nothing else is
//! said and the answer has not begun (`nova-brain` `talk/quick.rs`).

use super::super::Hub;
use nova_agent::{
    quick::context,
    wire::{Item, State},
    Event as AgentEvent, Tool, PAUSE_MICROPHONE, PLAN_TOOL, QUESTION_TOOL,
};
use serde_json::Value;

/// Letters of what was started told at most.
const LINE_CHARS: usize = 300;
/// Fields of a tool's input that say what it does (a task's title, a
/// message, a page), in this order.
const SAYS: [&str; 9] = ["title", "text", "prompt", "name", "app", "url", "command", "path", "query"];

impl Hub {
    /// Session `id`'s agent started `tool`: if it is the turn's first and
    /// the turn has said nothing yet, the talk's quick voice is asked a
    /// phrase on it.
    pub(crate) fn quick_act(&mut self, id: u64, tool: &Tool) {
        let Some(line) = act_line(tool) else { return };
        let ready = self.sessions.get(&id).is_some_and(|s| {
            s.talk.client.is_some() && !s.talk.paused && !s.talk.acted && s.info.state == State::Working && !spoke(&s.journal.seen())
        });
        let models = (self.models)();
        if !ready || models.quick_off {
            return;
        }
        let place = self.quick_place(id, &models, "quick voice: action");
        let known = self.known(id);
        let manner = self.soul_quick(id);
        let Some(slot) = self.sessions.get_mut(&id) else { return };
        let seen = slot.journal.seen();
        // The turn's message stays as what was started answers: without it the phrase knew only the tool.
        let Some(mut ctx) = context(&seen, &slot.talk.said).map(|c| c.acted(line)) else { return };
        ctx.known = known;
        ctx.manner = manner;
        slot.talk.acted = true;
        let about = super::about(&seen);
        let talk = &mut slot.talk;
        let Some(worker) = talk.worker.as_ref() else { return };
        if place.as_ref() != Some(&worker.place) {
            talk.worker = None;
            return;
        }
        talk.turn += 1;
        talk.about = about;
        let turn = talk.turn;
        tracing::info!(id, turn, "quick: a phrase on what was started");
        if !worker.ask(super::voices::Ask { turn, ctx }) {
            talk.worker = None;
        }
    }
}

/// Whether the agent said anything since the last message to it.
fn spoke(entries: &[nova_agent::wire::Entry]) -> bool {
    entries
        .iter()
        .rev()
        .take_while(|e| !matches!(e.item, Item::User { .. }))
        .any(|e| matches!(&e.item, Item::Agent { event: AgentEvent::Text { delta, .. } } if !delta.trim().is_empty()))
}

/// What `tool` does, as the quick voice is told it; `None` for what is the
/// window's or the person's to say (a question to them, a plan, the
/// microphone).
fn act_line(tool: &Tool) -> Option<String> {
    let line = match tool {
        Tool::Other { name, .. } if name == QUESTION_TOOL || name == PLAN_TOOL || tool.is_mcp(PAUSE_MICROPHONE) => return None,
        Tool::Other { name, input } => {
            let says: Vec<&str> = SAYS.iter().filter_map(|k| input.get(*k).and_then(Value::as_str)).filter(|v| !v.trim().is_empty()).collect();
            match says.is_empty() {
                true => name.clone(),
                false => format!("{name}: {}", says.join(" · ")),
            }
        }
        other => other.summary(),
    };
    Some(nova_agent::cut(&line, LINE_CHARS))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_was_started_is_told_by_its_name_and_what_it_says() {
        let start = Tool::Other { name: "dispatch · start_task".into(), input: json!({"title": "Проверка диалога", "cwd": "/home/u"}) };
        assert_eq!(act_line(&start).as_deref(), Some("dispatch · start_task: Проверка диалога"));
        assert_eq!(act_line(&Tool::Command { command: "ls".into(), cwd: None }).as_deref(), Some("$ ls"));
        let ask = Tool::Other { name: QUESTION_TOOL.into(), input: json!({}) };
        assert_eq!(act_line(&ask), None, "a question is the person's to hear as it is");
    }
}
