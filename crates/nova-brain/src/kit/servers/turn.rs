// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An MCP server turned on or off for a folder with no chat running to
//! ask, written where Claude Code's `/mcp disable` writes it: the profile's
//! `.claude.json`, `projects[<folder>]` — `disabledMcpServers` for most,
//! and for a project's `.mcp.json` server its approval lists
//! (`enabledMcpjsonServers`, `disabledMcpjsonServers`). The next chat of
//! the folder starts with it so. Blocks (the disk).

use crate::kit::settings::{edit, listed, object};
use std::path::Path;

/// Server `name` on or off for `folder` in `json`; `mcp_json`: it is one of the folder's `.mcp.json`.
pub(crate) fn turn(json: &Path, folder: &str, name: &str, on: bool, mcp_json: bool) -> Result<(), String> {
    edit(json, |top| {
        let project = object(object(top, "projects")?, folder)?;
        if mcp_json {
            listed(project, "enabledMcpjsonServers", name, on)?;
            listed(project, "disabledMcpjsonServers", name, !on)
        } else {
            listed(project, "disabledMcpServers", name, !on)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn a_server_is_turned_where_the_cli_keeps_it() {
        let dir = std::env::temp_dir().join(format!("nova-brain-kit-mcp-turn-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(".claude.json");
        std::fs::write(&file, r#"{"numStartups": 3, "projects": {"/w": {"allowedTools": [], "disabledMcpServers": ["x"]}}}"#).unwrap();
        turn(&file, "/w", "plugin:engineering:linear", false, false).unwrap();
        turn(&file, "/w", "x", true, false).unwrap();
        turn(&file, "/w", "browser", true, true).unwrap();
        turn(&file, "/new", "db", false, true).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(v["projects"]["/w"]["disabledMcpServers"], json!(["plugin:engineering:linear"]));
        assert_eq!((&v["projects"]["/w"]["enabledMcpjsonServers"], &v["projects"]["/w"]["disabledMcpjsonServers"]), (&json!(["browser"]), &json!([])));
        assert_eq!(v["projects"]["/new"]["disabledMcpjsonServers"], json!(["db"]));
        assert_eq!((v["numStartups"].as_u64(), &v["projects"]["/w"]["allowedTools"]), (Some(3), &json!([])), "the rest stays");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
