// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Who asked, for the dialog: the program behind `nova-sudo`, found by
//! walking up from the caller past the programs that only pass a command
//! on (shells, `env`, `timeout`). Shown, never trusted: what runs is what
//! the dialog shows of the command itself.

/// Programs that pass a command on rather than want it (by `comm`).
const PASSING: [&str; 15] = ["nova-sudo", "sudo", "sh", "bash", "dash", "zsh", "fish", "env", "timeout", "nohup", "xargs", "stdbuf", "nice", "ionice", "script"];

/// How far up to look.
const DEPTH: usize = 12;

/// The first program in `chain` (the caller, its parent, …) that is not
/// [`PASSING`] a command on; the caller's own name if they all are.
pub fn pick(chain: &[String]) -> Option<String> {
    chain.iter().find(|c| !PASSING.contains(&c.as_str())).or(chain.first()).cloned()
}

/// The name of whoever asked through process `pid`.
pub fn name(pid: u32) -> Option<String> {
    let mut chain = Vec::new();
    let mut pid = pid;
    for _ in 0..DEPTH {
        let Some((comm, parent)) = read(pid) else { break };
        chain.push(comm);
        if parent <= 1 {
            break;
        }
        pid = parent;
    }
    pick(&chain)
}

/// `/proc/<pid>/stat`'s name and parent.
fn read(pid: u32) -> Option<(String, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (head, tail) = stat.rsplit_once(')')?;
    let comm = head.split_once('(')?.1.to_owned();
    let parent = tail.split_whitespace().nth(1)?.parse().ok()?;
    Some((comm, parent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &[&str]) -> Vec<String> {
        a.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_program_behind_the_shells() {
        assert_eq!(pick(&s(&["nova-sudo", "bash", "claude", "nova-agentd"])).as_deref(), Some("claude"));
        assert_eq!(pick(&s(&["nova-sudo", "nova-sysd", "nova-comp"])).as_deref(), Some("nova-sysd"));
        assert_eq!(pick(&s(&["nova-sudo", "bash"])).as_deref(), Some("nova-sudo"), "nothing but passers: the caller");
        assert_eq!(pick(&[]), None);
    }

    #[test]
    fn our_own_chain_is_read() {
        assert!(name(std::process::id()).is_some());
        assert_eq!(name(u32::MAX), None);
    }
}
