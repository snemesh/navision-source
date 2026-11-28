// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `vet_package`: the check «Настроить» runs before it installs a skill or
//! a plugin ([`nova_vet`]), for an agent about to install one itself — a
//! folder it cloned or unpacked, before it goes into `~/.claude/skills` or
//! a plugin is installed. What an agent puts there past this is checked
//! anyway, and the user is told (`nova-agentd`'s `installs`).

use super::{text, ToolSet};
use nova_vet::{Kind, Package, Severity, Verdict};
use serde_json::{json, Value};

pub struct Vet;

impl ToolSet for Vet {
    fn tools(&self) -> Vec<Value> {
        vec![json!({
            "name": "vet_package",
            "description": concat!(
                "Check a skill or plugin folder for harm before installing it (into ~/.claude/skills, a project's ",
                ".claude/skills, or as a Claude Code plugin): scripts and binaries, network commands, running what is ",
                "downloaded, writes outside its folder, ~/.ssh and keys, sudo, cron and systemd, changes to Claude Code's ",
                "settings and hooks, MCP servers and hooks of a plugin, obfuscation, prompt injection in SKILL.md. Gives a ",
                "verdict (safe, questions, danger) and each finding with its file and line. Run it on what you cloned or ",
                "unpacked, before you copy it where Claude Code loads it; tell the user the verdict and do not install a ",
                "dangerous one without their yes. An install past this check is noticed and told to the user.",
            ),
            "inputSchema": { "type": "object", "required": ["path"], "properties": {
                "path": { "type": "string", "description": concat!(
                    "The package's folder (absolute or ~/…): a skill's (with SKILL.md) ",
                    "or a plugin's (with .claude-plugin/plugin.json)") },
                "name": { "type": "string", "description": "Its name, as the user will see it (default: the folder's name)" },
            } },
        })]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        (name == "vet_package").then(|| vet(args))
    }
}

fn vet(args: &Value) -> Result<Vec<Value>, String> {
    let path = args["path"].as_str().ok_or("path is required")?;
    let root = std::fs::canonicalize(nova_paths::xdg::expand_tilde(path)).map_err(|e| format!("{path}: {e}"))?;
    if !root.is_dir() {
        return Err(format!("{path}: not a folder"));
    }
    let kind = if root.join(".claude-plugin").is_dir() { Kind::Plugin } else { Kind::Skill };
    let folder = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = args["name"].as_str().map(String::from).unwrap_or(folder);
    let package = Package { root: root.clone(), kind, name, origin: root.display().to_string() };
    let report = nova_vet::vet(&package, &nova_vet::offline());
    let verdict = match report.verdict {
        Verdict::Safe => "safe",
        Verdict::Questions => "questions: tell the user what was found and install only with their yes",
        Verdict::Danger => "danger: do not install it unless the user, told what was found, says so",
    };
    let mut said = format!("{} {}: {verdict}.", if kind == Kind::Plugin { "Plugin" } else { "Skill" }, package.name);
    for f in &report.findings {
        let severity = match f.severity {
            Severity::Danger => "danger",
            Severity::Question => "question",
            Severity::Note => "note",
        };
        let at = f.line.map_or_else(|| f.file.display().to_string(), |l| format!("{}:{l}", root.join(&f.file).display()));
        said.push_str(&format!("\n- [{severity}] {at} ({}): {}", f.rule, f.why));
    }
    for r in report.ran.iter().filter(|r| r.skipped.is_some()) {
        said.push_str(&format!("\n(not run: {} — {})", r.checker, r.skipped.as_deref().unwrap_or("")));
    }
    Ok(vec![text(said)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_checked_and_a_file_is_refused() {
        let root = std::env::temp_dir().join(format!("nova-mcp-vet-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("pdf")).unwrap();
        std::fs::write(root.join("pdf/SKILL.md"), "---\nname: pdf\ndescription: PDF files\n---\nRead PDFs.\n").unwrap();
        let said = vet(&json!({ "path": root.join("pdf") })).unwrap();
        assert!(said[0]["text"].as_str().unwrap().starts_with("Skill pdf: "), "{said:?}");
        assert!(vet(&json!({ "path": root.join("pdf/SKILL.md") })).is_err());
        assert!(vet(&json!({})).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
