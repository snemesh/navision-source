// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Scanners made by others, each an adapter that runs the tool when it is
//! on the machine and steps aside with the reason when it is not:
//! Claude Code's own `claude plugin validate` ([`validate`]: a plugin's
//! manifest, hooks and servers as Claude Code reads them) and Cisco's
//! skill-scanner ([`cisco`]: its YAML and YARA signatures, offline). Snyk's
//! agent-scan (the former Invariant mcp-scan) is not here: it sends what it
//! scans to Snyk's servers and needs their token, and the check runs offline.

pub(crate) mod cisco;
pub mod validate;

use crate::stop::{run, tail, Output, Stop};
use crate::words;
use std::path::PathBuf;
use std::process::Command;

/// Program `name` on `PATH`, else in `~/.local/bin` (where pipx and the
/// Claude Code installer put theirs).
pub(crate) fn find(name: &str) -> Option<PathBuf> {
    nova_agent::detect::find_program(name)
}

/// Run `command` to its end; its stdout when it said something, else why not.
pub(crate) fn output(command: Command, stop: &Stop) -> Result<Vec<u8>, String> {
    let Output { status, stdout, stderr } = run(command, Vec::new(), stop)?;
    if stdout.iter().any(|b| !b.is_ascii_whitespace()) {
        return Ok(stdout);
    }
    let code = status.code().map_or_else(|| "—".into(), |c| c.to_string());
    Err(words::failed(&code, &tail(&stderr, 300)))
}

/// The JSON object a tool printed, past any log lines before it.
pub(crate) fn json(stdout: &[u8]) -> Result<serde_json::Value, String> {
    let text = String::from_utf8_lossy(stdout);
    let start = text.find('{').unwrap_or(0);
    serde_json::from_str(&text[start..]).map_err(|e| words::unclear(&e.to_string()))
}

/// A folder of its own for a run, gone when dropped.
pub(crate) struct Scratch(pub PathBuf);

impl Scratch {
    pub(crate) fn new(what: &str) -> std::io::Result<Scratch> {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("nova-vet-{what}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
