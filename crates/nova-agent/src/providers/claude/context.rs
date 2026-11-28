// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How full a Claude Code session's context is: the tokens its last step
//! read (the main agent's `assistant` message's `usage`: input, cache
//! written and cache read), out of its model's window (`result`'s
//! `modelUsage[…].contextWindow`), told once at the end of each turn as
//! [`Event::Context`].

use crate::event::{Context, Event};
use serde_json::Value;

/// The window when the CLI does not say it: Claude's models' standard one.
const WINDOW: u64 = 200_000;

#[derive(Debug, Default)]
pub(super) struct Fill {
    used: Option<u64>,
}

impl Fill {
    /// An `assistant` message: the main agent's (not a subagent's) tells
    /// what its step read.
    pub(super) fn step(&mut self, msg: &Value) {
        if msg["parent_tool_use_id"].is_null() {
            if let Some(used) = used(&msg["message"]["usage"]) {
                self.used = Some(used);
            }
        }
    }

    /// The conversation was summed up: what the steps before read no longer
    /// says how full it is; the next step will.
    pub(super) fn compacted(&mut self) {
        self.used = None;
    }

    /// The turn's `result`: how full the context is now, if any step told.
    pub(super) fn told(&self, result: &Value) -> Option<Event> {
        let used = self.used?;
        let window = result["modelUsage"].as_object().and_then(|m| m.values().filter_map(|v| v["contextWindow"].as_u64()).max()).unwrap_or(WINDOW);
        Some(Event::Context(Context { used, window, ..Default::default() }))
    }
}

fn used(usage: &Value) -> Option<u64> {
    let n = |k: &str| usage[k].as_u64().unwrap_or(0);
    let total = n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens");
    (total > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_last_main_step_out_of_the_model_s_window() {
        let mut f = Fill::default();
        assert_eq!(f.told(&json!({})), None, "nothing told yet");
        f.step(&json!({"parent_tool_use_id": null, "message": {"usage": {"input_tokens": 5, "cache_creation_input_tokens": 1000, "cache_read_input_tokens": 40000}}}));
        f.step(&json!({"parent_tool_use_id": "toolu_1", "message": {"usage": {"input_tokens": 900000}}}));
        let result = json!({"modelUsage": {"claude-opus": {"contextWindow": 1000000}, "claude-haiku": {"contextWindow": 200000}}});
        assert_eq!(f.told(&result), Some(Event::Context(Context { used: 41005, window: 1_000_000, ..Default::default() })), "a subagent's step is not the session's");
        assert_eq!(f.told(&json!({})), Some(Event::Context(Context { used: 41005, window: WINDOW, ..Default::default() })), "no window told: the standard one");
    }
}
