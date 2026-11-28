// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `pause_microphone`: the dispatcher and a chat's voice companion pause
//! the voice talk's microphone when the user means it («окей, выключу
//! микрофон», «дай поговорить по телефону»), the pause «выключи микрофон»
//! makes. The window obeys the call it sees in the talked-to chat's journal
//! (`nova-brain` `talk/`, [`nova_agent::PAUSE_MICROPHONE`]): this tool asks
//! nothing and only tells the agent what happens. Bringing it back is the
//! user's phrase or click only: while it is paused the agent hears nothing.

use super::{text, Tool, ToolSet};
use nova_agent::PAUSE_MICROPHONE;
use serde_json::Value;

pub struct Mic;

/// What the agent is told the call did.
const PAUSED: &str = "The microphone is paused, if the user talks by voice: NovaOS said «Не слушаю», shows it crossed out, and \
    sends you nothing it hears until the user says «включи микрофон» (or «я вернулся») or presses «Включить». What you answer \
    now stays in the chat, not spoken: a few words, or nothing.";

impl ToolSet for Mic {
    fn tools(&self) -> Vec<Value> {
        vec![Tool::new(
            PAUSE_MICROPHONE,
            "Pause the microphone of the voice talk: NovaOS stops sending you what it hears — as «выключи микрофон» does — until \
             the user turns it back on by a phrase or a click. Call it, before you say anything, whenever the user means you should \
             stop listening for a while, in whatever words: «окей, выключу микрофон», «дай поговорить по телефону», «отдохни пока», \
             «не слушай нас». Not for a question about the microphone, nor for a bare «стоп» or «подожди» (stop talking and \
             listen). You cannot turn it back on: you hear nothing while it is paused. Returns at once.",
        )
        .json()]
    }

    fn call(&self, name: &str, _args: &Value) -> Option<Result<Vec<Value>, String>> {
        (name == PAUSE_MICROPHONE).then(|| Ok(vec![text(PAUSED)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn one_tool_that_only_answers() {
        let tools = Mic.tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], PAUSE_MICROPHONE);
        assert!(tools[0]["description"].as_str().unwrap().contains("at once"));
        let said = Mic.call(PAUSE_MICROPHONE, &json!({})).unwrap().unwrap();
        assert!(said[0]["text"].as_str().unwrap().contains("включи микрофон"));
        assert!(Mic.call("tasks", &json!({})).is_none());
    }
}
