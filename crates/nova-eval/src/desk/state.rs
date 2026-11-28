// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the desk eval reads from NovaOS and does to it: [`Desk`]. The real
//! one is [`Sandbox`]: `nova-ctl` of the build on the sandbox this process
//! runs in (`scripts/nova-sandbox run NAME -- nova-eval --desk …`), its
//! `settings.json`, and `nova-mcp` for a window's accessibility tree.
//! Tests use a stand-in.

use crate::mcp;
use serde_json::{json, Value};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// The longest one `nova-ctl` command may take.
///
/// - Why: every command the eval runs (`windows`, `system`, `close`,
///   `open`, `system night off`) answers in milliseconds; a compositor that
///   stopped answering would hold the run otherwise.
/// - What it cuts: that command: the setup or check that ran it fails and
///   says so; the sample is recorded as an error.
/// - Who sees it: the person running the eval.
pub const CTL_LIMIT: Duration = Duration::from_secs(20);

/// The sandbox, as the eval needs it.
pub trait Desk {
    /// `nova-ctl ARGS`: its output, or why it failed.
    fn ctl(&self, args: &[String]) -> Result<String, String>;
    /// `settings.json` of the sandbox.
    fn settings(&self) -> Result<Value, String>;
    /// What `windows` finds in a window's tree for `text`: its lines.
    fn ui_find(&self, window: u64, text: &str) -> Result<String, String>;
    /// The sandbox's home.
    fn home(&self) -> &Path;

    fn windows(&self) -> Result<Value, String> {
        let out = self.ctl(&["windows".into(), "--json".into()])?;
        serde_json::from_str(&out).map_err(|e| format!("nova-ctl windows --json: {e}"))
    }

    fn system(&self) -> Result<Value, String> {
        let out = self.ctl(&["system".into(), "--json".into()])?;
        serde_json::from_str(&out).map_err(|e| format!("nova-ctl system --json: {e}"))
    }
}

/// The sandbox this process runs in.
pub struct Sandbox {
    pub ctl: PathBuf,
    pub mcp: PathBuf,
    pub home: PathBuf,
    pub config: PathBuf,
    /// Its name (`NOVA_SANDBOX`), for the summary.
    pub name: String,
}

impl Sandbox {
    /// The sandbox of this process's environment, with `nova-ctl` and
    /// `nova-mcp` of the build next to this program; refused on the
    /// user's own desktop.
    pub fn here(ctl: PathBuf, mcp: PathBuf) -> Result<Sandbox, String> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let Some(name) = var("NOVA_SANDBOX") else {
            return Err("the desk eval runs only in a sandbox, never on the user's desktop: scripts/eval-desk, or \
                        scripts/nova-sandbox run NAME -- nova-eval --desk …"
                .into());
        };
        let home = nova_paths::xdg::sandbox_home().ok_or("NOVA_SANDBOX_HOME is not a folder: run through scripts/nova-sandbox run")?;
        let config = nova_paths::xdg::config_home();
        if !config.starts_with(&home) {
            return Err(format!("XDG_CONFIG_HOME {} is not the sandbox's ({}): refusing to touch the user's settings", config.display(), home.display()));
        }
        Ok(Sandbox { ctl, mcp, home, config, name })
    }
}

impl Desk for Sandbox {
    fn ctl(&self, args: &[String]) -> Result<String, String> {
        run(&self.ctl, args, CTL_LIMIT)
    }

    fn settings(&self) -> Result<Value, String> {
        let path = self.config.join("nova/settings.json");
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn ui_find(&self, window: u64, text: &str) -> Result<String, String> {
        // In the work manner: a look only, nothing is pressed. On the
        // sandbox's own desktop: a GUI tool's first call would otherwise
        // open «Стол агента» inside the sandbox and look there.
        let mut client = mcp::Client::start(&self.mcp, &[])?;
        client.call("desk_use", json!({ "target": "user", "why": "the eval checks its own headless desktop" }))?;
        client.call("ui_find", json!({ "window_id": window, "text": text }))
    }

    fn home(&self) -> &Path {
        &self.home
    }
}

/// `program ARGS` in at most `limit`: its stdout, or why it failed.
pub fn run(program: &Path, args: &[String], limit: Duration) -> Result<String, String> {
    let said = || format!("{} {}", program.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), args.join(" "));
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{}: {e}", said()))?;
    // Read both pipes while the command runs: an answer bigger than the pipe
    // would otherwise block it on its write until the limit kills it (#2514).
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let out = drain(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err = drain(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let until = Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{}: no answer in {} s", said(), limit.as_secs()));
            }
            Err(e) => return Err(format!("{}: {e}", said())),
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    match status.success() {
        true => Ok(out),
        false => Err(format!("{}: {}", said(), err.trim().lines().last().unwrap_or("failed"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_answers_or_says_why_not() {
        let sh = Path::new("/bin/sh");
        assert_eq!(run(sh, &["-c".into(), "echo hi".into()], CTL_LIMIT).unwrap(), "hi\n");
        assert!(run(sh, &["-c".into(), "echo no >&2; exit 3".into()], CTL_LIMIT).unwrap_err().ends_with(": no"));
        assert!(run(sh, &["-c".into(), "sleep 5".into()], Duration::from_millis(100)).unwrap_err().contains("no answer"));
    }

    /// An answer bigger than the pipe (64 KiB) is read while the command writes it, not
    /// after it exited: the command must not block on its write and be killed as silent (#2514).
    #[test]
    fn a_long_answer_is_read_not_timed_out() {
        let sh = Path::new("/bin/sh");
        let out = run(sh, &["-c".into(), "head -c 100000 /dev/zero | tr '\\0' x".into()], Duration::from_secs(3));
        assert_eq!(out.map(|o| o.len()), Ok(100_000));
    }
}
