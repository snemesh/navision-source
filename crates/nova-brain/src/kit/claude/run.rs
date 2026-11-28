// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The real Claude Code: `claude` found as the agents find it, pointed at
//! the profile's folder and run in the chat's folder, its output taken
//! whole. Nothing limits how long it runs: `marketplace add` clones a
//! repository and `mcp list` asks every server, both legitimately slow on
//! a slow network; the run is on its own thread, the window never waits,
//! and the process dies with the window.

use super::{ClaudeKit, Profile, Ran};
use nova_agent::Provider;
use std::path::Path;
use std::process::{Command, Stdio};

/// `claude` on this machine.
#[derive(Debug, Default, Clone, Copy)]
pub struct Cli;

impl Cli {
    /// `claude <args>` on `profile` in `folder` (the home when that is
    /// gone), in a process group of its own that dies with the window;
    /// `None` when Claude Code is not installed.
    pub fn command(profile: &Profile, folder: &Path, args: &[&str]) -> Option<Command> {
        let program = nova_agent::detect::find(Provider::CLAUDE)?;
        let mut c = Command::new(program);
        c.args(args);
        if let Some(dir) = &profile.dir {
            c.env("CLAUDE_CONFIG_DIR", dir);
        }
        c.current_dir(if folder.is_dir() { folder.to_path_buf() } else { nova_paths::xdg::home() });
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        nova_child::bind_to_parent(&mut c, libc::SIGTERM);
        Some(c)
    }
}

impl ClaudeKit for Cli {
    fn run(&self, profile: &Profile, folder: &Path, args: &[&str]) -> Ran {
        let Some(mut c) = Cli::command(profile, folder, args) else {
            return Ran { ok: false, out: String::new(), err: crate::words::kit::no_claude().into() };
        };
        c.stdin(Stdio::null());
        match c.output() {
            Ok(o) => Ran { ok: o.status.success(), out: String::from_utf8_lossy(&o.stdout).into(), err: String::from_utf8_lossy(&o.stderr).into() },
            Err(e) => Ran { ok: false, out: String::new(), err: e.to_string() },
        }
    }
}
