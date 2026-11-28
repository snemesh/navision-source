// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Claude Code is told of the window a chat works in
//! ([`crate::window::Told`]), as variables of its environment (found in
//! Claude Code 2.1.319, 2026-11-15):
//! - `CLAUDE_CODE_AUTO_COMPACT_WINDOW` — the window its own auto-compaction
//!   counts in, 100 000 to 1 000 000 tokens (less reads as the least, more
//!   than the model holds as the model's): the user's limit, so the CLI does
//!   not run to a million if NovaOS has not compacted. The window it tells
//!   back (`contextWindow`) stays the model's.
//! - `CLAUDE_CODE_MAX_CONTEXT_TOKENS` — «set it to its real window» for a
//!   model it does not know: the user's own server's.

use crate::window::Told;

pub(super) const AUTO_COMPACT_VAR: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
pub(super) const MAX_CONTEXT_VAR: &str = "CLAUDE_CODE_MAX_CONTEXT_TOKENS";
/// The least `CLAUDE_CODE_AUTO_COMPACT_WINDOW` takes.
const AUTO_COMPACT_LEAST: u64 = 100_000;

/// The variables for `told`.
pub(super) fn env(told: &Told) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let window = told.window.map(|w| w.tokens).or(told.limit);
    if let Some(tokens) = window.filter(|_| told.limit.is_some() || told.own) {
        out.push((AUTO_COMPACT_VAR.to_string(), tokens.max(AUTO_COMPACT_LEAST).to_string()));
    }
    if let Some(w) = told.window.filter(|_| told.own) {
        out.push((MAX_CONTEXT_VAR.to_string(), w.tokens.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::effective;

    #[test]
    fn the_limit_bounds_its_own_compaction_and_a_server_says_its_window() {
        let sub = Told { window: effective(Some(1_000_000), Some(600_000), false), limit: Some(600_000), own: false };
        assert_eq!(env(&sub), [(AUTO_COMPACT_VAR.to_string(), "600000".to_string())]);
        let unknown = Told { window: None, limit: Some(400_000), own: false };
        assert_eq!(env(&unknown), [(AUTO_COMPACT_VAR.to_string(), "400000".to_string())], "Claude Code keeps it within its model itself");
        assert!(env(&Told { window: effective(Some(1_000_000), None, false), limit: None, own: false }).is_empty(), "no limit: its own");
        let local = Told { window: effective(Some(131_072), Some(800_000), true), limit: Some(800_000), own: true };
        assert_eq!(env(&local), [(AUTO_COMPACT_VAR.to_string(), "131072".to_string()), (MAX_CONTEXT_VAR.to_string(), "131072".to_string())]);
        let small = Told { window: effective(None, None, true), limit: None, own: true };
        assert_eq!(env(&small)[0].1, "100000", "its least");
        assert_eq!(env(&small)[1].1, "32768");
    }
}
