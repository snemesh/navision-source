// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Claude Code says when it cannot go on: a conversation to resume
//! that it does not have, and the stderr lines it prints at every start
//! that are no error of its own.
//!
//! `--resume` with a session whose transcript is gone (never written, or
//! removed) ends at once with one `result` of subtype
//! `error_during_execution`, no turn and its reason in `errors` (2.1):
//! `"No conversation found with session ID: <id>"`. Its stderr says the
//! same after the warnings.

use serde_json::Value;

/// The start of the reason for a session the CLI does not have.
const NOT_FOUND: &str = "No conversation found with session ID:";

/// The session a `result` says the CLI has no conversation for.
pub(super) fn lost(result: &Value) -> Option<String> {
    let errors = result["errors"].as_array()?;
    errors.iter().filter_map(Value::as_str).find_map(|e| {
        let session = e.trim().strip_prefix(NOT_FOUND)?.trim();
        (!session.is_empty()).then(|| session.to_string())
    })
}

/// Whether a stderr line is one of the CLI's warnings at start: the
/// sandbox it cannot set up (settings ask for one, `socat` is missing) and
/// the shell it moved back to its folder. Blank lines go with them.
pub(super) fn noise(line: &str) -> bool {
    let line = line.trim();
    line.is_empty()
        || line.starts_with("⚠ Sandbox disabled")
        || line.starts_with("Commands will run WITHOUT sandboxing")
        || line.starts_with("Shell cwd was reset to")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_resume_without_its_conversation_names_the_session() {
        // As Claude Code 2.1.3xx answers `--resume` of a session it lacks.
        let result = json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":0,
            "session_id":"a487e491","errors":["No conversation found with session ID: a487e491"]});
        assert_eq!(lost(&result).as_deref(), Some("a487e491"));
        let other = json!({"type":"result","subtype":"error_during_execution","errors":["Request aborted"]});
        assert_eq!(lost(&other), None, "another failure is a failure");
        assert_eq!(lost(&json!({"type":"result","subtype":"success"})), None);
    }

    #[test]
    fn the_warnings_at_start_are_no_error() {
        let tail = "\n⚠ Sandbox disabled: sandbox is enabled but dependencies are missing: socat not installed · install missing tools\n  \
                    Commands will run WITHOUT sandboxing. Network and filesystem restrictions will NOT be enforced.\n\n\
                    No conversation found with session ID: a487e491\nShell cwd was reset to /home/u/p";
        let kept: Vec<&str> = tail.lines().filter(|l| !noise(l)).collect();
        assert_eq!(kept, ["No conversation found with session ID: a487e491"]);
    }
}
