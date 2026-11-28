// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Codex is told of the window a chat works in
//! ([`crate::window::Told`]), as `-c` overrides of its configuration
//! (Codex 0.164, 2026-11-15): `model_context_window` — the window it
//! works in, which it then tells back as `modelContextWindow` (95 % of it,
//! as of its own models: 300 000 told 285 000) — and
//! `model_auto_compact_token_limit`, where its own compaction starts.
//! Only when the window is known and less than the model's (or a model
//! server's): Codex takes a window bigger than its model holds (up to its
//! `max_context_window`), so a guess would widen it.

use crate::window::Told;

/// Where Codex's own compaction starts in the window it is told: before its
/// end, with room for the summary turn itself.
const AUTO_COMPACT_SHARE: u64 = 90;

/// The `-c` arguments for `told`.
pub(super) fn args(told: &Told) -> Vec<String> {
    let Some(w) = told.window.filter(|_| told.overrides()) else { return Vec::new() };
    let auto = w.tokens * AUTO_COMPACT_SHARE / 100;
    ["-c".to_string(), format!("model_context_window={}", w.tokens), "-c".to_string(), format!("model_auto_compact_token_limit={auto}")].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::effective;

    #[test]
    fn only_a_window_less_than_the_models_is_told() {
        let limited = Told { window: effective(Some(475_000), Some(400_000), false), limit: Some(400_000), own: false };
        assert_eq!(args(&limited), ["-c", "model_context_window=400000", "-c", "model_auto_compact_token_limit=360000"]);
        let wide = Told { window: effective(Some(272_000), Some(400_000), false), limit: Some(400_000), own: false };
        assert!(args(&wide).is_empty(), "never wider than the model");
        assert!(args(&Told { window: None, limit: Some(400_000), own: false }).is_empty(), "not known: not guessed");
        let local = Told { window: effective(None, Some(800_000), true), limit: Some(800_000), own: true };
        assert_eq!(args(&local)[1], "model_context_window=32768", "a server that told none: the cautious window");
    }
}
