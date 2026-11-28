// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex's limits as its app-server reads them: `account/rateLimits/read`
//! after the handshake, its `rateLimits` a `primary` and a `secondary`
//! window (`usedPercent`, `windowDurationMins`, `resetsAt` in Unix seconds)
//! and `planType`; `rateLimitsByLimitId` has the same for each limit, a
//! model's own (`limitName`) among them. The app-server is started in the
//! login's folder (`CODEX_HOME`) and killed once it has answered.

use super::Fetched;
use crate::words::usage as w;
use crate::{Limits, Provider};
use serde_json::Value;
use std::{path::Path, process::Command, time::Duration};

/// How long Codex may take to answer: it starts, may start the user's MCP
/// servers and asks OpenAI over the network, as its model list does
/// (`providers::codex::models`). The user waits on «Обновляю…» meanwhile;
/// then it is killed (with what it started) and the popover says so.
const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// The limits of the Codex sign-in kept in `folder`.
pub(super) fn fetch(folder: &Path) -> Result<Fetched, String> {
    let label = Provider::CODEX.label();
    let program = crate::detect::find(Provider::CODEX).ok_or_else(|| w::no_usage(label))?;
    let hello = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"nova-agent","title":"NovaOS","version":"0.1.0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"account/rateLimits/read"}"#,
    ]
    .map(|l| format!("{l}\n"))
    .concat();
    let mut command = Command::new(program);
    command.arg("app-server").env("CODEX_HOME", folder);
    let is_reply = |line: &str| serde_json::from_str::<Value>(line).is_ok_and(|v| v["id"] == 2);
    let line = nova_child::probe::ask(command, hello.as_bytes(), false, ANSWER_WAIT, is_reply).map_err(|e| match e {
        nova_child::probe::Error::TimedOut(_) => w::no_answer(ANSWER_WAIT.as_secs()),
        e => format!("codex app-server: {e}"),
    })?;
    let reply: Value = serde_json::from_str(&line).map_err(|_| w::unreadable().to_string())?;
    if let Some(message) = reply["error"]["message"].as_str() {
        return Err(if message.to_lowercase().contains("auth") { w::not_signed_in(label) } else { message.to_string() });
    }
    Ok(parse(&reply["result"]))
}

/// The windows of `account/rateLimits/read`'s result: the main limit's,
/// then each other limit's by its name.
fn parse(result: &Value) -> Fetched {
    let main = &result["rateLimits"];
    let mut windows = windows(main, "");
    for (id, other) in result["rateLimitsByLimitId"].as_object().into_iter().flatten() {
        if other["limitId"] != main["limitId"] {
            let name = other["limitName"].as_str().filter(|n| !n.is_empty()).unwrap_or(id);
            windows.extend(self::windows(other, name));
        }
    }
    Fetched { plan: main["planType"].as_str().unwrap_or_default().into(), windows }
}

/// A limit's primary and secondary windows: «10080m», or «10080m:\<name>» for a named one.
fn windows(limit: &Value, name: &str) -> Vec<Limits> {
    let window = |w: &Value| {
        let used = w["usedPercent"].as_f64()? as f32;
        let minutes = w["windowDurationMins"].as_i64().map(|m| format!("{m}m")).unwrap_or_default();
        let window = if name.is_empty() { minutes } else { format!("{minutes}:{name}") };
        Some(Limits { used_percent: used, resets_at: w["resetsAt"].as_i64(), window })
    };
    [&limit["primary"], &limit["secondary"]].into_iter().filter_map(window).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_reads_as_its_windows_and_plan() {
        // As Codex 0.164 answered on 2026-11-10, a model's own limit added.
        let result: Value = serde_json::from_str(
            r#"{"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","primary":{"usedPercent":7,"windowDurationMins":10080,"resetsAt":1794405034},
            "secondary":null,"credits":{"hasCredits":true},"planType":"pro"},"rateLimitsByLimitId":{"codex":{"limitId":"codex","primary":{"usedPercent":7}},
            "codex_spark":{"limitId":"codex_spark","limitName":"GPT-5.3-Codex-Spark","primary":{"usedPercent":2,"windowDurationMins":300,"resetsAt":null}}}}"#,
        )
        .unwrap();
        let f = parse(&result);
        assert_eq!(f.plan, "pro");
        let seen: Vec<_> = f.windows.iter().map(|l| (l.window.as_str(), l.used_percent, l.resets_at)).collect();
        assert_eq!(seen, [("10080m", 7.0, Some(1_794_405_034)), ("300m:GPT-5.3-Codex-Spark", 2.0, None)]);
        assert_eq!(parse(&Value::Null), Fetched::default(), "nothing said: nothing known");
    }
}
