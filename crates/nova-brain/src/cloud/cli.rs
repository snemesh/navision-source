// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The agent CLI's cloud sessions (Claude Code on the web), behind
//! [`CloudCli`]: what a terminal runs to start one or to take one here,
//! and telling one more. [`Claude`] is `claude`'s, as of 2.1:
//!
//! - `claude --cloud "task"` starts a session from the folder's GitHub
//!   repository. It is interactive only (`-p` is refused): a terminal
//!   shows its setup and the session's link, and the session goes on
//!   in the cloud whatever the terminal does.
//! - `claude -p "text" --cloud <id> --output-format json` gives a running
//!   session one more message: `{ok, session_id, url}` or `{ok: false, error}`.
//! - `claude --teleport <id>` takes a session here, its branch and its
//!   conversation, in a terminal.
//!
//! Another way to reach the cloud (its API, another CLI) is another
//! implementation beside it.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub trait CloudCli: Send + Sync {
    /// What a terminal runs to start a session doing `task`.
    fn start(&self, task: &str) -> Vec<OsString>;
    /// What a terminal runs to take session `id` here.
    fn teleport(&self, id: &str) -> Vec<OsString>;
    /// Tell session `id` `text`, from `folder`; blocks until the CLI
    /// answers. The session's link, or what went wrong as the CLI said it.
    fn say(&self, id: &str, text: &str, folder: &str) -> Result<String, String>;
}

/// `claude`, as the agents' CLI is found ([`nova_agent::detect`]).
pub struct Claude {
    pub exe: PathBuf,
}

impl Default for Claude {
    fn default() -> Self {
        Self { exe: nova_agent::detect::find(crate::Provider::CLAUDE).unwrap_or_else(|| "claude".into()) }
    }
}

impl CloudCli for Claude {
    fn start(&self, task: &str) -> Vec<OsString> {
        vec![self.exe.clone().into(), "--cloud".into(), task.into()]
    }

    fn teleport(&self, id: &str) -> Vec<OsString> {
        vec![self.exe.clone().into(), "--teleport".into(), id.into()]
    }

    fn say(&self, id: &str, text: &str, folder: &str) -> Result<String, String> {
        let mut c = Command::new(&self.exe);
        c.args(["-p", text, "--cloud", id, "--output-format", "json"]).stdin(Stdio::null());
        if std::path::Path::new(folder).is_dir() {
            c.current_dir(folder);
        }
        // No time limit: the CLI hands the message over and ends; while it
        // runs the page says «отправляю».
        let out = c.output().map_err(|e| format!("{}: {e}", self.exe.display()))?;
        answer(&out.stdout, &out.stderr)
    }
}

/// The CLI's JSON answer to a message, or what it said instead.
fn answer(stdout: &[u8], stderr: &[u8]) -> Result<String, String> {
    let said = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    match serde_json::from_slice::<serde_json::Value>(stdout) {
        Ok(v) if v["ok"] == true => Ok(v["url"].as_str().unwrap_or_default().to_string()),
        Ok(v) => Err(v["error"].as_str().map_or_else(|| said(stdout), String::from)),
        Err(_) => Err([said(stderr), said(stdout)].into_iter().find(|s| !s.is_empty()).unwrap_or_else(|| "claude: no answer".into())),
    }
}

/// The session a terminal's text links to (`claude.ai/code/session_…`).
pub fn session_in(text: &str) -> Option<String> {
    text.split("claude.ai/code/session_").skip(1).find_map(|tail| {
        let suffix: String = tail.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        (!suffix.is_empty()).then(|| format!("session_{suffix}"))
    })
}

/// The session's page on claude.ai.
pub fn url(id: &str) -> String {
    format!("https://claude.ai/code/{id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cli_lines_and_answers() {
        let c = Claude { exe: "/usr/bin/claude".into() };
        assert_eq!(c.start("fix it"), ["/usr/bin/claude", "--cloud", "fix it"].map(OsString::from));
        assert_eq!(c.teleport("session_1"), ["/usr/bin/claude", "--teleport", "session_1"].map(OsString::from));
        assert_eq!(answer(br#"{"ok":true,"session_id":"session_1","url":"https://claude.ai/code/session_1"}"#, b""), Ok("https://claude.ai/code/session_1".into()));
        assert_eq!(answer(br#"{"ok":false,"session_id":"session_1","error":"session is archived"}"#, b""), Err("session is archived".into()));
        assert_eq!(answer(b"", b"Error: cloud sessions are off\n"), Err("Error: cloud sessions are off".into()));
    }

    #[test]
    fn an_incomplete_link_does_not_hide_a_later_session() {
        let screen = "Retrying claude.ai/code/session_…\nView: https://claude.ai/code/session_ready";
        assert_eq!(session_in(screen).as_deref(), Some("session_ready"));
    }

    #[test]
    fn the_session_is_found_in_the_terminal() {
        let screen = "  ✓ Cloning repository\n  View: https://claude.ai/code/session_demo0002?from=cli&m=0\n";
        assert_eq!(session_in(screen).as_deref(), Some("session_demo0002"));
        assert_eq!(session_in("claude.ai/code/session_"), None, "no id yet");
        assert_eq!(session_in("nothing"), None);
        assert_eq!(url("session_1"), "https://claude.ai/code/session_1");
    }
}
