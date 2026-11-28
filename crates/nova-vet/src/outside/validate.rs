// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code's own check of a plugin: `claude plugin validate --json`.
//! It reads the manifest as Claude Code will (unknown keys, hooks and
//! servers that do not parse); its errors are questions here — a plugin
//! Claude Code reads otherwise than it says is worth asking about. It is
//! not a safety scan (Claude Code says so itself), so nothing it says is
//! a danger. It runs with a config folder of its own: the user's is not read.

use super::{find, json, output, Scratch};
use crate::stop::Stop;
use crate::{words, Checker, Finding, Kind, Package, Severity};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

pub struct Validate {
    pub stop: Stop,
}

impl Checker for Validate {
    fn name(&self) -> &'static str {
        "claude plugin validate"
    }

    fn check(&self, package: &Package) -> Result<Vec<Finding>, String> {
        if package.kind != Kind::Plugin && !package.root.join(".claude-plugin").is_dir() {
            return Err(words::not_a_plugin().into());
        }
        let claude = find("claude").ok_or_else(|| words::not_installed("Claude Code", "claude.ai/download"))?;
        let config = Scratch::new("validate").map_err(|e| e.to_string())?;
        let mut c = Command::new(claude);
        c.args(["plugin", "validate", "--json"]).arg(&package.root).env("CLAUDE_CONFIG_DIR", &config.0).current_dir(&config.0);
        let said = json(&output(c, &self.stop)?)?;
        Ok(findings(package, &said))
    }
}

/// The errors `said` lists, as findings.
fn findings(package: &Package, said: &Value) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut add = |file: Option<&str>, errors: &Value| {
        for e in errors.as_array().into_iter().flatten() {
            let path = e.get("path").and_then(Value::as_str).unwrap_or("");
            let message = e.get("message").and_then(Value::as_str).unwrap_or("");
            let file = file.map(|f| crate::relative(package, std::path::Path::new(f))).unwrap_or_else(|| PathBuf::from(".claude-plugin/plugin.json"));
            out.push(Finding {
                rule: "validate.manifest".into(),
                severity: Severity::Question,
                file,
                line: None,
                excerpt: format!("{path}: {message}"),
                why: why().into(),
            });
        }
    };
    let manifest = &said["manifest"];
    add(manifest["file"].as_str(), &manifest["errors"]);
    for item in said["contents"].as_array().into_iter().flatten() {
        add(item["file"].as_str(), &item["errors"]);
    }
    out
}

nova_words::phrases! {
    fn why() {
        ru: "Claude Code читает манифест не так, как он написан.",
        en: "Claude Code reads the manifest otherwise than it is written.",
        uk: "Claude Code читає маніфест не так, як його написано.",
        sk: "Claude Code číta manifest inak, než je napísaný.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_errors_are_questions_about_their_files() {
        let p = Package { root: "/p".into(), kind: Kind::Plugin, name: "x".into(), origin: String::new() };
        let said = serde_json::json!({
            "success": false,
            "manifest": {"file": "/p/.claude-plugin/plugin.json", "errors": [{"path": "hooks", "message": "Invalid input"}], "warnings": []},
            "contents": [{"file": "/p/skills/a/SKILL.md", "errors": [{"path": "name", "message": "missing"}]}]
        });
        let f = findings(&p, &said);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].file, PathBuf::from(".claude-plugin/plugin.json"));
        assert_eq!(f[0].excerpt, "hooks: Invalid input");
        assert_eq!(f[1].file, PathBuf::from("skills/a/SKILL.md"));
    }
}
