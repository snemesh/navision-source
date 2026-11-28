// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What `session/update` notifications show: the answer and thoughts by
//! message, tool calls ([`crate::providers::acp::tools`]), the plan, and the
//! agent's own mode changes.

use super::AcpProtocol;
use crate::{
    event::{Event, PlanItem},
    providers::acp::{modes, tools},
};
use serde_json::Value;

impl AcpProtocol {
    pub(super) fn notification(&mut self, msg: &Value, events: &mut Vec<Event>) {
        if msg["method"] != "session/update" || self.replaying {
            return;
        }
        let p = &msg["params"];
        if self.session.as_deref().is_some_and(|s| p["sessionId"].as_str() != Some(s)) {
            return;
        }
        let u = &p["update"];
        let kind = u["sessionUpdate"].as_str().unwrap_or("");
        let turn = matches!(kind, "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "plan");
        if turn && self.turn.is_some() {
            self.announce(events);
        }
        match kind {
            "agent_message_chunk" | "agent_thought_chunk" => {
                let Some(delta) = u["content"]["text"].as_str().filter(|_| u["content"]["type"] == "text") else { return };
                let thought = kind == "agent_thought_chunk";
                let id = self.stream_id(thought, u["messageId"].as_str());
                let delta = delta.to_string();
                events.push(if thought { Event::Thinking { id, delta } } else { Event::Text { id, delta } });
            }
            "tool_call" | "tool_call_update" => {
                self.stream = None;
                self.calls.update(u, events);
            }
            "plan" => {
                let items = u["entries"].as_array().into_iter().flatten().filter_map(|e| Some(PlanItem { text: e["content"].as_str()?.to_string(), status: tools::status(&e["status"]) })).collect();
                events.push(Event::Plan { items });
            }
            "current_mode_update" => self.mode_changed(u["currentModeId"].as_str(), events),
            "config_option_update" => {
                self.options = u["configOptions"].as_array().cloned().unwrap_or_default();
                if self.mode_option.is_some() {
                    let now = self.option("mode").and_then(|o| o["currentValue"].as_str()).map(String::from);
                    self.mode_changed(now.as_deref(), events);
                }
            }
            _ => {}
        }
    }

    /// The id text or thoughts stream into: the agent's message id, else
    /// one of ours that changes when the other kind or a tool comes between.
    pub(super) fn stream_id(&mut self, thought: bool, given: Option<&str>) -> String {
        let id = match (given, &self.stream) {
            (Some(id), _) => id.to_string(),
            (None, Some((was, id))) if *was == thought => id.clone(),
            (None, _) => {
                self.seq += 1;
                format!("acp-{}", self.seq)
            }
        };
        self.stream = Some((thought, id.clone()));
        if thought {
            format!("{id}-thought")
        } else {
            id
        }
    }

    /// The agent's mode is now `id`: NovaOS's mode follows unless it is
    /// the one already chosen (several of NovaOS's may share an agent mode).
    pub(super) fn mode_changed(&mut self, id: Option<&str>, events: &mut Vec<Event>) {
        let Some(id) = id else { return };
        if self.mode_now.as_deref() == Some(id) {
            return;
        }
        self.mode_now = Some(id.to_string());
        if modes::pick(self.autonomy, &self.modes, &self.rules.modes).as_deref() == Some(id) {
            return;
        }
        if let Some(mode) = modes::of(id, &self.modes, &self.rules.modes) {
            self.autonomy = mode;
            events.push(Event::Mode { mode });
        }
    }
}
