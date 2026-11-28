// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which NovaOS tools only look, so agents use them without asking: as
//! `nova-mcp` itself says (MCP `tools/list`, `readOnlyHint`). Asked once
//! when the service starts, on a thread of its own with a time limit; until
//! the answer comes, or if `nova-mcp` cannot say, a list built in here
//! stands in.

use serde_json::{json, Value};
use std::{
    path::Path,
    process::Command,
    sync::{Arc, OnceLock},
    time::Duration,
};

/// The read-only tools when `nova-mcp` cannot be asked.
pub const FALLBACK: [&str; 5] = ["windows", "outputs", "apps", "projects", "system_status"];

/// How long `nova-mcp` may take to list its tools: an answer it has at
/// once, but asked as the desktop starts, when the machine is busiest.
/// Past it the built-in list stands in (agents ask about more tools).
const ASK_WAIT: Duration = Duration::from_secs(30);

/// The read-only tools: [`FALLBACK`] until `nova-mcp` has answered.
#[derive(Clone, Default)]
pub struct ReadOnly(Arc<OnceLock<Vec<String>>>);

impl ReadOnly {
    /// Ask `mcp` in the background.
    pub fn ask(mcp: &Path) -> ReadOnly {
        let found = ReadOnly::default();
        let (cell, mcp) = (found.0.clone(), mcp.to_path_buf());
        // The answer is waited for here, never by the actor.
        let spawned = std::thread::Builder::new().name("nova-agentd-tools".into()).spawn(move || match list(&mcp, ASK_WAIT) {
            Ok(tools) => {
                tracing::info!(tools = %tools.join(","), "read-only NovaOS tools, as nova-mcp says");
                let _ = cell.set(tools);
            }
            Err(err) => tracing::warn!(%err, mcp = %mcp.display(), "cannot ask nova-mcp for its tools; using the built-in list"),
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "cannot ask nova-mcp for its tools");
        }
        found
    }

    pub fn names(&self) -> Vec<String> {
        match self.0.get() {
            Some(tools) => tools.clone(),
            None => FALLBACK.map(String::from).to_vec(),
        }
    }
}

/// Run `mcp`, list its tools and pick the read-only ones. A `mcp` that
/// does not answer in `wait` is killed ([`nova_child::probe`]).
fn list(mcp: &Path, wait: Duration) -> Result<Vec<String>, String> {
    let lines = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "nova-agentd", "version": "1" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    ];
    let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let is_reply = |line: &str| serde_json::from_str::<Value>(line).is_ok_and(|v| v["id"] == 2);
    // Its input closes after the questions: it may finish once it has answered.
    let reply = nova_child::probe::ask(Command::new(mcp), input.as_bytes(), true, wait, is_reply).map_err(|e| format!("nova-mcp: {e}"))?;
    let v: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    Ok(read_only(&v["result"]))
}

/// The names of the tools in a `tools/list` result marked `readOnlyHint`.
fn read_only(result: &Value) -> Vec<String> {
    result["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .filter_map(|t| t["name"].as_str().map(String::from))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_only_tools_are_those_marked_so() {
        let result = json!({ "tools": [
            { "name": "windows", "annotations": { "readOnlyHint": true } },
            { "name": "close_window" },
            { "name": "pointer_position", "annotations": { "readOnlyHint": true } },
            { "name": "run", "annotations": { "readOnlyHint": false } },
        ] });
        assert_eq!(read_only(&result), ["windows", "pointer_position"]);
        assert!(read_only(&json!({})).is_empty());
    }

    #[test]
    fn the_built_in_list_stands_in_until_nova_mcp_answers() {
        let none = ReadOnly::ask(Path::new("/nonexistent/nova-mcp"));
        assert!(none.names().contains(&"outputs".to_string()));
    }

    /// `list`, again while the script just written is busy: another test's
    /// fork may hold its descriptor for a moment (ETXTBSY).
    fn list_fresh(mcp: &Path, wait: Duration) -> Result<Vec<String>, String> {
        for _ in 0..50 {
            match list(mcp, wait) {
                Err(e) if e.contains("Text file busy") => std::thread::sleep(Duration::from_millis(20)),
                other => return other,
            }
        }
        list(mcp, wait)
    }

    /// A stand-in nova-mcp: a shell script that answers tools/list.
    #[test]
    fn nova_mcp_is_asked_over_mcp() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-tools-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("nova-mcp");
        let answer = r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"wait_settled","annotations":{"readOnlyHint":true}},{"name":"click"}]}}"#;
        std::fs::write(&script, format!("#!/bin/sh\nread a; read b; read c\necho '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{}}}}'\necho '{answer}'\n")).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(list_fresh(&script, ASK_WAIT), Ok(vec!["wait_settled".to_string()]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_nova_mcp_that_does_not_answer_is_killed() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-tools-hung-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (script, pid) = (dir.join("nova-mcp"), dir.join("pid"));
        std::fs::write(&script, format!("#!/bin/sh\necho $$ > {}\nexec sleep 60\n", pid.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let started = std::time::Instant::now();
        assert!(list_fresh(&script, Duration::from_millis(300)).unwrap_err().contains("no answer in 0.3 s"));
        assert!(started.elapsed() < Duration::from_secs(5));
        let pid = std::fs::read_to_string(&pid).unwrap();
        assert!(!Path::new(&format!("/proc/{}", pid.trim())).exists(), "the child is gone");
        let _ = std::fs::remove_dir_all(dir);
    }
}
