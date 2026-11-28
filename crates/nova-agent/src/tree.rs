// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether an agent CLI still has commands running under it: a shell among
//! its descendants, read from `/proc`. Its tools run commands in a shell
//! (Claude Code's Bash, Codex's `bash -lc`), and a command the agent sent
//! to the background lives on after its turn ends. So an idle agent with a
//! command below it is not idle: a build it left running is not killed with
//! it. A command is a shell the CLI starts itself (through its sandbox at
//! most); a shell deeper in a program the CLI started is that program's
//! own: an MCP server run by `npm exec` (`npm → sh -c → node`) lives as long
//! as the CLI, and taken for a command it held nova-agentd's restart onto a
//! new release for twelve hours (#2037). Blocking but short (a scan
//! of `/proc`, a few ms with a thousand processes); [`commands_below`] is
//! the pure part. Counting many agents at once takes one [`snapshot`] for
//! all of them, not a scan each (#1854).

/// The programs taken for a shell running a command.
const SHELLS: [&str; 5] = ["bash", "sh", "dash", "zsh", "fish"];

/// What may stand between the session's own process and the shell of a
/// command: the cage's `bwrap` (the session's process then, the CLI under it),
/// the CLI itself, Codex's `codex-linux-sandbox`, which runs as `codex` (its
/// own program under another name) or by its own name, cut to the 15 letters
/// `/proc/PID/stat` keeps.
const WRAPPERS: [&str; 4] = ["bwrap", "claude", "codex", "codex-linux-san"];

/// A process as `/proc/PID/stat` says: its pid, its parent's and its name.
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub comm: String,
}

/// How many shells run commands below `root`: those under a shell the CLI
/// started itself, directly or through [`WRAPPERS`], at any depth — a build
/// script's `sh` under the Bash tool's `bash` counts too. A program the CLI
/// started (an MCP server) is not looked into.
pub fn commands_below(root: u32, procs: &[Proc]) -> usize {
    // (pid, whether it is in a command already); a pid once seen is not walked again.
    let mut below = vec![(root, false)];
    let mut shells = 0;
    let mut i = 0;
    while let Some(&(parent, in_command)) = below.get(i) {
        for p in procs.iter().filter(|p| p.ppid == parent && p.pid != root) {
            if below.iter().any(|b| b.0 == p.pid) {
                continue;
            }
            let shell = SHELLS.contains(&p.comm.as_str());
            let walked = if in_command || shell {
                shells += usize::from(shell);
                Some(true)
            } else {
                WRAPPERS.contains(&p.comm.as_str()).then_some(false)
            };
            if let Some(in_command) = walked {
                below.push((p.pid, in_command));
            }
        }
        i += 1;
    }
    shells
}

/// The shells running below process `root` now.
pub fn running_below(root: u32) -> usize {
    commands_below(root, &snapshot())
}

/// Every process `/proc` lists now (those gone meanwhile are skipped).
pub fn snapshot() -> Vec<Proc> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .filter_map(|pid| std::fs::read_to_string(format!("/proc/{pid}/stat")).ok().and_then(|s| stat(&s)))
        .collect()
}

/// A `/proc/PID/stat` line: `pid (comm) state ppid …`; the name may hold
/// spaces and parentheses, so it ends at the last `)`.
fn stat(line: &str) -> Option<Proc> {
    let (head, tail) = line.rsplit_once(')')?;
    let (pid, comm) = head.split_once(" (")?;
    let ppid = tail.split_whitespace().nth(1)?.parse().ok()?;
    Some(Proc { pid: pid.trim().parse().ok()?, ppid, comm: comm.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, ppid: u32, comm: &str) -> Proc {
        Proc { pid, ppid, comm: comm.into() }
    }

    #[test]
    fn shells_at_any_depth_below_count_and_others_do_not() {
        let procs = [p(10, 1, "claude"), p(11, 10, "nova-mcp"), p(12, 10, "bash"), p(13, 12, "cargo"), p(14, 13, "sh"), p(20, 1, "bash"), p(21, 99, "bash")];
        assert_eq!(commands_below(10, &procs), 2, "the Bash tool's shell and a build script's");
        assert_eq!(commands_below(10, &procs[..2]), 0, "an MCP server is no command");
        assert_eq!(commands_below(11, &procs), 0);
    }

    #[test]
    fn a_shell_inside_an_mcp_server_is_no_command() {
        // Session 540 on 2026-11-22: Codex's xcodebuildmcp, `npx`-style (#2037).
        let mcp = [p(10, 1, "codex"), p(11, 10, "npm exec xcodeb"), p(12, 11, "sh"), p(13, 12, "node-MainThread")];
        assert_eq!(commands_below(10, &mcp), 0, "the server's own sh");
        let uvx = [p(10, 1, "claude"), p(11, 10, "uv"), p(12, 11, "python3"), p(13, 12, "bash")];
        assert_eq!(commands_below(10, &uvx), 0, "a shell a server runs");
    }

    #[test]
    fn a_command_through_a_sandbox_is_one() {
        let codex = [p(10, 1, "codex"), p(11, 10, "codex"), p(12, 11, "bash"), p(13, 12, "sleep")];
        assert_eq!(commands_below(10, &codex), 1, "codex-linux-sandbox runs as `codex`");
        let named = [p(10, 1, "codex"), p(11, 10, "codex-linux-san"), p(12, 11, "bash")];
        assert_eq!(commands_below(10, &named), 1, "or by its own name, cut to 15 letters");
        let caged = [p(10, 1, "bwrap"), p(11, 10, "bwrap"), p(12, 11, "claude"), p(13, 12, "zsh"), p(14, 13, "cargo"), p(15, 14, "sh")];
        assert_eq!(commands_below(10, &caged), 2, "in the cage the CLI is below its bwrap; the build's own sh counts");
        let caged_mcp = [p(10, 1, "bwrap"), p(11, 10, "claude"), p(12, 11, "npm exec xcodeb"), p(13, 12, "sh")];
        assert_eq!(commands_below(10, &caged_mcp), 0, "and its MCP server's sh does not");
        let both = [p(10, 1, "codex"), p(11, 10, "npm"), p(12, 11, "sh"), p(13, 10, "bash"), p(14, 13, "sleep")];
        assert_eq!(commands_below(10, &both), 1, "a command beside an MCP server: the command alone");
    }

    #[test]
    fn a_stat_line_with_a_strange_name_is_read() {
        assert_eq!(stat("42 (a (b) c) S 7 42 42 0 -1"), Some(p(42, 7, "a (b) c")));
        assert_eq!(stat("garbage"), None);
    }

    #[test]
    fn a_shell_this_process_starts_is_seen_below_it() {
        let me = std::process::id();
        let mut sh = std::process::Command::new("sh").args(["-c", "sleep 30; :"]).spawn().unwrap();
        // The shell is there once it is spawned; its name may still be the
        // test's for a moment before exec.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while running_below(me) == 0 && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(running_below(me) >= 1);
        let _ = sh.kill();
        let _ = sh.wait();
    }
}
