// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the texts under test come from: the dispatcher's instructions,
//! the names of its tools and the messages of task updates. The eval never
//! copies them: [`Agentd`] asks this build's `nova-agentd texts`, the
//! same code the service tells them with.

use nova_agent::Brief;
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

/// What the dispatcher is told at its start.
#[derive(Debug, Clone, Deserialize)]
pub struct Told {
    pub instructions: String,
    /// The MCP server of its tools («dispatch») and the tools it may use
    /// without asking.
    pub server: String,
    pub tools: Vec<String>,
    /// Their schemas are in the prompt from the start, not behind the
    /// CLI's tool search (#830).
    #[serde(default)]
    pub tools_up_front: bool,
}

/// A line of a message of updates.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Task(Brief),
    /// A chat of the user's own that waits for them.
    Chat(Brief),
    Round { reason: String, open: usize },
    Said { task: u64, title: String, text: String },
    #[serde(rename = "line")]
    Raw(String),
    /// The dispatcher is on autopilot: its mode is said ahead of the lines.
    Autopilot,
}

pub trait Texts {
    /// The dispatcher's instructions on a machine described as `machine`:
    /// the system's, or project `project`'s; `autopilot`: on autopilot.
    fn dispatcher(&self, machine: &str, project: Option<&str>, autopilot: bool) -> Result<Told, String>;
    /// One message of updates with `lines`.
    fn updates(&self, lines: &[Line]) -> Result<String, String>;
    /// A dispatcher's secretary's instructions and tools (`docs/system-brain/secretary.md`).
    fn secretary(&self) -> Result<Told, String> {
        Err("these texts have no secretary".into())
    }
}

/// `nova-agentd texts`, speaking `lang` (`NOVA_LANG`).
pub struct Agentd {
    pub program: PathBuf,
    pub lang: String,
    /// The manner the Dispatcher speaks with (`--soul`): the service's own code puts it among its rules.
    pub manner: Option<String>,
}

impl Agentd {
    fn ask(&self, request: &serde_json::Value) -> Result<String, String> {
        let program = self.program.display();
        let mut child = Command::new(&self.program)
            .arg("texts")
            .env("NOVA_LANG", &self.lang)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("{program}: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(request.to_string().as_bytes()).map_err(|e| format!("{program}: {e}"))?;
        }
        let out = child.wait_with_output().map_err(|e| format!("{program}: {e}"))?;
        if !out.status.success() {
            return Err(format!("{program} texts: {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string())
    }
}

impl Agentd {
    /// The instructions of a chat of Помощник with NovaOS's tools, as
    /// nova-agentd gives them (the desk eval).
    pub fn chat(&self) -> Result<String, String> {
        let said = self.ask(&serde_json::json!({ "chat": {} }))?;
        let v: serde_json::Value = serde_json::from_str(&said).map_err(|e| format!("nova-agentd texts: {e}"))?;
        v["instructions"].as_str().map(String::from).ok_or_else(|| "nova-agentd texts: no instructions of a chat".into())
    }
}

impl Texts for Agentd {
    fn dispatcher(&self, machine: &str, project: Option<&str>, autopilot: bool) -> Result<Told, String> {
        let said = self.ask(&serde_json::json!({ "dispatcher": { "machine": machine, "project": project, "autopilot": autopilot, "manner": self.manner } }))?;
        serde_json::from_str(&said).map_err(|e| format!("nova-agentd texts: {e}"))
    }

    fn updates(&self, lines: &[Line]) -> Result<String, String> {
        self.ask(&serde_json::json!({ "updates": lines }))
    }

    fn secretary(&self) -> Result<Told, String> {
        let said = self.ask(&serde_json::json!({ "secretary": { "dispatcher": crate::world::DISPATCHER, "manner": self.manner } }))?;
        serde_json::from_str(&said).map_err(|e| format!("nova-agentd texts: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_sent_as_nova_agentd_reads_them() {
        let brief: Brief = serde_json::from_value(serde_json::json!({ "id": 5, "title": "тесты", "state": "idle" })).unwrap();
        let lines = [Line::Round { reason: "x".into(), open: 1 }, Line::Task(brief), Line::Raw("Охрана — ключ".into())];
        let sent = serde_json::to_value(lines).unwrap();
        assert_eq!(sent[0], serde_json::json!({ "round": { "reason": "x", "open": 1 } }));
        assert_eq!(sent[1]["task"]["id"], 5);
        assert_eq!(sent[2], serde_json::json!({ "line": "Охрана — ключ" }));
    }
}
