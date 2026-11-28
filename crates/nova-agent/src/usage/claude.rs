// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude's limits as Claude Code itself tells them: the CLI is started in
//! the login's folder and asked its own `get_usage` control request (the
//! structured twin of its `/usage`), then killed. NovaOS opens no login
//! file and sends nothing to Anthropic: who is signed in, the token and the
//! request to the server are the CLI's own business. (Until November 2026
//! this module read the OAuth token from `.credentials.json` and asked
//! Anthropic's server itself; Anthropic's rules for third-party developers
//! forbid touching Claude.ai credentials, so it no longer does.)
//!
//! The answer's `rate_limits` has a window per key — `seven_day`,
//! `seven_day_opus`, `seven_day_sonnet`, `five_hour`, each `null` or
//! `{utilization, resets_at}` (RFC 3339) — and `limits[]` whose
//! `weekly_scoped` entries are the week of one model by its name («Fable»).
//! Since November 2026 a subscription has the week and Fable's week only:
//! `five_hour` comes `null` (the policy, not a gap); it is still read, should
//! it come back. Fields not known here are left alone.
//!
//! Claude Code marks `get_usage` experimental (2.1.332): a CLI that does not
//! know it, or says the limits are not available (not signed in, signed in
//! with an API key), is an error said in words, and the window keeps what
//! chats told (`rate_limit_event`, [`crate::Event::Limits`]) with its time.
//!
//! A reset comes a moment before the hour (`16:59:59.755`): it is rounded
//! to the nearest minute, as `/usage` says it («6pm»), not cut to «17:59».

use super::Fetched;
use crate::words::usage as w;
use crate::{Limits, Provider};
use serde_json::Value;
use std::{path::Path, process::Command, time::Duration};

/// The control request's id, to know its answer among the lines.
const ASK: &str = "nova-usage";
/// The windows read by their keys; the order shown is [`super::window::order`].
const WINDOWS: [&str; 4] = ["seven_day", "seven_day_opus", "seven_day_sonnet", "five_hour"];
/// How long Claude Code may take to answer: it starts and asks Anthropic
/// itself (0.5 s on an idle build server, 2026-11-28), on a machine that may
/// be building fourteen worktrees — as its model list
/// (`providers::claude::models`). The user waits on the popover's
/// «Обновляю…» meanwhile; then the CLI is killed with what it started, the
/// popover says it did not answer and «Обновить» asks again.
const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// Claude Code asked `get_usage` in a login's folder: its answer's line.
pub trait Ask {
    /// The `control_response` line; `Err` in words when none came.
    fn ask(&self, folder: &Path) -> Result<String, String>;
}

/// The limits of the Claude sign-in kept in `folder`, as its CLI tells them.
pub fn fetch(folder: &Path, cli: &dyn Ask) -> Result<Fetched, String> {
    read(&cli.ask(folder)?)
}

/// What a `control_response` to `get_usage` says.
pub fn read(line: &str) -> Result<Fetched, String> {
    let label = Provider::CLAUDE.label();
    let reply: Value = serde_json::from_str(line).map_err(|_| w::unreadable().to_string())?;
    let response = &reply["response"];
    if response["subtype"] != "success" {
        // An older CLI, or one that no longer knows the request.
        tracing::info!(error = response["error"].as_str().unwrap_or_default(), "usage: Claude Code refused get_usage");
        return Err(w::no_usage(label));
    }
    let told = &response["response"];
    if told["rate_limits_available"] != true || !told["rate_limits"].is_object() {
        return Err(w::not_told(label));
    }
    Ok(Fetched { plan: told["subscription_type"].as_str().unwrap_or_default().into(), windows: parse(&told["rate_limits"])? })
}

/// The windows of `rate_limits`.
pub fn parse(v: &Value) -> Result<Vec<Limits>, String> {
    if !v.is_object() {
        return Err(w::unreadable().into());
    }
    let mut out: Vec<Limits> = WINDOWS.iter().filter_map(|key| window(key, &v[*key]["utilization"], &v[*key]["resets_at"])).collect();
    for l in v["limits"].as_array().into_iter().flatten().filter(|l| l["kind"] == "weekly_scoped") {
        let Some(model) = l["scope"]["model"]["display_name"].as_str().filter(|m| !m.is_empty()) else { continue };
        // Opus and Sonnet have keys of their own.
        if out.iter().any(|w| w.window.eq_ignore_ascii_case(&format!("seven_day_{model}"))) {
            continue;
        }
        out.extend(window(&format!("seven_day:{model}"), &l["percent"], &l["resets_at"]));
    }
    Ok(out)
}

fn window(name: &str, used: &Value, resets: &Value) -> Option<Limits> {
    let used = used.as_f64()? as f32;
    let resets_at = resets.as_str().and_then(crate::history::time::parse).map(to_minute);
    Some(Limits { used_percent: used, resets_at, window: name.into() })
}

/// A moment in Unix ms as Unix seconds on the nearest minute.
fn to_minute(ms: i64) -> i64 {
    (ms + 30_000).div_euclid(60_000) * 60
}

/// The installed Claude Code itself.
pub struct Cli;

impl Ask for Cli {
    fn ask(&self, folder: &Path) -> Result<String, String> {
        let label = Provider::CLAUDE.label();
        let program = crate::detect::find(Provider::CLAUDE).ok_or_else(|| w::no_usage(label))?;
        let hello = format!(r#"{{"type":"control_request","request_id":"{ASK}","request":{{"subtype":"get_usage","skip_behaviors":true}}}}"#) + "\n";
        let mut command = Command::new(program);
        command
            .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
            // Nothing kept, no MCP server started: only the limits are wanted.
            .args(["--no-session-persistence", "--strict-mcp-config"])
            .current_dir(nova_paths::xdg::home());
        // The user's own folder is where the CLI looks by itself; a
        // subscription's is named to it, as to its chats.
        let home = Provider::CLAUDE.adapter().and_then(|a| a.home());
        if let Some(home) = home.filter(|h| folder != nova_paths::xdg::home().join(h.user)) {
            home.point(&mut command, Some(folder));
        }
        // Its input stays open (on EOF it may end before answering); killed,
        // with its group, once it has answered.
        nova_child::probe::ask(command, hello.as_bytes(), false, ANSWER_WAIT, is_reply).map_err(|e| match e {
            nova_child::probe::Error::TimedOut(_) => w::no_answer(ANSWER_WAIT.as_secs()),
            e => format!("claude: {e}"),
        })
    }
}

fn is_reply(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|v| v["type"] == "control_response" && v["response"]["request_id"] == ASK)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// `rate_limits` of 2026-11-10, cut: windows null, unknown fields, a model's week in `limits`.
    const LIMITS: &str = r#"{"five_hour":null,"seven_day":{"utilization":71.0,"resets_at":"2026-11-14T04:59:59.828043+00:00","limit_dollars":null},
        "seven_day_oauth_apps":null,"seven_day_opus":null,"seven_day_sonnet":{"utilization":3,"resets_at":null},"iguana_necktie":null,
        "extra_usage":{"is_enabled":false},"limits":[{"kind":"weekly_all","percent":71,"resets_at":"2026-11-14T04:59:59.828043+00:00"},
        {"kind":"weekly_scoped","percent":58,"resets_at":"2026-11-14T04:59:59Z","scope":{"model":{"display_name":"Fable"}}},
        {"kind":"weekly_scoped","percent":3,"scope":{"model":{"display_name":"Sonnet"}}}]}"#;

    fn windows(json: &str) -> Result<Vec<Limits>, String> {
        parse(&serde_json::from_str(json).unwrap_or(Value::Null))
    }

    /// Claude Code 2.1.332's answer to `get_usage` (2026-11-28), cut.
    fn answer(told: &str) -> String {
        format!(r#"{{"type":"control_response","response":{{"subtype":"success","request_id":"nova-usage","response":{told}}}}}"#)
    }

    #[test]
    fn an_answer_reads_as_its_windows() {
        let w = windows(LIMITS).unwrap();
        let seen: Vec<_> = w.iter().map(|l| (l.window.as_str(), l.used_percent, l.resets_at)).collect();
        assert_eq!(seen, [("seven_day", 71.0, Some(1_794_632_400)), ("seven_day_sonnet", 3.0, None), ("seven_day:Fable", 58.0, Some(1_794_632_400))]);
        assert_eq!(windows(r#"{"five_hour":{"utilization":"x"}}"#).unwrap(), [], "a window that is no number is none");
        assert!(windows("<html>").is_err() && windows("[]").is_err());
    }

    /// The answer of 2026-11-11: the week resets a moment before the hour,
    /// Fable's week on it. Both are 18:00 in Prague, as `/usage` says (#1099:
    /// the week read «17:59» beside Fable's «18:00»).
    #[test]
    fn a_reset_a_moment_before_the_hour_is_the_hour() {
        let answer = r#"{"five_hour":null,"seven_day":{"utilization":19.0,"resets_at":"2026-11-15T16:59:59.755190+00:00"},
            "limits":[{"kind":"weekly_scoped","percent":0,"resets_at":"2026-11-15T17:00:00+00:00","scope":{"model":{"display_name":"Fable"}}}]}"#;
        let resets: Vec<_> = windows(answer).unwrap().iter().map(|l| l.resets_at).collect();
        let hour = Some(1_794_762_000); // 2026-11-15 17:00:00 UTC
        assert_eq!(resets, [hour, hour]);
        assert_eq!(to_minute(1_794_762_029_999), 1_794_762_000, "under half a minute past: the minute");
        assert_eq!(to_minute(1_794_762_030_000), 1_794_762_060, "half a minute: the next");
    }

    /// The five hours come `null` since November 2026; should a server
    /// send them again they are read as any other window.
    #[test]
    fn five_hours_are_read_should_they_come_back() {
        let w = windows(r#"{"five_hour":{"utilization":12.0,"resets_at":null},"seven_day":{"utilization":40.0,"resets_at":null}}"#).unwrap();
        assert_eq!(w.iter().map(|l| l.window.as_str()).collect::<Vec<_>>(), ["seven_day", "five_hour"]);
    }

    /// A CLI that answers `line` and notes the folders it was asked in.
    struct Said(String, RefCell<Vec<std::path::PathBuf>>);

    impl Ask for Said {
        fn ask(&self, folder: &Path) -> Result<String, String> {
            self.1.borrow_mut().push(folder.into());
            Ok(self.0.clone())
        }
    }

    #[test]
    fn the_cli_is_asked_and_its_answer_is_the_plan_and_windows() {
        let cli = Said(answer(&format!(r#"{{"session":{{}},"subscription_type":"max","rate_limits_available":true,"rate_limits":{LIMITS},"behaviors":null}}"#)), RefCell::default());
        let f = fetch(Path::new("/x/claude-agent-2"), &cli).unwrap();
        assert_eq!((f.plan.as_str(), f.windows.len()), ("max", 3));
        assert_eq!(*cli.1.borrow(), [Path::new("/x/claude-agent-2")], "asked once, in the login's folder");
    }

    /// As 2.1.332 answers in a folder nobody signed in to.
    #[test]
    fn limits_the_cli_does_not_tell_are_an_error_in_words_not_zeros() {
        let none = read(&answer(r#"{"session":{},"subscription_type":null,"rate_limits_available":false,"rate_limits":null}"#)).unwrap_err();
        assert!(none.contains("не сообщил лимиты"), "{none}");
        let old = r#"{"type":"control_response","response":{"subtype":"error","request_id":"nova-usage","error":"Unsupported control request subtype: get_usage"}}"#;
        assert!(read(old).unwrap_err().contains("не говорит свои лимиты"));
        assert!(read("not json").is_err());
    }

    #[test]
    fn only_the_answer_to_the_request_is_taken() {
        assert!(is_reply(&answer("{}")));
        assert!(!is_reply(r#"{"type":"system","subtype":"init"}"#));
        assert!(!is_reply(r#"{"type":"control_response","response":{"subtype":"success","request_id":"other"}}"#));
    }

    /// NovaOS leaves Claude's sign-in to Claude Code: no code of this crate's
    /// limits names the login file, its token or Anthropic's server (the
    /// rule: <https://code.claude.com/docs/en/legal-and-compliance>).
    #[test]
    fn nothing_here_touches_the_login_file_or_anthropics_server() {
        let source = include_str!("claude.rs");
        let code = source.split("#[cfg(test)]").next().unwrap();
        let code: String = code.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for word in [".credentials", "accessToken", "Bearer", "api.anthropic.com", "curl"] {
            assert!(!code.contains(word), "the limits reader names {word}");
        }
    }
}
