// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Cisco AI Defense's skill-scanner (github.com/cisco-ai-defense/skill-scanner,
//! Apache-2.0), when installed (`pipx install cisco-ai-skill-scanner`):
//! `skill-scanner scan <folder> --format json` runs its static analyzers —
//! YAML and YARA signatures, file inventory, manifest checks — offline; its
//! LLM and VirusTotal analyzers stay off (they need keys and the network).
//! Its findings join ours under `cisco.<its rule>`.

use super::{find, json, output};
use crate::stop::Stop;
use crate::{words, Checker, Finding, Package, Severity};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

/// Whether skill-scanner is on this machine (`PATH` or `~/.local/bin`).
pub fn installed() -> bool {
    find("skill-scanner").is_some()
}

pub(crate) struct Cisco {
    pub stop: Stop,
}

impl Checker for Cisco {
    fn name(&self) -> &'static str {
        "cisco skill-scanner"
    }

    fn check(&self, package: &Package) -> Result<Vec<Finding>, String> {
        let program = find("skill-scanner").ok_or_else(|| words::not_installed("Cisco skill-scanner", "pipx install cisco-ai-skill-scanner"))?;
        let mut c = Command::new(program);
        c.args(["scan"]).arg(&package.root).args(["--format", "json", "--compact"]);
        Ok(findings(package, &json(&output(c, &self.stop)?)?))
    }
}

/// Its findings: CRITICAL and HIGH are dangers, MEDIUM questions, the rest notes.
fn findings(package: &Package, said: &Value) -> Vec<Finding> {
    let all = said["findings"].as_array().into_iter().flatten();
    all.map(|f| {
        let s = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let severity = match s("severity").as_str() {
            "CRITICAL" | "HIGH" => Severity::Danger,
            "MEDIUM" => Severity::Question,
            _ => Severity::Note,
        };
        let file = f.get("file_path").and_then(Value::as_str).map(|p| crate::relative(package, std::path::Path::new(p))).unwrap_or_else(PathBuf::new);
        let line = f.get("line_number").and_then(Value::as_u64).map(|l| l as u32);
        let why = [s("title"), s("description")].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(": ");
        Finding { rule: format!("cisco.{}", s("rule_id")), severity, file, line, excerpt: crate::files::excerpt(&s("snippet"), 0, 160), why }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Kind;

    #[test]
    fn its_severities_map_onto_ours() {
        let p = Package { root: "/p".into(), kind: Kind::Skill, name: "x".into(), origin: String::new() };
        let said = serde_json::json!({"findings": [
            {"rule_id": "COMMAND_INJECTION_EVAL", "severity": "CRITICAL", "title": "eval", "description": "runs code", "file_path": "run.py", "line_number": 3, "snippet": "eval(x)"},
            {"rule_id": "X", "severity": "LOW", "title": "t", "description": "", "file_path": null, "line_number": null, "snippet": null}
        ]});
        let f = findings(&p, &said);
        assert_eq!((f[0].rule.as_str(), f[0].severity, f[0].line), ("cisco.COMMAND_INJECTION_EVAL", Severity::Danger, Some(3)));
        assert_eq!(f[0].why, "eval: runs code");
        assert_eq!(f[1].severity, Severity::Note);
    }
}
