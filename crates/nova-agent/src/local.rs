// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code sessions that stop with NovaOS: the «local» sessions of
//! Claude Desktop. The app runs them as its own children in its systemd
//! scope (`app-com.anthropic.Claude-PID.scope`), and the app dies with the
//! compositor (Chromium cannot reconnect to Wayland), taking them along.
//! Sessions over SSH run under Claude's server in a login scope
//! (`session-N.scope`) and nova-agentd's in a unit of their own: those
//! survive a restart and are not counted.
//!
//! NovaOS cannot see these sessions' turns, only that they are there:
//! [`count`] reads `/proc` once (a few hundred small files), so callers
//! run it off any thread that must not wait.

use std::path::Path;

/// Whether a process in cgroup `cgroup` (the line of `/proc/PID/cgroup`)
/// with command line `argv` is a Claude Code CLI under Claude Desktop.
pub fn is_local(cgroup: &str, argv: &[&str]) -> bool {
    in_desktop_scope(cgroup) && is_claude_cli(argv)
}

/// The app's own scope: `…/app.slice/app-com.anthropic.Claude-1234.scope`.
fn in_desktop_scope(cgroup: &str) -> bool {
    cgroup.lines().any(|line| {
        let leaf = line.rsplit('/').next().unwrap_or("");
        leaf.starts_with("app-com.anthropic.Claude") && leaf.ends_with(".scope")
    })
}

/// The CLI itself, not the app, its helpers or the CLI's tools: a program
/// named `claude` (the app's bundled build lives in `…/claude-code/VERSION/…/claude`),
/// or node running a script named so.
fn is_claude_cli(argv: &[&str]) -> bool {
    let name = |arg: &str| Path::new(arg).file_name().and_then(|n| n.to_str()).unwrap_or("").to_owned();
    match argv {
        [prog, ..] if name(prog) == "claude" => true,
        [prog, script, ..] if name(prog).starts_with("node") => name(script) == "claude" || (script.contains("/claude-code/") && script.ends_with("cli.js")),
        _ => false,
    }
}

/// How many local Claude Desktop sessions run now, from `/proc`.
pub fn count() -> usize {
    count_in(Path::new("/proc"))
}

/// [`count`] over a `/proc`-like folder.
fn count_in(proc: &Path) -> usize {
    let Ok(dir) = std::fs::read_dir(proc) else { return 0 };
    dir.filter_map(Result::ok)
        .filter(|e| e.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit())))
        .filter(|e| {
            let Ok(cgroup) = std::fs::read_to_string(e.path().join("cgroup")) else { return false };
            // Most processes are elsewhere: their command line is not read.
            if !in_desktop_scope(&cgroup) {
                return false;
            }
            let cmdline = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
            let argv: Vec<&str> = cmdline.split(|b| *b == 0).filter(|a| !a.is_empty()).filter_map(|a| std::str::from_utf8(a).ok()).collect();
            is_claude_cli(&argv)
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-com.anthropic.Claude-487289.scope";

    #[test]
    fn only_the_cli_in_the_apps_scope_is_local() {
        let cli = "/home/u/.config/Claude-2/claude-code/2.1.308/f8b3641a8d36/claude";
        assert!(is_local(APP, &[cli, "--output-format", "stream-json"]));
        assert!(is_local(APP, &["claude"]), "one typed in the app's terminal stops too");
        assert!(is_local(APP, &["/usr/bin/node", "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js"]));
        assert!(!is_local(APP, &["/usr/lib/claude-desktop/claude-desktop", "--type=renderer"]), "the app itself");
        assert!(!is_local(APP, &["/usr/lib/claude-desktop/resources/disclaimer", "--pgroup", "--", cli]), "its wrapper is not counted twice");
        assert!(!is_local(APP, &["/bin/bash", "-c", "cargo test"]), "the CLI's tools");
        assert!(!is_local(APP, &[]));
    }

    #[test]
    fn ssh_and_service_sessions_survive() {
        let cli = ["/home/u/.claude/remote/ccd-cli/2.1.308-3f6ee6c72f6a", "--output-format", "stream-json"];
        assert!(!is_local("0::/user.slice/user-1000.slice/session-7.scope", &cli));
        assert!(!is_local("0::/user.slice/user-1000.slice/session-7.scope", &["claude"]), "over SSH");
        assert!(!is_local("0::/user.slice/user-1000.slice/user@1000.service/app.slice/nova-agentd.service", &["claude"]), "nova-agentd's");
        assert!(!is_local("0::/user.slice/user-1000.slice/user@1000.service/app.slice/run-p487288-i532542.scope", &["claude"]), "another scope");
    }

    #[test]
    fn a_proc_folder_is_counted() {
        let dir = std::env::temp_dir().join(format!("nova-local-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let proc = |pid: &str, cgroup: &str, argv: &[&str]| {
            let p = dir.join(pid);
            std::fs::create_dir_all(&p).unwrap();
            std::fs::write(p.join("cgroup"), format!("{cgroup}\n")).unwrap();
            std::fs::write(p.join("cmdline"), argv.iter().map(|a| format!("{a}\0")).collect::<String>()).unwrap();
        };
        proc("10", APP, &["/x/claude-code/2.1/abc/claude", "--verbose"]);
        proc("11", APP, &["/x/claude-code/2.1/def/claude"]);
        proc("12", APP, &["/usr/lib/claude-desktop/claude-desktop"]);
        proc("13", "0::/user.slice/user-1000.slice/session-3.scope", &["claude"]);
        proc("self", APP, &["claude"]);
        assert_eq!(count_in(&dir), 2);
        assert_eq!(count_in(&dir.join("missing")), 0);
        let _ = std::fs::remove_dir_all(dir);
    }
}
