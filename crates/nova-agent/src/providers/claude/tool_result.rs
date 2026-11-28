// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A `tool_result` block of Claude Code as the shared shape of a call's
//! end (`tool_failure`): its text, with the CLI's `<tool_use_error>` tags
//! around a refused call's message taken off. A failed command already
//! comes as `Exit code N` and then its output, stdout and stderr together.

use super::protocol::text_of;
use serde_json::Value;

/// The tag Claude Code wraps a refused call's message in.
const OPEN: &str = "<tool_use_error>";
const CLOSE: &str = "</tool_use_error>";

/// Whether the call failed, and what it said.
pub(super) fn ended(block: &Value) -> (bool, String) {
    let failed = block["is_error"].as_bool().unwrap_or(false);
    let text = text_of(&block["content"]);
    let text = match failed.then(|| text.trim().strip_prefix(OPEN)).flatten() {
        Some(rest) => rest.strip_suffix(CLOSE).unwrap_or(rest).trim().to_string(),
        None => text,
    };
    (!failed, text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_refused_calls_message_comes_without_its_tags() {
        let refused = json!({"is_error": true, "content": "<tool_use_error>File has not been read yet.</tool_use_error>"});
        assert_eq!(ended(&refused), (false, "File has not been read yet.".into()));
        let failed = json!({"is_error": true, "content": [{"type": "text", "text": "Exit code 1\nboom"}]});
        assert_eq!(ended(&failed), (false, "Exit code 1\nboom".into()));
        let fine = json!({"content": "<tool_use_error>printed by cat</tool_use_error>"});
        assert_eq!(ended(&fine), (true, "<tool_use_error>printed by cat</tool_use_error>".into()), "only a failure's tags");
    }
}
