// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a turn ended on the subscription's limit, and when the limit
//! starts over, read off the CLIs' own messages ([`Event::Limited`]).
//!
//! Claude Code says a limit stops it with a `rate_limit_event` whose
//! status is `rejected` (unless extra usage covers it), and again on the
//! blocked answer (`error: "rate_limit"` with the same info); the turn then
//! ends in an error. A window it is under again (`allowed`) no longer
//! stops it. When the limit starts over is the latest reset of the windows
//! that stop it; one without a reset leaves it unknown. Older CLIs said it
//! in the result alone: «Claude AI usage limit reached|1760000000».
//!
//! Codex says it with an `error` it will not retry, its `codexErrorInfo`
//! `usageLimitExceeded` (or a rate limit, or retries given up on a 429);
//! the reset is the latest of the windows its last limits show full.
//!
//! The same reading as T3 Code's (MIT, `ClaudeAdapterV2.ts`,
//! `CodexAdapterV2.ts`, `codexUsageLimits.ts`), written anew here.

use crate::event::Event;
use serde_json::Value;
use std::collections::BTreeMap;

/// What one turn heard of limits that stop it.
#[derive(Debug, Default)]
pub(crate) struct Blocked {
    /// Claude's windows that stop the turn, each with its reset.
    windows: BTreeMap<String, Option<i64>>,
    /// Claude's answer was blocked by a limit it did not name.
    answer: bool,
    /// Codex said its limit stops the turn.
    codex: bool,
    /// Codex's latest limits: each window's use (0–100) and reset.
    codex_windows: Vec<(f64, Option<i64>)>,
}

impl Blocked {
    /// Claude's `rate_limit_info`, of a `rate_limit_event` or of a blocked answer.
    pub fn claude(&mut self, info: &Value) {
        let window = info["rateLimitType"].as_str().unwrap_or("unknown").to_string();
        let covered = matches!(info["overageStatus"].as_str(), Some("allowed" | "allowed_warning"))
            || info["isUsingOverage"].as_bool() == Some(true)
            || info["overageInUse"].as_bool() == Some(true);
        match info["status"].as_str() {
            Some("rejected") if !covered => drop(self.windows.insert(window, info["resetsAt"].as_i64())),
            Some("allowed" | "allowed_warning") => drop(self.windows.remove(&window)),
            _ if covered => drop(self.windows.remove(&window)),
            _ => {}
        }
    }

    /// Claude's whole answer: a blocked one carries the limit's info.
    pub fn claude_answer(&mut self, msg: &Value) {
        if msg["error"].as_str() == Some("rate_limit") {
            match msg["api_error_params"]["rate_limit_info"].as_object() {
                Some(_) => self.claude(&msg["api_error_params"]["rate_limit_info"]),
                None => self.answer = true,
            }
        }
    }

    /// Codex's latest limits (`account/rateLimits/updated`'s `rateLimits`).
    pub fn codex_limits(&mut self, limits: &Value) {
        self.codex_windows = [&limits["primary"], &limits["secondary"]]
            .into_iter()
            .filter_map(|w| Some((w["usedPercent"].as_f64()?, w["resetsAt"].as_i64())))
            .collect();
    }

    /// Codex's error (an `error` notification's, a failed turn's).
    pub fn codex_error(&mut self, error: &Value) {
        let info = &error["codexErrorInfo"];
        let code = match info {
            Value::String(s) => Some(s.as_str()),
            Value::Object(o) => o.keys().next().map(String::as_str),
            _ => None,
        };
        let gave_up_on_429 = info["responseTooManyFailedAttempts"]["httpStatusCode"].as_i64() == Some(429);
        if matches!(code, Some("usageLimitExceeded" | "rateLimitExceeded")) || gave_up_on_429 {
            self.codex = true;
        }
    }

    /// At the turn's end, `failed` with `error`: the limit that stopped
    /// it, if one did. The turn's limits are forgotten either way; Codex's
    /// latest limits stay, for its next turn.
    pub fn end(&mut self, failed: bool, error: &str) -> Option<Event> {
        let windows = std::mem::take(&mut self.windows);
        let codex = std::mem::take(&mut self.codex);
        let answer = std::mem::take(&mut self.answer);
        if !failed {
            return None;
        }
        let latest = |resets: Vec<Option<i64>>| resets.iter().all(Option::is_some).then(|| resets.iter().flatten().copied().max()).flatten();
        if !windows.is_empty() {
            return Some(Event::Limited { resets_at: latest(windows.into_values().collect()) });
        }
        if answer {
            return Some(Event::Limited { resets_at: None });
        }
        if codex {
            let full: Vec<Option<i64>> = self.codex_windows.iter().filter(|(used, _)| *used >= 100.0).map(|(_, at)| *at).collect();
            return Some(Event::Limited { resets_at: latest(full) });
        }
        older_claude(error).map(|resets_at| Event::Limited { resets_at: Some(resets_at) })
    }
}

/// An older Claude Code's result: «Claude AI usage limit reached|1760000000».
fn older_claude(error: &str) -> Option<i64> {
    let (_, at) = error.split_once("limit reached|")?;
    at.trim().parse().ok().filter(|&at: &i64| at > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn limited(at: Option<i64>) -> Option<Event> {
        Some(Event::Limited { resets_at: at })
    }

    #[test]
    fn claude_rejected_windows_stop_the_turn_until_their_latest_reset() {
        let mut b = Blocked::default();
        b.claude(&json!({"status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1_800_000_000}));
        b.claude(&json!({"status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1_800_090_000}));
        assert_eq!(b.end(true, "You've hit your limit"), limited(Some(1_800_090_000)), "the latest: both must start over");
        assert_eq!(b.end(true, "other"), None, "forgotten with the turn");
        // A window under the limit again does not stop it.
        b.claude(&json!({"status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1}));
        b.claude(&json!({"status": "allowed", "rateLimitType": "seven_day"}));
        assert_eq!(b.end(true, "x"), None);
        // Extra usage covers it: not stopped.
        b.claude(&json!({"status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1, "overageStatus": "allowed"}));
        assert_eq!(b.end(true, "x"), None);
        // A turn that went well was not stopped.
        b.claude(&json!({"status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1}));
        assert_eq!(b.end(false, ""), None);
    }

    #[test]
    fn claude_blocked_answers_and_older_results_tell_it_too() {
        let mut b = Blocked::default();
        let answer = json!({"type": "assistant", "error": "rate_limit", "api_error_params": {"rate_limit_info": {"status": "rejected", "rateLimitType": "seven_day", "resetsAt": 1_800_000_000}}});
        b.claude_answer(&answer);
        assert_eq!(b.end(true, ""), limited(Some(1_800_000_000)));
        b.claude_answer(&json!({"type": "assistant", "error": "rate_limit"}));
        assert_eq!(b.end(true, ""), limited(None), "stopped, the reset not said");
        b.claude_answer(&json!({"type": "assistant", "error": "server_error"}));
        assert_eq!(b.end(true, "API Error: 500"), None);
        assert_eq!(b.end(true, "Claude AI usage limit reached|1760000000"), limited(Some(1_760_000_000)));
    }

    #[test]
    fn codex_usage_limits_reset_with_its_full_windows() {
        let mut b = Blocked::default();
        b.codex_limits(&json!({"primary": {"usedPercent": 100, "resetsAt": 1_800_000_000}, "secondary": {"usedPercent": 40, "resetsAt": 1_800_500_000}}));
        b.codex_error(&json!({"message": "You've hit your usage limit.", "codexErrorInfo": "usageLimitExceeded"}));
        assert_eq!(b.end(true, ""), limited(Some(1_800_000_000)), "the full window's reset");
        b.codex_error(&json!({"message": "boom", "codexErrorInfo": {"responseTooManyFailedAttempts": {"httpStatusCode": 429}}}));
        assert_eq!(b.end(true, ""), limited(Some(1_800_000_000)), "its limits stay for the next turn");
        b.codex_error(&json!({"message": "boom", "codexErrorInfo": {"responseTooManyFailedAttempts": {"httpStatusCode": 500}}}));
        assert_eq!(b.end(true, ""), None);
        b.codex_limits(&json!({"primary": {"usedPercent": 20, "resetsAt": 1}}));
        b.codex_error(&json!({"codexErrorInfo": "usageLimitExceeded"}));
        assert_eq!(b.end(true, ""), limited(None), "no window shown full: the reset is not known");
    }
}
