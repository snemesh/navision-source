// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a shell command line runs, read without a shell: the programs and
//! their arguments, whether it goes as root. Rough on purpose — quoting is
//! not undone — and so it errs towards seeing more programs, not fewer:
//! the approval card's risk ([`crate::approve`]) and the names a group of
//! the agent's steps is told by rest on it.

/// Words that run what follows them as it is.
const PREFIX: [&str; 7] = ["sudo", "doas", "pkexec", "env", "exec", "nohup", "time"];

/// Words that start a line without running a program worth naming.
const SHELL: [&str; 9] = ["set", "cd", "export", "true", "false", "[", "[[", "test", "local"];

/// What separates the commands of a line, and what a `bash -c "…"` hides
/// its own commands in.
fn pieces(line: &str) -> impl Iterator<Item = &str> {
    line.split(|c: char| "\n;&|\"'`()".contains(c))
}

/// The programs a command line runs with their arguments: the first word
/// of every piece between `;`, `&&`, `|`, new lines, quotes and brackets
/// (so `bash -c "…"` shows what it runs), past `sudo`, its flags and
/// `VAR=value`; `/usr/sbin/mkfs.ext4` is `mkfs.ext4`.
pub fn calls(line: &str) -> Vec<(&str, Vec<&str>)> {
    pieces(line)
        .filter_map(|piece| {
            let mut words = piece.split_whitespace().skip_while(|w| PREFIX.contains(w) || w.starts_with('-') || w.contains('='));
            let program = words.next()?;
            Some((program.rsplit('/').next().unwrap_or(program), words.collect()))
        })
        .collect()
}

/// The programs worth naming that a line runs, each once, in order:
/// `set -e`, `cd` and the like left out.
pub fn programs(line: &str) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for (p, _) in calls(line) {
        let named = !SHELL.contains(&p) && p.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '.');
        if named && !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// Whether some piece of the line runs its program through sudo (or doas,
/// pkexec): the piece starts with it, or with it after what [`calls`] steps
/// over too — `VAR=value sudo …`, `env sudo …`, `nohup sudo …`.
pub fn root(line: &str) -> bool {
    let leads = |w: &&str| PREFIX.contains(w) || w.starts_with('-') || w.contains('=');
    pieces(line).any(|piece| piece.split_whitespace().take_while(leads).any(|w| matches!(w, "sudo" | "doas" | "pkexec")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_past_sudo_and_inside_bash_c() {
        let line = "set -e\nD=/dev/sdb\nsudo -A bash -c \"\nwipefs -a $D\n/usr/sbin/mkfs.ext4 -F $D\" && lsblk $D | grep sdb";
        assert_eq!(programs(line), ["bash", "wipefs", "mkfs.ext4", "lsblk", "grep"]);
        assert!(root(line));
        assert!(!root("echo sudo"), "sudo as a word, not run");
        // #2507: sudo is run all the same after an assignment or `env`.
        assert!(root("DEBIAN_FRONTEND=noninteractive sudo apt-get install -y docker.io") && root("cd /tmp && env LANG=C sudo -n true"));
        assert!(!root("echo a=b sudo") && !root("grep -r sudo /etc"), "still a word, not run");
        assert_eq!(calls("LANG=C rm -rf /tmp/x")[0], ("rm", vec!["-rf", "/tmp/x"]));
        assert!(programs("cd ~/p && set -e").is_empty());
    }
}
