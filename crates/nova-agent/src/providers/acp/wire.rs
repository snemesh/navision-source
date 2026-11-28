// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! JSON pieces of ACP read or written in more than one place: a config
//! option's values, the models and efforts a session offers, an answer to a
//! permission request, an error's text, an MCP tool's name as agents give it.

use serde_json::{json, Value};

/// The values a select option offers, groups flattened.
pub(super) fn values(o: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for v in o["options"].as_array().into_iter().flatten() {
        match v["options"].as_array() {
            Some(group) => out.extend(group.iter().filter_map(|g| g["value"].as_str().map(String::from))),
            None => out.extend(v["value"].as_str().map(String::from)),
        }
    }
    out
}

/// The models a session's config offers, as (id, name), the current first.
pub(super) fn listed_models(session: &Value) -> Vec<(String, String)> {
    let options = session["configOptions"].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut out: Vec<(String, String)> = match options.iter().find(|o| o["category"] == "model") {
        Some(o) => {
            let current = o["currentValue"].as_str().unwrap_or("");
            let mut flat = Vec::new();
            for v in o["options"].as_array().into_iter().flatten() {
                let group = v["options"].as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
                flat.extend(group.iter().filter_map(|g| Some((g["value"].as_str()?.to_string(), g["name"].as_str().unwrap_or("").to_string()))));
            }
            flat.sort_by_key(|(id, _)| id != current);
            flat
        }
        None => {
            let m = &session["models"];
            let current = m["currentModelId"].as_str().unwrap_or("");
            let mut flat: Vec<_> = m["availableModels"].as_array().into_iter().flatten().filter_map(|x| Some((x["modelId"].as_str()?.to_string(), x["name"].as_str().unwrap_or("").to_string()))).collect();
            flat.sort_by_key(|(id, _)| id != current);
            flat
        }
    };
    for (id, name) in &mut out {
        if name.is_empty() {
            name.clone_from(id);
        }
    }
    out
}

/// The efforts a session's config offers (`thought_level`).
pub(super) fn listed_efforts(session: &Value) -> Vec<String> {
    session["configOptions"].as_array().into_iter().flatten().find(|o| o["category"] == "thought_level").map(values).unwrap_or_default()
}

/// Whether a tool named `name` by the agent is MCP server `server`'s
/// `tool`: agents join the two their own way (goose `nova__windows`,
/// OpenCode `nova_windows`, Claude `mcp__nova__windows`); goose 1.56 titles
/// its calls `nova: call tool · DETAIL` (`format_tool_name` and
/// `default_tool_title` of its ACP server).
pub(super) fn names_mcp_tool(name: &str, server: &str, tool: &str) -> bool {
    let goose = name.split_once(" · ").map_or(name, |(base, _)| base) == format!("{server}: {}", tool.replace('_', " "));
    goose || [format!("{server}__{tool}"), format!("{server}_{tool}"), format!("mcp__{server}__{tool}"), format!("{server}/{tool}"), crate::event::mcp_name(server, tool)].iter().any(|n| n == name)
}

/// A permission answer: the first option of the first of `kinds` offered;
/// none of them: the request is answered as cancelled.
pub(super) fn selected(id: &Value, options: &[Value], kinds: &[&str]) -> String {
    let option = kinds.iter().find_map(|k| options.iter().find(|o| o["kind"] == *k)).and_then(|o| o["optionId"].as_str());
    let outcome = match option {
        Some(option) => json!({ "outcome": "selected", "optionId": option }),
        None => json!({ "outcome": "cancelled" }),
    };
    json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } }).to_string()
}

/// An error's message, with its data when it says more.
pub(super) fn text_of_error(err: &Value) -> String {
    let message = err["message"].as_str().unwrap_or("error");
    match &err["data"] {
        Value::Null => message.to_string(),
        Value::String(s) => format!("{message}: {s}"),
        d => d["message"].as_str().or(d["details"].as_str()).map_or_else(|| format!("{message}: {d}"), |s| format!("{message}: {s}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces() {
        let o = json!({ "options": [{ "value": "a" }, { "group": "g", "name": "G", "options": [{ "value": "b" }, { "value": "c" }] }] });
        assert_eq!(values(&o), ["a", "b", "c"], "groups flattened");
        assert!(names_mcp_tool("nova__windows", "nova", "windows") && names_mcp_tool("mcp__nova__windows", "nova", "windows"));
        assert!(!names_mcp_tool("other__windows", "nova", "windows"));
        assert!(names_mcp_tool("nova: call tool · close_window", "nova", "call_tool") && names_mcp_tool("nova: projects", "nova", "projects"));
        assert!(!names_mcp_tool("gw: call tool · x", "nova", "call_tool") && !names_mcp_tool("nova: call tool x", "nova", "call_tool"));
        let opts = [json!({ "optionId": "a", "kind": "allow_always" })];
        assert!(selected(&json!(4), &opts, &["allow_once", "allow_always"]).contains(r#""optionId":"a""#));
        assert!(selected(&json!(4), &opts, &["reject_once"]).contains("cancelled"), "nothing fits: cancelled");
        assert_eq!(text_of_error(&json!({ "message": "Internal error", "data": "no provider" })), "Internal error: no provider");
    }
}
