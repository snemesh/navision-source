// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! How full a Codex thread's context is: the tokens its last step read
//! (`thread/tokenUsage/updated`'s `tokenUsage.last.inputTokens`, cached
//! ones included) out of its model's window (`modelContextWindow`), told
//! once at the end of each turn as [`Event::Context`], as Claude Code's
//! (`providers/claude/context.rs`). Codex compacting the thread itself
//! (a `contextCompaction` item) is [`Event::Compacted`].

use crate::event::{Context, Event};
use serde_json::Value;

#[derive(Debug, Default)]
pub(super) struct Fill {
    used: Option<u64>,
    window: Option<u64>,
}

impl Fill {
    /// A `thread/tokenUsage/updated` of the agent's own thread.
    pub(super) fn updated(&mut self, params: &Value) {
        let usage = &params["tokenUsage"];
        if let Some(used) = usage["last"]["inputTokens"].as_u64().filter(|n| *n > 0) {
            self.used = Some(used);
        }
        if let Some(window) = usage["modelContextWindow"].as_u64().filter(|n| *n > 0) {
            self.window = Some(window);
        }
    }

    /// The thread was compacted: what the steps before read no longer
    /// says how full it is; the next step will.
    pub(super) fn compacted(&mut self) -> Event {
        self.used = None;
        Event::Compacted
    }

    /// The turn's end: how full the context is now, if a step told and the
    /// window is known (Codex tells it with the usage).
    pub(super) fn told(&self) -> Option<Event> {
        Some(Event::Context(Context { used: self.used?, window: self.window?, ..Default::default() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_last_step_out_of_the_window_and_a_compaction_forgets_it() {
        let mut f = Fill::default();
        assert_eq!(f.told(), None);
        // As Codex 0.164's schema has it (`ThreadTokenUsageUpdatedNotification`).
        let usage = |input: u64| json!({"threadId": "th1", "turnId": "t1", "tokenUsage": {
            "last": {"inputTokens": input, "cachedInputTokens": input / 2, "outputTokens": 900, "reasoningOutputTokens": 0, "totalTokens": input + 900},
            "total": {"inputTokens": 9_000_000, "cachedInputTokens": 0, "outputTokens": 0, "reasoningOutputTokens": 0, "totalTokens": 9_000_000},
            "modelContextWindow": 475_000}});
        f.updated(&usage(242_155));
        assert_eq!(f.told(), Some(Event::Context(Context { used: 242_155, window: 475_000, ..Default::default() })), "the last step, not the thread's total");
        assert_eq!(f.compacted(), Event::Compacted);
        assert_eq!(f.told(), None, "the old fill is not told again");
        f.updated(&json!({"tokenUsage": {"last": {"inputTokens": 30_000}}}));
        assert_eq!(f.told(), Some(Event::Context(Context { used: 30_000, window: 475_000, ..Default::default() })), "the window as told before");
    }
}
