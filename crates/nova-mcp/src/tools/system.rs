// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's projects and the state of this machine. Every command runs
//! with a deadline ([`WAIT`]): a hung `git` or `df` is killed, not waited for.

use super::{text, Tool, ToolSet};
use nova_agent::run::stdout_within;
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// How long one command may take: these read a summary (`df`, `git status`),
/// so one this slow (a hung mount, a cold huge repository) is killed and
/// its part of the answer says so rather than holding up the whole answer.
const WAIT: Duration = Duration::from_secs(10);
/// How long `projects` may spend asking git in all.
const BUDGET: Duration = Duration::from_secs(40);

pub struct System;

impl ToolSet for System {
    fn tools(&self) -> Vec<Value> {
        vec![
            Tool::new("projects", "List the user's projects (folders in ~/projects): git branch, uncommitted changes, last commit.").read_only().json(),
            Tool::new("system_status", "State of this machine: OS, uptime, load, memory, disks and the busiest processes.").read_only().json(),
        ]
    }

    fn call(&self, name: &str, _args: &Value) -> Option<Result<Vec<Value>, String>> {
        let answer = match name {
            "projects" => projects(),
            "system_status" => Ok(system_status()),
            _ => return None,
        };
        Some(answer.map(|t| vec![text(t)]))
    }
}

/// Output of a command, trimmed; when it fails or takes too long, that.
fn run(program: &str, args: &[&str]) -> String {
    stdout_within(Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()), WAIT)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| format!("(unknown: {program} failed or took over {} s)", WAIT.as_secs()))
}

/// What `git` says in `dir`; `None` when it fails or takes too long.
fn git(dir: &Path, args: &[&str]) -> Option<String> {
    stdout_within(nova_agent::run::git().current_dir(dir).args(args), WAIT).map(|s| s.trim().to_string())
}

fn projects() -> Result<String, String> {
    let root = nova_paths::xdg::home().join("projects");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root)
        .map_err(|e| format!("{}: {e}", root.display()))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir() && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
        .collect();
    dirs.sort();
    let mut out = format!("{} projects in {}:\n", dirs.len(), root.display());
    // A slow disk or a huge repository costs the rest their detail, not the whole answer.
    let until = Instant::now() + BUDGET;
    for dir in dirs.iter().take(60) {
        let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if Instant::now() >= until {
            out.push_str(&format!("- {name}: not looked at (git took too long)\n"));
            continue;
        }
        if !dir.join(".git").exists() {
            out.push_str(&format!("- {name}: not a git repository\n"));
            continue;
        }
        let unknown = || "unknown".to_string();
        let branch = git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_else(unknown);
        let changes = match git(dir, &["status", "--porcelain"]) {
            None => format!("changes unknown (git status failed or took over {} s)", WAIT.as_secs()),
            Some(s) if s.is_empty() => "clean".to_string(),
            Some(s) => format!("{} changed files", s.lines().count()),
        };
        let last = git(dir, &["log", "-1", "--format=%cr: %s"]).filter(|l| !l.is_empty()).unwrap_or_else(|| "none".to_string());
        out.push_str(&format!("- {name}: branch {branch}, {changes}, last commit {last}\n"));
    }
    Ok(out)
}

fn system_status() -> String {
    let os = std::fs::read_to_string("/etc/os-release").ok().and_then(|s| s.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string()))).unwrap_or_default();
    let host = run("hostname", &[]);
    let kernel = run("uname", &["-r"]);
    let uptime = run("uptime", &["-p"]);
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let cpus = std::thread::available_parallelism().map_or(0, |n| n.get());
    let mem = run("free", &["-h"]);
    let disks = run("df", &["-h", "-x", "tmpfs", "-x", "devtmpfs", "-x", "squashfs", "-x", "overlay"]);
    let top = run("ps", &["-eo", "pid,user,%cpu,%mem,comm", "--sort=-%cpu"]).lines().take(9).collect::<Vec<_>>().join("\n");
    let load: Vec<&str> = load.split_whitespace().take(3).collect();
    format!("{host} · {os} · kernel {kernel}\n{uptime} · load {} (1, 5, 15 min) on {cpus} CPUs\n\nMemory:\n{mem}\n\nDisks:\n{disks}\n\nBusiest processes:\n{top}", load.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_status_reads_this_machine() {
        let s = system_status();
        assert!(s.contains("Memory:") && s.contains("load"), "{s}");
    }

    #[test]
    fn git_states_what_it_could_not_read() {
        let dir = std::env::temp_dir().join(format!("nova-mcp-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(git(&dir, &["rev-parse", "--abbrev-ref", "HEAD"]), None, "not a repository: no answer, not an empty one");
        let _ = std::fs::remove_dir_all(dir);
    }
}
