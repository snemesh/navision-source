// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The models Codex offers: `model/list` of `codex app-server`, each with
//! the efforts it takes.

use crate::detect::Model;
use serde_json::Value;
use std::process::Command;

/// How long Codex may take to list its models: it starts, may start the
/// user's MCP servers and asks OpenAI over the network, on a desktop that
/// is itself starting. Then it is killed and Settings lists none.
const MODELS_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

pub(super) fn list() -> Option<Vec<Model>> {
    let program = crate::detect::find(super::ID)?;
    let hello = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"nova-agent","title":"NovaOS","version":"0.1.0"}}}"#,
        r#"{"jsonrpc":"2.0","method":"initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"model/list","params":{}}"#,
    ]
    .map(|l| format!("{l}\n"))
    .concat();
    let mut command = Command::new(program);
    command.arg("app-server");
    let is_reply = |line: &str| serde_json::from_str::<Value>(line).is_ok_and(|v| v["id"] == 2);
    // A group of its own (what it started, MCP servers, goes with it); its
    // input stays open, on EOF it would end before answering; killed once
    // it has answered.
    let reply = match nova_child::probe::ask(command, hello.as_bytes(), false, MODELS_WAIT, is_reply) {
        Ok(line) => serde_json::from_str::<Value>(&line).ok()?,
        Err(err) => {
            tracing::warn!(%err, "Codex did not list its models; none offered");
            return None;
        }
    };
    let data = reply["result"]["data"].as_array()?.clone();
    let mut out: Vec<(bool, Model)> = data
        .iter()
        .filter(|m| !m["hidden"].as_bool().unwrap_or(false))
        .filter_map(|m| {
            let id = m["model"].as_str().or(m["id"].as_str())?.to_string();
            let label = m["displayName"].as_str().unwrap_or(&id).to_string();
            Some((m["isDefault"].as_bool().unwrap_or(false), Model { id, label, efforts: efforts(m) }))
        })
        .collect();
    out.sort_by_key(|(default, _)| !default);
    Some(out.into_iter().map(|(_, m)| m).collect())
}

/// The efforts a Codex model takes (`supportedReasoningEfforts`), as listed.
fn efforts(m: &Value) -> Vec<String> {
    m["supportedReasoningEfforts"].as_array().into_iter().flatten().filter_map(|o| o["reasoningEffort"].as_str().or(o.as_str())).map(String::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_lists_its_efforts_either_way() {
        let m: Value = serde_json::from_str(r#"{"supportedReasoningEfforts":[{"reasoningEffort":"low"},"high"]}"#).unwrap();
        assert_eq!(efforts(&m), ["low", "high"]);
    }
}
